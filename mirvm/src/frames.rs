//! Playback storage for a bundled FRAMES texture.

use alloc::vec::Vec;

use mirui::core::resource::{ResourceManager, SharedBytes};
use mirui::render::mirx_frames::MirxFramesPlan;
use mirui::render::texture::{AlignedBytes, MirxTextureOptions, SharedTexturePixels, Texture};
use mirx::frames::{
    FrameCursor, FrameGroupSlot, FramesView, OwnedFramesPlaybackPlan, OwnedPlaybackStorage,
};
use mirx::image::BufferRequirements;

use crate::error::VmError;
use crate::runtime::charge_asset;
use mirui::api::AssetBudget;

const NANOS_PER_SECOND: u128 = 1_000_000_000;

pub(crate) struct BundledPlayback {
    plan: OwnedFramesPlaybackPlan<SharedBytes>,
    groups: Vec<FrameGroupSlot>,
    canvas: SharedTexturePixels,
    workspace: AlignedBytes,
    backup: AlignedBytes,
    cursor: FrameCursor,
    timescale_hz: u32,
    cycle_ticks: u64,
    total_ticks: Option<u128>,
    elapsed_scaled: u128,
    next_change_tick: u128,
    finished: bool,
}

pub(crate) fn validate_layout(frames: FramesView<'_>) -> Result<(), VmError> {
    if frames
        .surface()
        .sample_layout()
        .color_format()
        .is_some_and(|format| format.indexed_bit_depth().is_some())
    {
        return Err(VmError::AssetLoadFailed);
    }
    Ok(())
}

impl BundledPlayback {
    pub(crate) fn load(
        frames: FramesView<'_>,
        payload: SharedBytes,
        budget: &mut AssetBudget,
    ) -> Result<(Self, Texture<'static>), VmError> {
        validate_layout(frames)?;
        charge_asset::<Self>(budget, 1)?;
        let count = frames.group_workspace_len();
        let planning = count
            .checked_mul(size_of::<Option<mirx::image::UnitGroup<'_>>>())
            .ok_or(VmError::ResourceLimitExceeded)?;
        if planning > budget.remaining() {
            return Err(VmError::ResourceLimitExceeded);
        }
        let mut groups = slots(count)?;
        let plan = MirxFramesPlan::from_frames_view(frames, MirxTextureOptions::new(), &mut groups)
            .map_err(|_| VmError::AssetLoadFailed)?;
        let meta = plan.meta();
        let timeline = plan.timeline();
        for requirements in [
            plan.canvas_requirements(),
            plan.workspace_requirements(),
            plan.backup_requirements(),
        ] {
            charge_asset::<u8>(budget, requirements.byte_len())?;
            charge_asset::<u8>(budget, requirements.base_alignment().get() as usize - 1)?;
        }
        // Reusable playback records replace the planning slots after frame zero.
        if planning > budget.remaining() {
            return Err(VmError::ResourceLimitExceeded);
        }
        charge_asset::<FrameGroupSlot>(budget, plan.group_workspace_len())?;
        let mut canvas = allocate(plan.canvas_requirements())?;
        let mut workspace = allocate(plan.workspace_requirements())?;
        let mut backup = allocate(plan.backup_requirements())?;
        let mut session = plan
            .bind(mirui::render::mirx_frames::MirxFramesStorage {
                groups: &mut groups,
                canvas: canvas.as_mut_slice(),
                workspace: workspace.as_mut_slice(),
                backup: backup.as_mut_slice(),
            })
            .map_err(|_| VmError::AssetLoadFailed)?;
        session.present(0).map_err(|_| VmError::AssetLoadFailed)?;
        let cursor = session.cursor();
        drop(groups);
        let canvas = SharedTexturePixels::new(canvas);
        let texture =
            Texture::from_shared_pixels(canvas.clone(), meta.width, meta.height, meta.format)
                .map_err(|_| VmError::AssetLoadFailed)?;
        let playback = Self {
            plan: plan.retain(payload).map_err(|_| VmError::AssetLoadFailed)?,
            groups: slots(plan.group_workspace_len())?,
            canvas,
            workspace,
            backup,
            cursor,
            timescale_hz: timeline.timescale_hz(),
            cycle_ticks: timeline.cycle_duration_ticks(),
            total_ticks: timeline.total_duration_ticks(),
            elapsed_scaled: 0,
            next_change_tick: u128::from(
                timeline.duration_ticks(0).ok_or(VmError::AssetLoadFailed)?,
            ),
            finished: timeline.frame_count() <= 1,
        };
        Ok((playback, texture))
    }

    pub(crate) fn is_registered(
        &self,
        images: &ResourceManager<Texture<'static>>,
        token: &str,
    ) -> bool {
        images
            .resident(token)
            .is_some_and(|texture| texture.uses_shared_pixels(&self.canvas))
    }

    pub(crate) fn advance(
        &mut self,
        images: &ResourceManager<Texture<'static>>,
        token: &str,
        dt_ns: u64,
    ) -> bool {
        if self.finished {
            return false;
        }
        self.elapsed_scaled = self
            .elapsed_scaled
            .saturating_add(u128::from(dt_ns) * u128::from(self.timescale_hz));
        let elapsed = self.elapsed_scaled / NANOS_PER_SECOND;
        if elapsed < self.next_change_tick || !self.is_registered(images, token) {
            return false;
        }
        self.present_at(elapsed).unwrap_or(false)
    }

    fn present_at(&mut self, elapsed: u128) -> Option<bool> {
        self.canvas
            .clone()
            .update(|canvas| self.present_into(elapsed, canvas))?
    }

    fn present_into(&mut self, elapsed: u128, canvas: &mut [u8]) -> Option<bool> {
        let mut session = self
            .plan
            .bind(
                OwnedPlaybackStorage {
                    groups: &mut self.groups,
                    canvas,
                    workspace: self.workspace.as_mut_slice(),
                    backup: self.backup.as_mut_slice(),
                },
                &self.cursor,
            )
            .ok()?;
        let timeline = session.frames().timeline();
        let finished = self.total_ticks.is_some_and(|total| elapsed >= total);
        let (target, boundary) = if finished {
            (timeline.frame_count() - 1, elapsed)
        } else {
            let within_cycle = (elapsed % u128::from(self.cycle_ticks)) as u64;
            let position = timeline.locate(within_cycle)?;
            let remaining = timeline.duration_ticks(position.frame())? - position.elapsed_ticks();
            (position.frame(), elapsed + u128::from(remaining))
        };
        let changed = self.cursor.current_frame() != Some(target);
        if changed {
            session.present(target).ok()?;
            self.cursor = session.cursor();
        }
        self.finished = finished;
        self.next_change_tick = boundary;
        Some(changed)
    }
}

fn allocate(requirements: BufferRequirements) -> Result<AlignedBytes, VmError> {
    AlignedBytes::zeroed(
        requirements.byte_len(),
        requirements.base_alignment().get() as usize,
    )
    .ok_or(VmError::AssetLoadFailed)
}

fn slots<T: Default>(count: usize) -> Result<Vec<T>, VmError> {
    let mut slots = Vec::new();
    slots
        .try_reserve_exact(count)
        .map_err(|_| VmError::ResourceLimitExceeded)?;
    slots.resize_with(count, T::default);
    Ok(slots)
}
