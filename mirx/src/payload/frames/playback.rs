use super::{
    BlendMode, DisposalMode, FrameGroupSlot, FrameGroups, FrameSequence, FramesError, FramesView,
};
use crate::{
    ByteAlignment, PayloadLimits,
    coding::{BuiltInCodecs, UnitCodec, UnitCodecError},
    image::{
        AccessCapabilities, BufferRequirementError, BufferRequirements, CacheSync, CoverageBudget,
        DecodeRequest, DecodeRequestError, DecodedUnit, EncodedImageError, Preflight,
        ReferenceMode, SurfaceDescriptor, SurfaceMemoryPlan, SurfacePlanError, SurfaceRequirements,
        SurfaceView, UnitGroup, plan_unit_with_codec, split_unit_workspace,
    },
};

/// Validated reconstruction of one presentation frame into a caller-owned canvas.
///
/// The canvas is initialized for an independent frame and retained for a
/// previous-reference frame. One caller-owned unit workspace is reused for all
/// selected units. Disposal is applied explicitly after presentation so its
/// lifetime cannot be hidden inside decoding.
#[derive(Debug)]
pub struct FrameDecodePlan<'a, 'g> {
    groups: FrameGroups<'a, 'g>,
    memory: SurfaceMemoryPlan,
    request: DecodeRequest,
    workspace: BufferRequirements,
    backup: BufferRequirements,
    composition: super::FrameComposition,
    initialize_canvas: bool,
    units: u64,
    work: u64,
    input_bytes: u64,
    input_alignment: ByteAlignment,
    input_addresses_aligned: bool,
    checksum_bytes: u64,
}

/// Checked post-presentation operation for one frame.
#[derive(Debug)]
pub struct FrameDisposalPlan<'a, 'g> {
    groups: FrameGroups<'a, 'g>,
    memory: SurfaceMemoryPlan,
    backup: BufferRequirements,
    composition: super::FrameComposition,
    work: u64,
}

impl<'a, 'g> FrameGroups<'a, 'g> {
    /// Plans disposal without scanning or decoding the frame payload.
    pub fn disposal_plan(
        self,
        requirements: SurfaceRequirements,
    ) -> Result<FrameDisposalPlan<'a, 'g>, FrameDecodeError> {
        self.disposal_plan_with(requirements, ByteAlignment::ONE)
    }

    fn disposal_plan_with(
        self,
        requirements: SurfaceRequirements,
        backup_alignment: ByteAlignment,
    ) -> Result<FrameDisposalPlan<'a, 'g>, FrameDecodeError> {
        let memory = self
            .frames()
            .surface()
            .memory_plan(requirements)
            .map_err(FrameDecodeError::Memory)?;
        let composition = self.presentation().composition();
        let (backup, work) =
            FrameDisposalPlan::requirements(memory, composition, backup_alignment)?;
        Ok(FrameDisposalPlan {
            groups: self,
            memory,
            backup,
            composition,
            work,
        })
    }
}

impl<'a, 'g> FrameGroups<'a, 'g> {
    /// Preflights scalar syntax, selected DATA integrity and caller memory needs.
    pub fn decode_plan(
        self,
        requirements: SurfaceRequirements,
        limits: &PayloadLimits,
    ) -> Result<FrameDecodePlan<'a, 'g>, FrameDecodeError> {
        self.decode_plan_for_with(&BuiltInCodecs, DecodeRequest::new(requirements), limits)
    }

    /// Preflights one frame via `codec`, falling back to built-in scalar codecs.
    pub fn decode_plan_with<C: UnitCodec + ?Sized>(
        self,
        codec: &C,
        requirements: SurfaceRequirements,
        limits: &PayloadLimits,
    ) -> Result<FrameDecodePlan<'a, 'g>, FrameDecodeError> {
        self.decode_plan_for_with(codec, DecodeRequest::new(requirements), limits)
    }

    /// Preflights one frame for explicit execution and memory policy.
    pub fn decode_plan_for(
        self,
        request: DecodeRequest,
        limits: &PayloadLimits,
    ) -> Result<FrameDecodePlan<'a, 'g>, FrameDecodeError> {
        self.decode_plan_for_with(&BuiltInCodecs, request, limits)
    }

    /// Preflights one frame for explicit execution/memory policy via `codec`.
    pub fn decode_plan_for_with<C: UnitCodec + ?Sized>(
        self,
        codec: &C,
        request: DecodeRequest,
        limits: &PayloadLimits,
    ) -> Result<FrameDecodePlan<'a, 'g>, FrameDecodeError> {
        request
            .validate_reconstruction()
            .map_err(FrameDecodeError::Request)?;
        let presentation = self.presentation();
        let composition = presentation.composition();
        let memory = self
            .frames()
            .surface()
            .memory_plan(request.requirements())
            .map_err(FrameDecodeError::Memory)?;
        if composition.blend() == BlendMode::SourceOver
            && !self
                .frames()
                .surface()
                .sample_layout()
                .supports_source_over()
        {
            return Err(FrameDecodeError::UnsupportedSourceOver(
                self.frames().surface().sample_layout(),
            ));
        }
        let initialize_canvas = self.reference() == ReferenceMode::Independent;
        let mut preflight = Preflight::new(limits, self.len()).map_err(FrameDecodeError::Image)?;
        if initialize_canvas {
            preflight
                .spend(u64::from(memory.byte_len()))
                .map_err(FrameDecodeError::Image)?;
        }
        let (backup, disposal_work) =
            FrameDisposalPlan::requirements(memory, composition, request.workspace_alignment())?;
        preflight
            .spend(disposal_work)
            .map_err(FrameDecodeError::Image)?;
        let mut workspace = 0u32;
        let mut input_bytes = 0u64;
        let mut input_alignment = ByteAlignment::ONE;
        let mut input_addresses_aligned = true;
        let mut checksum_bytes = 0u64;
        for (group_index, group) in self.iter().enumerate() {
            preflight
                .group_with(group_index, group, codec)
                .map_err(FrameDecodeError::Image)?;
            for (ordinal, unit) in group.iter().enumerate() {
                input_alignment = input_alignment.max(unit.input_alignment());
                input_addresses_aligned &= unit.data_address_is_aligned();
                let unit_memory = unit
                    .memory_plan(SurfaceRequirements::new())
                    .expect("preflighted frame unit geometry");
                let (needed_ws, profile_work) =
                    plan_unit_with_codec(unit, unit_memory, codec, request.workspace_alignment())
                        .map_err(FrameDecodeError::Codec)?;
                if composition.blend() == BlendMode::SourceOver {
                    preflight
                        .spend(
                            (unit_memory.sample_byte_len() as u64)
                                .checked_mul(4)
                                .ok_or(FrameDecodeError::SizeOverflow)?,
                        )
                        .map_err(FrameDecodeError::Image)?;
                }
                workspace = workspace.max(needed_ws);
                input_bytes = input_bytes
                    .checked_add(unit.data().len() as u64)
                    .ok_or(FrameDecodeError::SizeOverflow)?;
                let check = self
                    .unit_check_plan(group_index, ordinal)
                    .map_err(FrameDecodeError::Frames)?;
                checksum_bytes = checksum_bytes
                    .checked_add(u64::from(check.byte_len()))
                    .ok_or(FrameDecodeError::SizeOverflow)?;
                preflight
                    .spend(u64::from(check.byte_len()))
                    .map_err(FrameDecodeError::Image)?;
                check
                    .verify()
                    .map_err(FramesError::Media)
                    .map_err(FrameDecodeError::Frames)?;
                preflight
                    .spend_replay(
                        unit.data().len(),
                        unit_memory.sample_byte_len(),
                        profile_work,
                    )
                    .map_err(FrameDecodeError::Image)?;
            }
        }
        Ok(FrameDecodePlan {
            groups: self,
            memory,
            request,
            workspace: BufferRequirements::new(workspace, request.workspace_alignment())
                .map_err(FrameDecodeError::Memory)?,
            backup,
            composition,
            initialize_canvas,
            units: preflight.total_units(),
            work: preflight.work(),
            input_bytes,
            input_alignment,
            input_addresses_aligned,
            checksum_bytes,
        })
    }
}

impl<'a> FrameDecodePlan<'a, '_> {
    pub const fn request(&self) -> DecodeRequest {
        self.request
    }

    pub const fn input_sync(&self) -> CacheSync {
        self.request.input_sync()
    }

    pub const fn output_sync(&self) -> CacheSync {
        self.request.output_sync()
    }

    pub const fn memory_plan(&self) -> SurfaceMemoryPlan {
        self.memory
    }

    pub const fn workspace_requirements(&self) -> BufferRequirements {
        self.workspace
    }

    /// Retained storage needed until disposal; zero unless restore-previous is used.
    pub const fn backup_requirements(&self) -> BufferRequirements {
        self.backup
    }

    pub const fn composition(&self) -> super::FrameComposition {
        self.composition
    }

    pub const fn initializes_canvas(&self) -> bool {
        self.initialize_canvas
    }

    pub const fn unit_count(&self) -> u64 {
        self.units
    }

    pub const fn work(&self) -> u64 {
        self.work
    }

    pub const fn input_byte_len(&self) -> u64 {
        self.input_bytes
    }

    pub const fn input_alignment(&self) -> ByteAlignment {
        self.input_alignment
    }

    pub const fn input_addresses_are_aligned(&self) -> bool {
        self.input_addresses_aligned
    }

    pub const fn checksum_byte_len(&self) -> u64 {
        self.checksum_bytes
    }

    /// Applies this frame after validating both caller buffers.
    ///
    /// A previous-reference frame requires `canvas` to contain the preceding
    /// presented frame. Binding errors leave both buffers unchanged.
    pub fn decode_into<'output>(
        &self,
        canvas: &'output mut [u8],
        workspace: &mut [u8],
        backup: &mut [u8],
    ) -> Result<SurfaceView<'output>, FrameDecodeError>
    where
        'a: 'output,
    {
        self.decode_into_with(&mut BuiltInCodecs, canvas, workspace, backup)
    }

    /// Applies this frame using `codec` (falling back to built-in scalar decoders
    /// when `codec.plan_unit` returns `None`).
    pub fn decode_into_with<'output, C: UnitCodec + ?Sized>(
        &self,
        codec: &mut C,
        canvas: &'output mut [u8],
        workspace: &mut [u8],
        backup: &mut [u8],
    ) -> Result<SurfaceView<'output>, FrameDecodeError>
    where
        'a: 'output,
    {
        self.memory
            .buffer_requirements()
            .validate(canvas)
            .map_err(FrameDecodeError::Canvas)?;
        self.workspace
            .validate(workspace)
            .map_err(FrameDecodeError::Workspace)?;
        self.backup
            .validate(backup)
            .map_err(FrameDecodeError::Backup)?;
        let canvas = &mut canvas[..self.memory.byte_len() as usize];
        if self.composition.disposal() == DisposalMode::RestorePrevious {
            let backup = &mut backup[..self.memory.byte_len() as usize];
            if self.initialize_canvas {
                backup.fill(0);
            } else {
                backup.copy_from_slice(canvas);
            }
        }
        if self.initialize_canvas {
            canvas.fill(0);
        }
        let ws_align = self.request.workspace_alignment();
        for group in self.groups.iter() {
            for unit in group.iter() {
                let unit_memory = unit
                    .memory_plan(SurfaceRequirements::new())
                    .expect("immutable preflighted frame unit geometry");
                let decoded = if let Some(budget_res) = codec.plan_unit(unit, unit_memory) {
                    let budget = budget_res.map_err(FrameDecodeError::Codec)?;
                    let unit_len = unit_memory.byte_len() as usize;
                    let (unit_out, codec_ws) =
                        split_unit_workspace(workspace, unit_len, budget.workspace_bytes, ws_align)
                            .map_err(FrameDecodeError::Workspace)?;
                    let reference = (unit.reference() == ReferenceMode::Previous).then(|| {
                        SurfaceView::from_plan(
                            self.memory,
                            &*canvas,
                            self.groups.frames().color_table(),
                        )
                    });
                    codec
                        .decode_unit(unit, unit_memory, reference, unit_out, codec_ws)
                        .map_err(FrameDecodeError::Codec)?;
                    DecodedUnit::from_bytes(unit_memory, unit_out)
                } else {
                    let plan = unit
                        .decode_plan(SurfaceRequirements::new())
                        .map_err(|error| {
                            FrameDecodeError::Image(EncodedImageError::Unit {
                                group: 0,
                                ordinal: 0,
                                error,
                            })
                        })?;
                    if unit.coding().id() == crate::coding::CodingId::FRAME_DELTA {
                        let reference = SurfaceView::from_plan(
                            self.memory,
                            &*canvas,
                            self.groups.frames().color_table(),
                        );
                        plan.decode_from(reference, workspace)
                            .expect("validated frame reference and unit workspace")
                    } else {
                        plan.decode_into(workspace)
                            .expect("validated frame unit workspace")
                    }
                };
                match self.composition.blend() {
                    BlendMode::Replace => decoded
                        .copy_into(canvas, self.memory)
                        .expect("validated frame unit placement"),
                    BlendMode::SourceOver => decoded
                        .source_over_into(canvas, self.memory)
                        .expect("validated frame source-over placement"),
                }
            }
        }
        Ok(SurfaceView::from_plan(
            self.memory,
            canvas,
            self.groups.frames().color_table(),
        ))
    }

    /// Applies this frame's post-presentation disposal to the retained canvas.
    pub fn dispose_into(&self, canvas: &mut [u8], backup: &[u8]) -> Result<(), FrameDecodeError> {
        FrameDisposalPlan {
            groups: self.groups.clone(),
            memory: self.memory,
            backup: self.backup,
            composition: self.composition,
            work: 0,
        }
        .dispose_into(canvas, backup)
    }
}

impl FrameDisposalPlan<'_, '_> {
    fn requirements(
        memory: SurfaceMemoryPlan,
        composition: super::FrameComposition,
        backup_alignment: ByteAlignment,
    ) -> Result<(BufferRequirements, u64), FrameDecodeError> {
        let empty =
            BufferRequirements::new(0, ByteAlignment::ONE).map_err(FrameDecodeError::Memory)?;
        match composition.disposal() {
            DisposalMode::Keep => Ok((empty, 0)),
            DisposalMode::Clear => Ok((empty, u64::from(memory.byte_len()))),
            DisposalMode::RestorePrevious => Ok((
                BufferRequirements::new(
                    memory.byte_len(),
                    memory
                        .buffer_requirements()
                        .base_alignment()
                        .max(backup_alignment),
                )
                .map_err(FrameDecodeError::Memory)?,
                u64::from(memory.byte_len())
                    .checked_mul(2)
                    .ok_or(FrameDecodeError::SizeOverflow)?,
            )),
        }
    }

    pub const fn backup_requirements(&self) -> BufferRequirements {
        self.backup
    }

    pub const fn work(&self) -> u64 {
        self.work
    }

    /// Applies this frame's disposal without reading its encoded unit bytes.
    pub fn dispose_into(&self, canvas: &mut [u8], backup: &[u8]) -> Result<(), FrameDecodeError> {
        self.memory
            .buffer_requirements()
            .validate(canvas)
            .map_err(FrameDecodeError::Canvas)?;
        self.backup
            .validate(backup)
            .map_err(FrameDecodeError::Backup)?;
        let canvas = &mut canvas[..self.memory.byte_len() as usize];
        match self.composition.disposal() {
            DisposalMode::Keep => {}
            DisposalMode::Clear => {
                if let Some(region) = self.composition.region() {
                    self.memory.clear_region(canvas, region);
                } else {
                    for group in self.groups.iter() {
                        for unit in group.iter() {
                            for plane in 0..self.memory.surface().plane_count() {
                                if let Some(region) = unit.plane_region(plane) {
                                    self.memory.clear_plane_region(canvas, plane, region);
                                }
                            }
                        }
                    }
                }
            }
            DisposalMode::RestorePrevious => {
                canvas.copy_from_slice(&backup[..self.memory.byte_len() as usize]);
            }
        }
        Ok(())
    }
}

/// Stateful, allocation-free playback over a sectioned frame sequence.
///
/// All mutable storage is borrowed for the session lifetime. This keeps the
/// canvas and restore-previous snapshot paired across sequential calls while
/// allowing random seeks to restart from the closest recovery frame.
#[derive(Debug)]
pub struct FrameSession<'a, 'storage> {
    frames: FramesView<'a>,
    request: DecodeRequest,
    limits: PayloadLimits,
    memory: SurfaceMemoryPlan,
    group_workspace_len: usize,
    backup_requirements: BufferRequirements,
    group_workspace: GroupWorkspace<'a, 'storage>,
    canvas: &'storage mut [u8],
    unit_workspace: &'storage mut [u8],
    backup: &'storage mut [u8],
    current: Option<u32>,
}

#[derive(Debug)]
enum GroupWorkspace<'a, 'storage> {
    Borrowed(&'storage mut [Option<UnitGroup<'a>>]),
    Records(&'storage mut [FrameGroupSlot]),
}

impl<'a> GroupWorkspace<'a, '_> {
    fn len(&self) -> usize {
        match self {
            Self::Borrowed(slots) => slots.len(),
            Self::Records(slots) => slots.len(),
        }
    }

    fn resolve<'g>(
        &'g mut self,
        frames: FramesView<'a>,
        frame: u32,
        budget: &mut CoverageBudget,
    ) -> Result<FrameGroups<'a, 'g>, FramesError> {
        match self {
            Self::Borrowed(slots) => frames.groups_into(frame, slots, budget),
            Self::Records(slots) => frames.groups_into_records(frame, slots, budget),
        }
    }
}

/// Preflighted storage contract for allocation-free frame playback.
///
/// Planning validates every frame representation once and retains only the
/// largest caller-buffer requirements. Binding does not read encoded DATA or
/// allocate; the returned session reuses the supplied storage for every frame.
#[derive(Clone, Copy, Debug)]
pub struct FramesPlaybackPlan<'a> {
    frames: FramesView<'a>,
    layout: PlaybackLayout,
}

#[derive(Clone, Copy, Debug)]
struct PlaybackLayout {
    sequence: FrameSequence,
    request: DecodeRequest,
    limits: PayloadLimits,
    memory: SurfaceMemoryPlan,
    group_workspace_len: usize,
    workspace: BufferRequirements,
    backup: BufferRequirements,
    input_alignment: ByteAlignment,
    input_addresses_aligned: bool,
}

/// Caller-owned storage retained by a frame playback session.
pub struct PlaybackStorage<'a, 'storage> {
    pub groups: &'storage mut [Option<UnitGroup<'a>>],
    pub canvas: &'storage mut [u8],
    pub workspace: &'storage mut [u8],
    pub backup: &'storage mut [u8],
}

/// Caller-owned storage bound to an [`OwnedFramesPlaybackPlan`].
pub struct OwnedPlaybackStorage<'storage> {
    pub groups: &'storage mut [FrameGroupSlot],
    pub canvas: &'storage mut [u8],
    pub workspace: &'storage mut [u8],
    pub backup: &'storage mut [u8],
}

/// Owned bytes and preflighted storage requirements for a FRAMES sequence.
#[derive(Debug)]
pub struct OwnedFramesPlaybackPlan<B> {
    payload: B,
    address: usize,
    len: usize,
    layout: PlaybackLayout,
}

impl<B> OwnedFramesPlaybackPlan<B> {
    /// Reports access proven by complete sequence preflight.
    pub const fn access_capabilities(&self) -> AccessCapabilities {
        AccessCapabilities::frames()
    }

    pub const fn sequence(&self) -> FrameSequence {
        self.layout.sequence
    }

    pub const fn frame_count(&self) -> u32 {
        self.layout.sequence.frame_count()
    }

    pub const fn surface(&self) -> SurfaceDescriptor {
        self.layout.memory.surface()
    }

    pub const fn memory_plan(&self) -> SurfaceMemoryPlan {
        self.layout.memory
    }

    pub const fn request(&self) -> DecodeRequest {
        self.layout.request
    }

    pub const fn input_sync(&self) -> CacheSync {
        self.layout.request.input_sync()
    }

    pub const fn output_sync(&self) -> CacheSync {
        self.layout.request.output_sync()
    }

    pub const fn group_workspace_len(&self) -> usize {
        self.layout.group_workspace_len
    }

    pub const fn canvas_requirements(&self) -> BufferRequirements {
        self.layout.memory.buffer_requirements()
    }

    pub const fn workspace_requirements(&self) -> BufferRequirements {
        self.layout.workspace
    }

    pub const fn backup_requirements(&self) -> BufferRequirements {
        self.layout.backup
    }

    pub const fn input_alignment(&self) -> ByteAlignment {
        self.layout.input_alignment
    }

    pub const fn input_addresses_are_aligned(&self) -> bool {
        self.layout.input_addresses_aligned
    }

    pub const fn payload(&self) -> &B {
        &self.payload
    }
}

impl<B: AsRef<[u8]>> OwnedFramesPlaybackPlan<B> {
    /// Re-opens the retained preflighted sequence view without copying or allocating.
    pub fn frames(&self) -> Result<FramesView<'_>, FrameDecodeError> {
        let bytes = self.payload.as_ref();
        if bytes.len() != self.len || bytes.as_ptr().addr() != self.address {
            return Err(FrameDecodeError::PayloadChanged);
        }
        FramesView::reopen_preflighted(bytes, &self.layout.limits).map_err(FrameDecodeError::Frames)
    }

    /// Borrows reusable storage for a playback operation.
    pub fn bind<'a, 'storage>(
        &'a self,
        storage: OwnedPlaybackStorage<'storage>,
        current: &FrameCursor,
    ) -> Result<FrameSession<'a, 'storage>, FrameDecodeError> {
        let OwnedPlaybackStorage {
            groups,
            canvas,
            workspace,
            backup,
        } = storage;
        FramesPlaybackPlan {
            frames: self.frames()?,
            layout: self.layout,
        }
        .bind_workspace(
            GroupWorkspace::Records(groups),
            canvas,
            workspace,
            backup,
            current.0,
        )
    }
}

/// The presentation retained in a playback canvas and its disposal backup.
#[derive(Default)]
pub struct FrameCursor(Option<u32>);

impl FrameCursor {
    pub const fn current_frame(&self) -> Option<u32> {
        self.0
    }
}

impl<'a> FramesView<'a> {
    /// Returns the largest group table needed to inspect one frame.
    pub fn group_workspace_len(self) -> usize {
        self.frame_map()
            .into_iter()
            .map(|range| usize::try_from(range.end - range.start).expect("u32 fits usize"))
            .max()
            .unwrap_or(0)
    }

    /// Preflights every frame and returns exact reusable storage requirements.
    ///
    /// `group_workspace` is temporary planning storage. Its required length is
    /// the largest number of groups referenced by one frame, not the total
    /// number of groups in the sequence.
    pub fn playback_plan(
        self,
        requirements: SurfaceRequirements,
        limits: &PayloadLimits,
        group_workspace: &mut [Option<UnitGroup<'a>>],
    ) -> Result<FramesPlaybackPlan<'a>, FrameDecodeError> {
        self.playback_plan_for_with(
            &BuiltInCodecs,
            DecodeRequest::new(requirements),
            limits,
            group_workspace,
        )
    }

    /// Preflights every frame via `codec` and returns exact reusable storage requirements.
    pub fn playback_plan_with<C: UnitCodec + ?Sized>(
        self,
        codec: &C,
        requirements: SurfaceRequirements,
        limits: &PayloadLimits,
        group_workspace: &mut [Option<UnitGroup<'a>>],
    ) -> Result<FramesPlaybackPlan<'a>, FrameDecodeError> {
        self.playback_plan_for_with(
            codec,
            DecodeRequest::new(requirements),
            limits,
            group_workspace,
        )
    }

    /// Preflights every frame for explicit execution and memory policy.
    pub fn playback_plan_for(
        self,
        request: DecodeRequest,
        limits: &PayloadLimits,
        group_workspace: &mut [Option<UnitGroup<'a>>],
    ) -> Result<FramesPlaybackPlan<'a>, FrameDecodeError> {
        self.playback_plan_for_with(&BuiltInCodecs, request, limits, group_workspace)
    }

    /// Preflights every frame for explicit execution/memory policy using `codec`.
    pub fn playback_plan_for_with<C: UnitCodec + ?Sized>(
        self,
        codec: &C,
        request: DecodeRequest,
        limits: &PayloadLimits,
        group_workspace: &mut [Option<UnitGroup<'a>>],
    ) -> Result<FramesPlaybackPlan<'a>, FrameDecodeError> {
        request
            .validate_reconstruction()
            .map_err(FrameDecodeError::Request)?;
        let memory = self
            .surface()
            .memory_plan(request.requirements())
            .map_err(FrameDecodeError::Memory)?;
        let group_workspace_len = self.group_workspace_len();
        if group_workspace.len() < group_workspace_len {
            return Err(FrameDecodeError::GroupWorkspaceTooSmall {
                needed: group_workspace_len,
                available: group_workspace.len(),
            });
        }

        let mut required = ReplayRequirements::new();
        for frame in 0..self.sequence().frame_count() {
            let mut budget = CoverageBudget::new(limits.max_raster_work());
            let groups = self
                .groups_into(frame, group_workspace, &mut budget)
                .map_err(FrameDecodeError::Frames)?;
            let plan = groups.decode_plan_for_with(
                codec,
                request,
                &limits.with_max_raster_work(budget.remaining()),
            )?;
            required.include(&plan);
        }

        Ok(FramesPlaybackPlan {
            frames: self,
            layout: PlaybackLayout {
                sequence: self.sequence(),
                request,
                limits: *limits,
                memory,
                group_workspace_len,
                workspace: required.workspace(),
                backup: required.backup(),
                input_alignment: required.input_alignment,
                input_addresses_aligned: required.input_addresses_aligned,
            },
        })
    }

    #[cfg(test)]
    pub(crate) fn test_session<'storage>(
        self,
        requirements: SurfaceRequirements,
        limits: &PayloadLimits,
        group_workspace: &'storage mut [Option<UnitGroup<'a>>],
        canvas: &'storage mut [u8],
        unit_workspace: &'storage mut [u8],
        backup: &'storage mut [u8],
    ) -> Result<FrameSession<'a, 'storage>, FrameDecodeError> {
        let plan = self.playback_plan(requirements, limits, group_workspace)?;
        plan.bind(PlaybackStorage {
            groups: group_workspace,
            canvas,
            workspace: unit_workspace,
            backup,
        })
    }
}

impl<'a> FramesPlaybackPlan<'a> {
    /// Reports access proven by complete sequence preflight.
    pub const fn access_capabilities(self) -> AccessCapabilities {
        AccessCapabilities::frames()
    }

    pub const fn frames(self) -> FramesView<'a> {
        self.frames
    }

    pub const fn memory_plan(self) -> SurfaceMemoryPlan {
        self.layout.memory
    }

    pub const fn request(self) -> DecodeRequest {
        self.layout.request
    }

    pub const fn input_sync(self) -> CacheSync {
        self.layout.request.input_sync()
    }

    pub const fn output_sync(self) -> CacheSync {
        self.layout.request.output_sync()
    }

    pub const fn group_workspace_len(self) -> usize {
        self.layout.group_workspace_len
    }

    pub const fn canvas_requirements(self) -> BufferRequirements {
        self.layout.memory.buffer_requirements()
    }

    pub const fn workspace_requirements(self) -> BufferRequirements {
        self.layout.workspace
    }

    pub const fn backup_requirements(self) -> BufferRequirements {
        self.layout.backup
    }

    pub const fn input_alignment(self) -> ByteAlignment {
        self.layout.input_alignment
    }

    pub const fn input_addresses_are_aligned(self) -> bool {
        self.layout.input_addresses_aligned
    }

    /// Binds the preflighted contract to storage retained for the session.
    pub fn bind<'storage>(
        self,
        storage: PlaybackStorage<'a, 'storage>,
    ) -> Result<FrameSession<'a, 'storage>, FrameDecodeError> {
        let PlaybackStorage {
            groups: group_workspace,
            canvas,
            workspace: unit_workspace,
            backup,
        } = storage;
        self.bind_workspace(
            GroupWorkspace::Borrowed(group_workspace),
            canvas,
            unit_workspace,
            backup,
            None,
        )
    }

    /// Transfer the exact immutable payload used to build this plan.
    /// The owner must keep those bytes stable at the same address for its
    /// lifetime. No allocation or second copy of the sequence is required.
    pub fn retain<B: AsRef<[u8]>>(
        self,
        payload: B,
    ) -> Result<OwnedFramesPlaybackPlan<B>, FrameDecodeError> {
        let bytes = self.frames.payload_bytes();
        if !core::ptr::eq(bytes, payload.as_ref()) {
            return Err(FrameDecodeError::PayloadChanged);
        }
        Ok(OwnedFramesPlaybackPlan {
            payload,
            address: bytes.as_ptr().addr(),
            len: bytes.len(),
            layout: self.layout,
        })
    }

    fn bind_workspace<'storage>(
        self,
        group_workspace: GroupWorkspace<'a, 'storage>,
        canvas: &'storage mut [u8],
        unit_workspace: &'storage mut [u8],
        backup: &'storage mut [u8],
        current: Option<u32>,
    ) -> Result<FrameSession<'a, 'storage>, FrameDecodeError> {
        if group_workspace.len() < self.layout.group_workspace_len {
            return Err(FrameDecodeError::GroupWorkspaceTooSmall {
                needed: self.layout.group_workspace_len,
                available: group_workspace.len(),
            });
        }
        self.canvas_requirements()
            .validate(canvas)
            .map_err(FrameDecodeError::Canvas)?;
        self.layout
            .workspace
            .validate(unit_workspace)
            .map_err(FrameDecodeError::Workspace)?;
        self.layout
            .backup
            .validate(backup)
            .map_err(FrameDecodeError::Backup)?;
        Ok(FrameSession {
            frames: self.frames,
            request: self.layout.request,
            limits: self.layout.limits,
            memory: self.layout.memory,
            group_workspace_len: self.layout.group_workspace_len,
            backup_requirements: self.layout.backup,
            group_workspace,
            canvas,
            unit_workspace,
            backup,
            current,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ReplayRequirements {
    workspace_bytes: usize,
    workspace_alignment: ByteAlignment,
    backup_bytes: usize,
    backup_alignment: ByteAlignment,
    input_alignment: ByteAlignment,
    input_addresses_aligned: bool,
}

impl ReplayRequirements {
    const fn new() -> Self {
        Self {
            workspace_bytes: 0,
            workspace_alignment: ByteAlignment::ONE,
            backup_bytes: 0,
            backup_alignment: ByteAlignment::ONE,
            input_alignment: ByteAlignment::ONE,
            input_addresses_aligned: true,
        }
    }

    fn include(&mut self, plan: &FrameDecodePlan<'_, '_>) {
        let workspace = plan.workspace_requirements();
        self.workspace_bytes = self.workspace_bytes.max(workspace.byte_len());
        self.workspace_alignment = self.workspace_alignment.max(workspace.base_alignment());
        let backup = plan.backup_requirements();
        self.backup_bytes = self.backup_bytes.max(backup.byte_len());
        self.backup_alignment = self.backup_alignment.max(backup.base_alignment());
        self.input_alignment = self.input_alignment.max(plan.input_alignment());
        self.input_addresses_aligned &= plan.input_addresses_are_aligned();
    }

    fn include_disposal(&mut self, plan: &FrameDisposalPlan<'_, '_>) {
        let backup = plan.backup_requirements();
        self.backup_bytes = self.backup_bytes.max(backup.byte_len());
        self.backup_alignment = self.backup_alignment.max(backup.base_alignment());
    }

    fn workspace(self) -> BufferRequirements {
        Self::buffer(self.workspace_bytes, self.workspace_alignment)
    }

    fn backup(self) -> BufferRequirements {
        Self::buffer(self.backup_bytes, self.backup_alignment)
    }

    fn buffer(byte_len: usize, alignment: ByteAlignment) -> BufferRequirements {
        BufferRequirements::new(
            u32::try_from(byte_len).expect("planned buffer length originates as u32"),
            alignment,
        )
        .expect("merged buffer requirements remain valid")
    }
}

impl<'a> FrameSession<'a, '_> {
    pub const fn frames(&self) -> FramesView<'a> {
        self.frames
    }

    /// The frame currently presented on the retained canvas.
    pub const fn current_frame(&self) -> Option<u32> {
        self.current
    }

    pub const fn request(&self) -> DecodeRequest {
        self.request
    }

    pub const fn input_sync(&self) -> CacheSync {
        self.request.input_sync()
    }

    pub const fn output_sync(&self) -> CacheSync {
        self.request.output_sync()
    }

    pub const fn canvas_requirements(&self) -> BufferRequirements {
        self.memory.buffer_requirements()
    }

    pub const fn group_workspace_len(&self) -> usize {
        self.group_workspace_len
    }

    pub const fn backup_requirements(&self) -> BufferRequirements {
        self.backup_requirements
    }

    /// Saves the presentation position for rebinding the same playback buffers.
    pub const fn cursor(&self) -> FrameCursor {
        FrameCursor(self.current)
    }

    /// Forgets playback position without modifying caller storage.
    pub fn reset(&mut self) {
        self.current = None;
    }

    /// Presents `frame`, replaying only the bounded dependency path required.
    ///
    /// The complete path and all buffers are checked before the first canvas
    /// write. A short forward move reuses the retained canvas; other seeks
    /// restart from the closest independent recovery frame.
    pub fn present(&mut self, frame: u32) -> Result<SurfaceView<'_>, FrameDecodeError> {
        self.present_with(frame, &mut BuiltInCodecs)
    }

    /// Presents `frame` using `codec` (falling back to built-in scalar decoders
    /// whenever `codec.plan_unit` returns `None`).
    pub fn present_with<C: UnitCodec + ?Sized>(
        &mut self,
        frame: u32,
        codec: &mut C,
    ) -> Result<SurfaceView<'_>, FrameDecodeError> {
        if frame >= self.frames.sequence().frame_count() {
            return Err(FrameDecodeError::FrameOutOfBounds(frame));
        }
        if self.current == Some(frame) {
            return Ok(SurfaceView::from_plan(
                self.memory,
                &self.canvas[..self.memory.byte_len() as usize],
                self.frames.color_table(),
            ));
        }
        let (dispose_current, start) = self.replay_start(frame)?;
        let required = self.preflight_run_with(dispose_current, start, frame, codec)?;
        required
            .workspace()
            .validate(self.unit_workspace)
            .map_err(FrameDecodeError::Workspace)?;
        required
            .backup()
            .validate(self.backup)
            .map_err(FrameDecodeError::Backup)?;

        if dispose_current {
            self.dispose_current();
        }
        for replayed in start..frame {
            self.decode_frame_with(replayed, true, codec)?;
        }
        self.decode_frame_with(frame, false, codec)?;
        self.current = Some(frame);
        Ok(SurfaceView::from_plan(
            self.memory,
            &self.canvas[..self.memory.byte_len() as usize],
            self.frames.color_table(),
        ))
    }

    fn replay_start(&self, target: u32) -> Result<(bool, u32), FrameDecodeError> {
        if let Some(current) = self.current {
            let forward = target.checked_sub(current);
            if forward.is_some_and(|distance| {
                distance <= u32::from(self.frames.sequence().max_delta_frames()) + 1
            }) {
                return Ok((true, current + 1));
            }
        }
        self.frames
            .recovery_frame(target)
            .map(|frame| (false, frame))
            .ok_or(FrameDecodeError::FrameOutOfBounds(target))
    }

    fn preflight_run_with<C: UnitCodec + ?Sized>(
        &mut self,
        dispose_current: bool,
        start: u32,
        target: u32,
        codec: &C,
    ) -> Result<ReplayRequirements, FrameDecodeError> {
        // Playback performs the same immutable validation again while applying
        // frames. Reserving half the work bound accounts for both passes.
        let mut budget = CoverageBudget::new(self.limits.max_raster_work() / 2);
        let mut required = ReplayRequirements::new();
        if dispose_current {
            self.preflight_disposal(
                self.current.expect("continuation has current frame"),
                &mut budget,
                &mut required,
            )?;
        }
        for frame in start..=target {
            self.preflight_frame_with(frame, &mut budget, &mut required, codec)?;
        }
        Ok(required)
    }

    fn preflight_disposal(
        &mut self,
        frame: u32,
        budget: &mut CoverageBudget,
        required: &mut ReplayRequirements,
    ) -> Result<(), FrameDecodeError> {
        let groups = self
            .group_workspace
            .resolve(self.frames, frame, budget)
            .map_err(FrameDecodeError::Frames)?;
        let plan = groups.disposal_plan_with(
            self.request.requirements(),
            self.request.workspace_alignment(),
        )?;
        budget
            .spend_many(plan.work())
            .map_err(EncodedImageError::Coverage)
            .map_err(FrameDecodeError::Image)?;
        required.include_disposal(&plan);
        Ok(())
    }

    fn preflight_frame_with<C: UnitCodec + ?Sized>(
        &mut self,
        frame: u32,
        budget: &mut CoverageBudget,
        required: &mut ReplayRequirements,
        codec: &C,
    ) -> Result<(), FrameDecodeError> {
        let groups = self
            .group_workspace
            .resolve(self.frames, frame, budget)
            .map_err(FrameDecodeError::Frames)?;
        let limits = self.limits.with_max_raster_work(budget.remaining());
        let plan = groups.decode_plan_for_with(codec, self.request, &limits)?;
        budget
            .spend_many(plan.work())
            .map_err(EncodedImageError::Coverage)
            .map_err(FrameDecodeError::Image)?;
        required.include(&plan);
        Ok(())
    }

    fn execution_plan_with<'groups, C: UnitCodec + ?Sized>(
        frames: FramesView<'a>,
        request: DecodeRequest,
        limits: PayloadLimits,
        group_workspace: &'groups mut GroupWorkspace<'a, '_>,
        frame: u32,
        codec: &C,
    ) -> FrameDecodePlan<'a, 'groups> {
        let groups = group_workspace
            .resolve(frames, frame, &mut CoverageBudget::new(u64::MAX))
            .expect("preflighted immutable frame groups");
        groups
            .decode_plan_for_with(codec, request, &limits.with_max_raster_work(u64::MAX))
            .expect("preflighted immutable frame decode")
    }

    fn decode_frame_with<C: UnitCodec + ?Sized>(
        &mut self,
        frame: u32,
        dispose: bool,
        codec: &mut C,
    ) -> Result<(), FrameDecodeError> {
        let plan = Self::execution_plan_with(
            self.frames,
            self.request,
            self.limits,
            &mut self.group_workspace,
            frame,
            codec,
        );
        plan.decode_into_with(codec, self.canvas, self.unit_workspace, self.backup)?;
        if dispose {
            plan.dispose_into(self.canvas, self.backup)
                .expect("preflighted playback disposal");
        }
        Ok(())
    }

    fn dispose_current(&mut self) {
        self.dispose_frame(self.current.expect("continuation has current frame"));
    }

    fn dispose_frame(&mut self, frame: u32) {
        let groups = self
            .group_workspace
            .resolve(self.frames, frame, &mut CoverageBudget::new(u64::MAX))
            .expect("preflighted immutable frame groups");
        let plan = groups
            .disposal_plan_with(
                self.request.requirements(),
                self.request.workspace_alignment(),
            )
            .expect("preflighted immutable frame disposal");
        plan.dispose_into(self.canvas, self.backup)
            .expect("preflighted playback buffers");
    }
}

/// Unsupported frame composition, exhausted limits, or invalid caller storage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum FrameDecodeError {
    /// The supplied owner no longer identifies the preflighted sequence.
    PayloadChanged,
    Request(DecodeRequestError),
    FrameOutOfBounds(u32),
    GroupWorkspaceTooSmall {
        needed: usize,
        available: usize,
    },
    Frames(FramesError),
    Image(EncodedImageError),
    UnsupportedSourceOver(crate::image::SampleLayout),
    Memory(SurfacePlanError),
    Canvas(BufferRequirementError),
    Codec(UnitCodecError),
    Workspace(BufferRequirementError),
    Backup(BufferRequirementError),
    SizeOverflow,
}

impl core::fmt::Display for FrameDecodeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::PayloadChanged => {
                f.write_str("retained FRAMES payload changed address or length")
            }
            Self::Request(err) => write!(f, "invalid frame decode request: {err}"),
            Self::FrameOutOfBounds(frame) => write!(f, "frame index {frame} is out of bounds"),
            Self::GroupWorkspaceTooSmall { needed, available } => write!(
                f,
                "frame group workspace too small: need {needed} slots, got {available}"
            ),
            Self::Frames(err) => write!(f, "invalid FRAMES payload: {err}"),
            Self::Image(err) => write!(f, "frame image decode error: {err}"),
            Self::UnsupportedSourceOver(layout) => {
                write!(
                    f,
                    "source-over blending unsupported for sample layout {layout:?}"
                )
            }
            Self::Memory(err) => write!(f, "frame surface memory error: {err}"),
            Self::Canvas(err) => write!(f, "frame canvas buffer error: {err}"),
            Self::Codec(err) => write!(f, "frame unit codec error: {err}"),
            Self::Workspace(err) => write!(f, "frame workspace buffer error: {err}"),
            Self::Backup(err) => write!(f, "frame backup buffer error: {err}"),
            Self::SizeOverflow => f.write_str("frame decode size overflow"),
        }
    }
}

impl core::error::Error for FrameDecodeError {}

#[cfg(test)]
#[path = "../../../tests/unit/payload/frames/playback.rs"]
mod tests;
