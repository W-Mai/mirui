//! Owned, live-updating, and allocation-free MIRX frame sequence playback.

use alloc::vec::Vec;

use crate::core::resource::SharedBytes;

use super::texture::{
    AlignedBytes, ColorFormat, MirxDecodeOptions, SharedTexturePixels, SurfaceTextureError,
    Texture, TextureMeta, map_mirx_format, texture_from_plan, texture_from_surface,
};
use mirx::frames::{
    FrameCursor, FrameDecodeError, FrameGroupSlot, FramePosition, FrameSession, FrameTimeline,
    FramesError as MirxFramesCoreError, FramesPlaybackPlan, FramesView, OwnedFramesPlaybackPlan,
    OwnedPlaybackStorage, PlaybackStorage,
};
use mirx::image::{BufferRequirements, MemoryPlacement};

const NANOS_PER_SECOND: u128 = 1_000_000_000;

/// Failure while opening, planning, or presenting a MIRX frame sequence.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum FramesError {
    Read(mirx::reader::ReadError),
    Frames(MirxFramesCoreError),
    Playback(FrameDecodeError),
    Texture(crate::render::RenderError),
    UnsupportedFormat(mirx::image::ColorFormat),
    UnsupportedLayout(mirx::image::SampleLayout),
    NoFramesChunk,
    DimensionOverflow,
    AllocationSizeOverflow,
    MemoryLimit,
    ExternalMemoryRequired,
    CanvasLocked,
}

impl core::fmt::Display for FramesError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Read(err) => write!(f, "mirx frames container error: {err}"),
            Self::Frames(err) => write!(f, "mirx frames metadata error: {err}"),
            Self::Playback(err) => write!(f, "mirx frame decode failed: {err}"),
            Self::Texture(err) => write!(f, "mirx frame texture layout invalid: {err:?}"),
            Self::UnsupportedFormat(fmt) => {
                write!(f, "mirx frames format {fmt:?} not supported by mirui")
            }
            Self::UnsupportedLayout(layout) => {
                write!(
                    f,
                    "mirx frames sample layout {layout:?} not supported by mirui"
                )
            }
            Self::NoFramesChunk => f.write_str("mirx file has no FRAMES chunk"),
            Self::DimensionOverflow => f.write_str("mirx frames dimensions exceed u16"),
            Self::AllocationSizeOverflow => f.write_str("mirx frames buffer size overflow"),
            Self::MemoryLimit => f.write_str("mirx frames playback exceeds the memory limit"),
            Self::ExternalMemoryRequired => {
                f.write_str("mirx frames output or workspace requires caller-owned memory")
            }
            Self::CanvasLocked => {
                f.write_str("live frames canvas is currently borrowed for reading")
            }
        }
    }
}

impl core::error::Error for FramesError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            Self::Read(err) => Some(err),
            Self::Frames(err) => Some(err),
            Self::Playback(err) => Some(err),
            Self::Texture(_)
            | Self::UnsupportedFormat(_)
            | Self::UnsupportedLayout(_)
            | Self::NoFramesChunk
            | Self::DimensionOverflow
            | Self::AllocationSizeOverflow
            | Self::MemoryLimit
            | Self::ExternalMemoryRequired
            | Self::CanvasLocked => None,
        }
    }
}

impl From<mirx::reader::ReadError> for FramesError {
    fn from(error: mirx::reader::ReadError) -> Self {
        Self::Read(error)
    }
}

impl From<MirxFramesCoreError> for FramesError {
    fn from(error: MirxFramesCoreError) -> Self {
        Self::Frames(error)
    }
}

impl From<FrameDecodeError> for FramesError {
    fn from(error: FrameDecodeError) -> Self {
        Self::Playback(error)
    }
}

impl From<SurfaceTextureError> for FramesError {
    fn from(error: SurfaceTextureError) -> Self {
        match error {
            SurfaceTextureError::UnsupportedFormat(format) => Self::UnsupportedFormat(format),
            SurfaceTextureError::UnsupportedLayout(layout) => Self::UnsupportedLayout(layout),
            SurfaceTextureError::DimensionOverflow => Self::DimensionOverflow,
            SurfaceTextureError::Texture(error) => Self::Texture(error),
        }
    }
}

/// Cheap geometry and timing metadata probed from a MIRX `FRAMES` chunk without
/// decoding any frames.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FramesMeta {
    pub width: u16,
    pub height: u16,
    pub format: ColorFormat,
    pub frame_count: u32,
    pub timescale_hz: u32,
    pub play_count: u32,
    pub max_frame_groups: usize,
}

impl FramesMeta {
    pub const fn texture_meta(self) -> TextureMeta {
        TextureMeta {
            width: self.width,
            height: self.height,
            format: self.format,
        }
    }
}

/// Preflighted MIRX frame sequence with exact reusable storage requirements.
#[derive(Clone, Copy, Debug)]
pub struct FramesPlan<'source> {
    inner: FramesPlaybackPlan<'source>,
    meta: FramesMeta,
}

/// Caller-owned storage retained by a MIRX frame playback session.
///
/// Any buffer slice whose length is at least the planned requirement and whose
/// base address satisfies the planned alignment is accepted directly.
pub struct FramesStorage<'source, 'storage> {
    pub groups: &'storage mut [Option<mirx::image::UnitGroup<'source>>],
    pub canvas: &'storage mut [u8],
    pub workspace: &'storage mut [u8],
    pub backup: &'storage mut [u8],
}

fn open_frames_chunk<'a>(
    bytes: &'a [u8],
    limits: &mirx::reader::PayloadLimits,
) -> Result<(mirx::ChunkRef<'a>, FramesView<'a>), FramesError> {
    let read_options = mirx::reader::ReadOptions::new().with_payload_limits(limits);
    let reader = mirx::Reader::open_for::<FramesView<'_>>(bytes, &read_options)?;
    let chunk = match reader.primary() {
        Some(primary) if primary.chunk_type() == mirx::ChunkType::FRAMES => primary,
        Some(_) => return Err(FramesError::NoFramesChunk),
        None => reader
            .single_chunk(mirx::ChunkType::FRAMES)
            .map_err(|_| FramesError::NoFramesChunk)?,
    };
    let frames = chunk.frames(limits)?.ok_or(FramesError::NoFramesChunk)?;
    Ok((chunk, frames))
}

fn frames_meta(frames: FramesView<'_>) -> Result<FramesMeta, FramesError> {
    let surface = frames.surface();
    if surface.plane_count() != 1 {
        return Err(FramesError::UnsupportedLayout(surface.sample_layout()));
    }
    let source_format = surface
        .sample_layout()
        .color_format()
        .ok_or(FramesError::UnsupportedLayout(surface.sample_layout()))?;
    let format = map_mirx_format(source_format)?;
    let seq = frames.sequence();
    Ok(FramesMeta {
        width: surface
            .width()
            .try_into()
            .map_err(|_| FramesError::DimensionOverflow)?,
        height: surface
            .height()
            .try_into()
            .map_err(|_| FramesError::DimensionOverflow)?,
        format,
        frame_count: seq.frame_count(),
        timescale_hz: seq.timescale_hz(),
        play_count: seq.play_count(),
        max_frame_groups: frames.group_workspace_len(),
    })
}

impl<'source> FramesPlan<'source> {
    /// Preflights an already-opened [`FramesView`] using caller-owned group slots.
    pub fn from_frames_view(
        frames: FramesView<'source>,
        options: MirxDecodeOptions,
        group_slots: &mut [Option<mirx::image::UnitGroup<'source>>],
    ) -> Result<Self, FramesError> {
        let meta = frames_meta(frames)?;
        let limits = options.limits();
        let inner = frames.playback_plan_for(options.decode_request(), &limits, group_slots)?;
        Ok(Self { inner, meta })
    }

    /// Pin the stable payload that supplied this plan without copying its data.
    pub fn retain<B: AsRef<[u8]>>(
        self,
        payload: B,
    ) -> Result<OwnedFramesPlaybackPlan<B>, FrameDecodeError> {
        self.inner.retain(payload)
    }

    pub const fn meta(self) -> FramesMeta {
        self.meta
    }

    pub const fn texture_meta(self) -> TextureMeta {
        self.meta.texture_meta()
    }

    pub const fn frame_count(self) -> u32 {
        self.meta.frame_count
    }

    pub const fn timescale_hz(self) -> u32 {
        self.meta.timescale_hz
    }

    pub const fn play_count(self) -> u32 {
        self.meta.play_count
    }

    pub fn duration_ticks(self, frame: u32) -> Option<u32> {
        self.inner
            .frames()
            .frame(frame)
            .map(|presentation| presentation.duration_ticks())
    }

    pub const fn timeline(self) -> FrameTimeline<'source> {
        self.inner.frames().timeline()
    }

    pub fn frame_at_ticks(self, elapsed_ticks: u64) -> Option<FramePosition> {
        self.timeline().locate(elapsed_ticks)
    }

    pub const fn group_workspace_len(self) -> usize {
        self.inner.group_workspace_len()
    }

    pub const fn canvas_requirements(self) -> BufferRequirements {
        self.inner.canvas_requirements()
    }

    pub const fn workspace_requirements(self) -> BufferRequirements {
        self.inner.workspace_requirements()
    }

    pub const fn backup_requirements(self) -> BufferRequirements {
        self.inner.backup_requirements()
    }

    pub const fn decode_request(self) -> mirx::image::DecodeRequest {
        self.inner.request()
    }

    pub const fn input_sync(self) -> mirx::image::CacheSync {
        self.inner.input_sync()
    }

    pub const fn output_sync(self) -> mirx::image::CacheSync {
        self.inner.output_sync()
    }

    pub const fn input_alignment(self) -> mirx::types::ByteAlignment {
        self.inner.input_alignment()
    }

    pub const fn input_addresses_are_aligned(self) -> bool {
        self.inner.input_addresses_are_aligned()
    }

    /// Binds reusable playback storage without reading encoded DATA again.
    pub fn bind<'storage>(
        self,
        storage: FramesStorage<'source, 'storage>,
    ) -> Result<FramesSession<'source, 'storage>, FramesError> {
        let FramesStorage {
            groups,
            canvas,
            workspace,
            backup,
        } = storage;
        let timeline = self.timeline();
        Ok(FramesSession {
            inner: self.inner.bind(PlaybackStorage {
                groups,
                canvas,
                workspace,
                backup,
            })?,
            timeline,
        })
    }
}

/// Stateful MIRX frame decoder borrowing all mutable playback storage.
pub struct FramesSession<'source, 'storage> {
    inner: FrameSession<'source, 'storage>,
    timeline: FrameTimeline<'source>,
}

impl FramesSession<'_, '_> {
    pub const fn current_frame(&self) -> Option<u32> {
        self.inner.current_frame()
    }

    pub const fn decode_request(&self) -> mirx::image::DecodeRequest {
        self.inner.request()
    }

    pub const fn input_sync(&self) -> mirx::image::CacheSync {
        self.inner.input_sync()
    }

    pub const fn output_sync(&self) -> mirx::image::CacheSync {
        self.inner.output_sync()
    }

    /// Saves the decoder position for the same canvas and backup.
    pub const fn cursor(&self) -> FrameCursor {
        self.inner.cursor()
    }

    pub fn reset(&mut self) {
        self.inner.reset();
    }

    /// Presents one frame as a borrowed render texture.
    pub fn present(&mut self, frame: u32) -> Result<Texture<'_>, FramesError> {
        let surface = self.inner.present(frame)?;
        texture_from_surface(surface).map_err(Into::into)
    }

    /// Resolves an absolute sequence tick and presents its frame.
    ///
    /// `Ok(None)` means a finite play count has completed.
    pub fn present_at_ticks(
        &mut self,
        elapsed_ticks: u64,
    ) -> Result<Option<(FramePosition, Texture<'_>)>, FramesError> {
        let Some(position) = self.timeline.locate(elapsed_ticks) else {
            return Ok(None);
        };
        let texture = self.present(position.frame())?;
        Ok(Some((position, texture)))
    }
}

#[derive(Clone, Copy, Debug)]
struct PlaybackClock {
    timescale_hz: u32,
    cycle_ticks: u64,
    total_ticks: Option<u128>,
    looping: bool,
    elapsed_scaled: u128,
    next_change_tick: u128,
    finished: bool,
}

impl PlaybackClock {
    fn new(timeline: FrameTimeline<'_>) -> Self {
        let cycle_ticks = timeline.cycle_duration_ticks();
        let first_duration = u128::from(timeline.duration_ticks(0).unwrap_or(0));
        Self {
            timescale_hz: timeline.timescale_hz(),
            cycle_ticks,
            total_ticks: timeline.total_duration_ticks(),
            looping: false,
            elapsed_scaled: 0,
            next_change_tick: first_duration,
            finished: timeline.frame_count() <= 1 || cycle_ticks == 0,
        }
    }

    fn set_looping(&mut self, looping: bool) {
        self.looping = looping;
        if looping && self.cycle_ticks > 0 {
            self.finished = false;
        }
    }

    fn reset(&mut self) {
        self.elapsed_scaled = 0;
        self.next_change_tick = 0;
        self.finished = false;
    }

    fn advance_ns(&mut self, dt_ns: u64) -> Option<u128> {
        if (self.finished && !self.looping) || self.cycle_ticks == 0 {
            return None;
        }
        self.elapsed_scaled = self
            .elapsed_scaled
            .saturating_add(u128::from(dt_ns) * u128::from(self.timescale_hz));
        let elapsed = self.elapsed_scaled / NANOS_PER_SECOND;
        if elapsed < self.next_change_tick {
            return None;
        }
        Some(elapsed)
    }

    fn resolve_elapsed(&mut self, timeline: FrameTimeline<'_>, elapsed: u128) -> Option<u32> {
        let finished = !self.looping && self.total_ticks.is_some_and(|total| elapsed >= total);
        if finished {
            self.finished = true;
            self.next_change_tick = elapsed;
            Some(timeline.frame_count().saturating_sub(1))
        } else {
            let within_cycle = (elapsed % u128::from(self.cycle_ticks)) as u64;
            let position = timeline.locate(within_cycle)?;
            let remaining = timeline
                .duration_ticks(position.frame())?
                .saturating_sub(position.elapsed_ticks());
            self.finished = false;
            self.next_change_tick = elapsed.saturating_add(u128::from(remaining));
            Some(position.frame())
        }
    }

    fn sync_to_frame(&mut self, timeline: FrameTimeline<'_>, frame: u32) {
        let mut start_tick = 0u128;
        for index in 0..frame {
            start_tick =
                start_tick.saturating_add(u128::from(timeline.duration_ticks(index).unwrap_or(0)));
        }
        let duration = u128::from(timeline.duration_ticks(frame).unwrap_or(0));
        self.elapsed_scaled = start_tick.saturating_mul(NANOS_PER_SECOND);
        self.next_change_tick = start_tick.saturating_add(duration);
        self.finished = timeline.frame_count() <= 1 || self.cycle_ticks == 0;
    }
}

/// Owned MIRX frame sequence player with pre-allocated aligned playback buffers.
///
/// Once opened, [`present`](Self::present), [`advance_ns`](Self::advance_ns), and
/// [`advance_ms`](Self::advance_ms) perform zero heap allocations. Call
/// [`into_live`](Self::into_live) to obtain a shared [`Texture<'static>`] that
/// updates in place for declarative `ui! { Image(...) }` widgets.
pub struct Frames {
    plan: OwnedFramesPlaybackPlan<SharedBytes>,
    meta: FramesMeta,
    groups: Vec<FrameGroupSlot>,
    canvas: AlignedBytes,
    workspace: AlignedBytes,
    backup: AlignedBytes,
    cursor: FrameCursor,
    clock: PlaybackClock,
    memory_bytes: usize,
}

impl Frames {
    /// Probes geometry, frame count, timescale, and peak group slots without
    /// decoding any frames, using target-default limits.
    pub fn probe_mirx(bytes: &[u8]) -> Result<FramesMeta, FramesError> {
        Self::probe_mirx_with(bytes, MirxDecodeOptions::new())
    }

    /// Probes frame sequence metadata under explicit decode limits.
    pub fn probe_mirx_with(
        bytes: &[u8],
        options: MirxDecodeOptions,
    ) -> Result<FramesMeta, FramesError> {
        let limits = options.limits();
        let (_, frames) = open_frames_chunk(bytes, &limits)?;
        frames_meta(frames)
    }

    /// Preflights a MIRX frame sequence into a zero-allocation caller-owned plan.
    ///
    /// `group_slots` is temporary planning storage (at least
    /// `Frames::probe_mirx(bytes)?.max_frame_groups`) and may be reused when
    /// binding [`FramesStorage`].
    pub fn plan_mirx<'source>(
        bytes: &'source [u8],
        options: MirxDecodeOptions,
        group_slots: &mut [Option<mirx::image::UnitGroup<'source>>],
    ) -> Result<FramesPlan<'source>, FramesError> {
        let limits = options.limits();
        let (_, frames) = open_frames_chunk(bytes, &limits)?;
        FramesPlan::from_frames_view(frames, options, group_slots)
    }

    /// Opens a MIRX container and allocates reusable aligned playback buffers
    /// using target-default limits. Frame 0 is decoded eagerly.
    pub fn from_mirx(bytes: impl Into<SharedBytes>) -> Result<Self, FramesError> {
        Self::from_mirx_with(bytes, MirxDecodeOptions::new())
    }

    /// Opens a MIRX container with explicit decode options and memory limits.
    /// Frame 0 is decoded eagerly.
    pub fn from_mirx_with(
        bytes: impl Into<SharedBytes>,
        options: MirxDecodeOptions,
    ) -> Result<Self, FramesError> {
        let bytes: SharedBytes = bytes.into();
        let limits = options.limits();
        let payload_range = {
            let (chunk, _) = open_frames_chunk(&bytes, &limits)?;
            chunk.payload_range()
        };
        let payload = bytes
            .slice(payload_range)
            .ok_or(FramesError::NoFramesChunk)?;
        Self::from_payload_with(payload, options)
    }

    /// Opens a standalone MIRX `FRAMES` payload using target-default limits.
    /// Frame 0 is decoded eagerly.
    pub fn from_payload(payload: impl Into<SharedBytes>) -> Result<Self, FramesError> {
        Self::from_payload_with(payload, MirxDecodeOptions::new())
    }

    /// Opens a standalone MIRX `FRAMES` payload with explicit decode options.
    /// Frame 0 is decoded eagerly.
    pub fn from_payload_with(
        payload: impl Into<SharedBytes>,
        options: MirxDecodeOptions,
    ) -> Result<Self, FramesError> {
        let request = options.decode_request();
        request
            .validate_reconstruction()
            .map_err(|_| FramesError::ExternalMemoryRequired)?;
        if request.output() != MemoryPlacement::Cpu || request.workspace() != MemoryPlacement::Cpu {
            return Err(FramesError::ExternalMemoryRequired);
        }

        let payload: SharedBytes = payload.into();
        let limits = options.limits();
        let mut remaining = options.memory_limit();

        let (owned_plan, meta, canvas, workspace, backup, groups, cursor, clock) = {
            let frames = FramesView::open(&payload, &limits)?;
            let group_count = frames.group_workspace_len();
            let planning_bytes = group_count
                .checked_mul(size_of::<Option<mirx::image::UnitGroup<'_>>>())
                .ok_or(FramesError::AllocationSizeOverflow)?;
            if planning_bytes > remaining {
                return Err(FramesError::MemoryLimit);
            }
            let mut planning_groups =
                alloc_slots::<Option<mirx::image::UnitGroup<'_>>>(group_count)?;
            let plan = FramesPlan::from_frames_view(frames, options, &mut planning_groups)?;
            let meta = plan.meta();
            let timeline = plan.timeline();
            let clock = PlaybackClock::new(timeline);

            for req in [
                plan.canvas_requirements(),
                plan.workspace_requirements(),
                plan.backup_requirements(),
            ] {
                remaining = remaining
                    .checked_sub(req.byte_len())
                    .ok_or(FramesError::MemoryLimit)?;
                remaining = remaining
                    .checked_sub(req.base_alignment().get() as usize - 1)
                    .ok_or(FramesError::MemoryLimit)?;
            }
            // Planning slots remain live until frame 0 finishes decoding.
            if planning_bytes > remaining {
                return Err(FramesError::MemoryLimit);
            }
            let record_bytes = plan
                .group_workspace_len()
                .checked_mul(size_of::<FrameGroupSlot>())
                .ok_or(FramesError::AllocationSizeOverflow)?;
            remaining
                .checked_sub(record_bytes)
                .ok_or(FramesError::MemoryLimit)?;

            let mut canvas = alloc_aligned(plan.canvas_requirements())?;
            let mut workspace = alloc_aligned(plan.workspace_requirements())?;
            let mut backup = alloc_aligned(plan.backup_requirements())?;

            let mut session = plan.bind(FramesStorage {
                groups: &mut planning_groups,
                canvas: canvas.as_mut_slice(),
                workspace: workspace.as_mut_slice(),
                backup: backup.as_mut_slice(),
            })?;
            session.present(0)?;
            let cursor = session.cursor();
            drop(planning_groups);

            let group_slots = plan.group_workspace_len();
            let owned_plan = plan.retain(payload.clone())?;
            let groups = alloc_slots::<FrameGroupSlot>(group_slots)?;
            (
                owned_plan, meta, canvas, workspace, backup, groups, cursor, clock,
            )
        };

        let memory_bytes = canvas
            .capacity()
            .saturating_add(workspace.capacity())
            .saturating_add(backup.capacity())
            .saturating_add(
                groups
                    .capacity()
                    .saturating_mul(size_of::<FrameGroupSlot>()),
            );

        Ok(Self {
            plan: owned_plan,
            meta,
            groups,
            canvas,
            workspace,
            backup,
            cursor,
            clock,
            memory_bytes,
        })
    }

    pub const fn meta(&self) -> FramesMeta {
        self.meta
    }

    pub fn timeline(&self) -> FrameTimeline<'_> {
        self.plan
            .frames()
            .expect("validated immutable FRAMES payload")
            .timeline()
    }

    pub const fn current_frame(&self) -> Option<u32> {
        self.cursor.current_frame()
    }

    pub const fn is_finished(&self) -> bool {
        self.clock.finished
    }

    /// Total heap bytes retained by this player (canvas, workspace, backup,
    /// group records, and any owned payload buffer).
    pub const fn memory_bytes(&self) -> usize {
        self.memory_bytes
    }

    /// Overrides finite `play_count` to loop continuously during [`Self::advance_ns`]
    /// / [`Self::advance_ms`] playback (useful for inspectors and previews).
    pub fn with_looping(mut self, looping: bool) -> Self {
        self.clock.set_looping(looping);
        self
    }

    /// Toggles continuous looping override during [`Self::advance_ns`] / [`Self::advance_ms`].
    pub fn set_looping(&mut self, looping: bool) {
        self.clock.set_looping(looping);
    }

    /// Resets playback clock and decoder cursor back to the initial state.
    pub fn reset(&mut self) {
        self.cursor = FrameCursor::default();
        self.clock.reset();
    }

    /// Borrows the currently decoded frame as a [`Texture`] without re-decoding.
    pub fn current_texture(&self) -> Result<Texture<'_>, FramesError> {
        let frames = self.plan.frames()?;
        let memory = self.plan.memory_plan();
        let bytes = &self.canvas.as_slice()[..memory.byte_len() as usize];
        texture_from_plan(memory, bytes, frames.color_table()).map_err(Into::into)
    }

    /// Decodes (if necessary) and borrows `frame` as a [`Texture`], performing
    /// zero heap allocations.
    pub fn present(&mut self, frame: u32) -> Result<Texture<'_>, FramesError> {
        let mut session = self.plan.bind(
            OwnedPlaybackStorage {
                groups: &mut self.groups,
                canvas: self.canvas.as_mut_slice(),
                workspace: self.workspace.as_mut_slice(),
                backup: self.backup.as_mut_slice(),
            },
            &self.cursor,
        )?;
        let _ = session.present(frame)?;
        self.cursor = session.cursor();
        let timeline = self
            .plan
            .frames()
            .expect("validated immutable FRAMES payload")
            .timeline();
        self.clock.sync_to_frame(timeline, frame);
        self.current_texture()
    }

    /// Resolves an absolute sequence tick and presents its frame.
    ///
    /// Returns `Ok(None)` when a finite `play_count` has completed.
    pub fn present_at_ticks(
        &mut self,
        elapsed_ticks: u64,
    ) -> Result<Option<(FramePosition, Texture<'_>)>, FramesError> {
        let Some(position) = self.timeline().locate(elapsed_ticks) else {
            return Ok(None);
        };
        let texture = self.present(position.frame())?;
        Ok(Some((position, texture)))
    }

    /// Resolves an absolute elapsed millisecond timestamp and presents its frame.
    ///
    /// Returns `Ok(None)` when a finite `play_count` has completed.
    pub fn present_at_ms(&mut self, elapsed_ms: u64) -> Result<Option<Texture<'_>>, FramesError> {
        let ticks = (u128::from(elapsed_ms) * u128::from(self.meta.timescale_hz)) / 1_000;
        let Ok(elapsed_ticks) = u64::try_from(ticks) else {
            return Ok(None);
        };
        let Some(position) = self.timeline().locate(elapsed_ticks) else {
            return Ok(None);
        };
        let texture = self.present(position.frame())?;
        Ok(Some(texture))
    }

    /// Advances playback by `dt_ns` nanoseconds using drift-free integer
    /// accumulation. Returns `Ok(Some(texture))` only when a frame transition
    /// occurred, or `Ok(None)` when the current frame stays displayed.
    pub fn advance_ns(&mut self, dt_ns: u64) -> Result<Option<Texture<'_>>, FramesError> {
        let Some(elapsed) = self.clock.advance_ns(dt_ns) else {
            return Ok(None);
        };
        let target = {
            let frames = self.plan.frames()?;
            let Some(target) = self.clock.resolve_elapsed(frames.timeline(), elapsed) else {
                return Ok(None);
            };
            target
        };
        if self.cursor.current_frame() == Some(target) {
            return Ok(None);
        }
        let mut session = self.plan.bind(
            OwnedPlaybackStorage {
                groups: &mut self.groups,
                canvas: self.canvas.as_mut_slice(),
                workspace: self.workspace.as_mut_slice(),
                backup: self.backup.as_mut_slice(),
            },
            &self.cursor,
        )?;
        let _ = session.present(target)?;
        self.cursor = session.cursor();
        self.current_texture().map(Some)
    }

    /// Advances playback by `dt_ms` milliseconds. Returns `Ok(Some(texture))`
    /// only when a frame transition occurred.
    pub fn advance_ms(&mut self, dt_ms: u32) -> Result<Option<Texture<'_>>, FramesError> {
        self.advance_ns(u64::from(dt_ms).saturating_mul(1_000_000))
    }

    /// Converts this player into a [`LiveFrames`] controller paired with a shared
    /// [`Texture<'static>`] that updates in place on each frame advance.
    ///
    /// Indexed color formats are not supported in shared-pixel mode and return
    /// [`FramesError::UnsupportedFormat`].
    pub fn into_live(self) -> Result<(LiveFrames, Texture<'static>), FramesError> {
        let descriptor = self.plan.surface();
        if let Some(format) = descriptor.sample_layout().color_format()
            && format.indexed_bit_depth().is_some()
        {
            return Err(FramesError::UnsupportedFormat(format));
        }
        let stride = self
            .plan
            .memory_plan()
            .plane(0)
            .ok_or(FramesError::UnsupportedLayout(descriptor.sample_layout()))?
            .stride() as usize;
        let canvas = SharedTexturePixels::new(self.canvas);
        let texture = Texture::from_shared_pixels(
            canvas.clone(),
            self.meta.width,
            self.meta.height,
            self.meta.format,
        )
        .and_then(|tex| tex.with_stride(stride))
        .map_err(FramesError::Texture)?;
        let live = LiveFrames {
            plan: self.plan,
            meta: self.meta,
            groups: self.groups,
            canvas,
            workspace: self.workspace,
            backup: self.backup,
            cursor: self.cursor,
            clock: self.clock,
            memory_bytes: self.memory_bytes,
        };
        Ok((live, texture))
    }
}

/// Live-updating MIRX frame player driving a shared [`Texture<'static>`] in place.
///
/// Created via [`Frames::into_live`]. Updates perform zero heap allocations.
pub struct LiveFrames {
    plan: OwnedFramesPlaybackPlan<SharedBytes>,
    meta: FramesMeta,
    groups: Vec<FrameGroupSlot>,
    canvas: SharedTexturePixels,
    workspace: AlignedBytes,
    backup: AlignedBytes,
    cursor: FrameCursor,
    clock: PlaybackClock,
    memory_bytes: usize,
}

impl LiveFrames {
    pub const fn meta(&self) -> FramesMeta {
        self.meta
    }

    pub fn timeline(&self) -> FrameTimeline<'_> {
        self.plan
            .frames()
            .expect("validated immutable FRAMES payload")
            .timeline()
    }

    pub const fn current_frame(&self) -> Option<u32> {
        self.cursor.current_frame()
    }

    pub const fn is_finished(&self) -> bool {
        self.clock.finished
    }

    pub const fn memory_bytes(&self) -> usize {
        self.memory_bytes
    }

    pub fn with_looping(mut self, looping: bool) -> Self {
        self.clock.set_looping(looping);
        self
    }

    pub fn set_looping(&mut self, looping: bool) {
        self.clock.set_looping(looping);
    }

    /// Returns `true` if `texture` is backed by this player's shared canvas.
    pub fn matches_texture(&self, texture: &Texture<'static>) -> bool {
        texture.uses_shared_pixels(&self.canvas)
    }

    /// Resets playback clock and decoder cursor back to the initial state.
    pub fn reset(&mut self) {
        self.cursor = FrameCursor::default();
        self.clock.reset();
    }

    /// Decodes `frame` in place into the shared texture. Returns `Ok(true)` if
    /// the frame changed, `Ok(false)` if already displaying `frame`, or
    /// `Err(FramesError::CanvasLocked)` if a pixel read guard is active.
    pub fn present(&mut self, frame: u32) -> Result<bool, FramesError> {
        if frame >= self.meta.frame_count {
            return Err(FramesError::Playback(FrameDecodeError::FrameOutOfBounds(
                frame,
            )));
        }
        if self.cursor.current_frame() == Some(frame) {
            let timeline = self
                .plan
                .frames()
                .expect("validated immutable FRAMES payload")
                .timeline();
            self.clock.sync_to_frame(timeline, frame);
            return Ok(false);
        }
        let canvas = self.canvas.clone();
        let outcome = canvas.update(|canvas_bytes| -> Result<(), FramesError> {
            let mut session = self.plan.bind(
                OwnedPlaybackStorage {
                    groups: &mut self.groups,
                    canvas: canvas_bytes,
                    workspace: self.workspace.as_mut_slice(),
                    backup: self.backup.as_mut_slice(),
                },
                &self.cursor,
            )?;
            let _ = session.present(frame)?;
            self.cursor = session.cursor();
            Ok(())
        });
        match outcome {
            Some(Ok(())) => {
                let timeline = self
                    .plan
                    .frames()
                    .expect("validated immutable FRAMES payload")
                    .timeline();
                self.clock.sync_to_frame(timeline, frame);
                Ok(true)
            }
            Some(Err(err)) => Err(err),
            None => Err(FramesError::CanvasLocked),
        }
    }

    /// Advances playback by `dt_ns` nanoseconds using drift-free integer
    /// accumulation. Returns `Ok(true)` if the shared texture was updated.
    pub fn advance_ns(&mut self, dt_ns: u64) -> Result<bool, FramesError> {
        let Some(elapsed) = self.clock.advance_ns(dt_ns) else {
            return Ok(false);
        };
        let canvas = self.canvas.clone();
        let outcome = canvas.update(|canvas_bytes| -> Result<bool, FramesError> {
            let mut session = self.plan.bind(
                OwnedPlaybackStorage {
                    groups: &mut self.groups,
                    canvas: canvas_bytes,
                    workspace: self.workspace.as_mut_slice(),
                    backup: self.backup.as_mut_slice(),
                },
                &self.cursor,
            )?;
            let timeline = session.frames().timeline();
            let Some(target) = self.clock.resolve_elapsed(timeline, elapsed) else {
                return Ok(false);
            };
            let changed = self.cursor.current_frame() != Some(target);
            if changed {
                let _ = session.present(target)?;
                self.cursor = session.cursor();
            }
            Ok(changed)
        });
        match outcome {
            Some(result) => result,
            None => Err(FramesError::CanvasLocked),
        }
    }

    /// Advances playback by `dt_ms` milliseconds. Returns `Ok(true)` if the
    /// shared texture was updated.
    pub fn advance_ms(&mut self, dt_ms: u32) -> Result<bool, FramesError> {
        self.advance_ns(u64::from(dt_ms).saturating_mul(1_000_000))
    }
}

fn alloc_aligned(requirements: BufferRequirements) -> Result<AlignedBytes, FramesError> {
    AlignedBytes::zeroed(
        requirements.byte_len(),
        requirements.base_alignment().get() as usize,
    )
    .ok_or(FramesError::AllocationSizeOverflow)
}

fn alloc_slots<T: Default>(count: usize) -> Result<Vec<T>, FramesError> {
    let mut slots = Vec::new();
    slots
        .try_reserve_exact(count)
        .map_err(|_| FramesError::AllocationSizeOverflow)?;
    slots.resize_with(count, T::default);
    Ok(slots)
}

#[cfg(test)]
#[path = "../../tests/unit/render/frames.rs"]
mod tests;
