//! Playback storage for a bundled FRAMES texture.

use mirui::api::AssetBudget;
use mirui::core::resource::{ResourceManager, SharedBytes};
use mirui::render::frames::{Frames, FramesError, LiveFrames};
use mirui::render::mirx::MirxDecodeOptions;
use mirui::render::texture::Texture;
use mirx::frames::FramesView;

use crate::error::VmError;
use crate::runtime::charge_asset;

pub(crate) struct BundledPlayback {
    live: LiveFrames,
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
        let options = MirxDecodeOptions::new().with_memory_limit(budget.remaining());
        let player = Frames::from_payload_with(payload, options).map_err(|err| match err {
            FramesError::MemoryLimit => VmError::ResourceLimitExceeded,
            _ => VmError::AssetLoadFailed,
        })?;
        let (live, texture) = player.into_live().map_err(|_| VmError::AssetLoadFailed)?;
        charge_asset::<u8>(budget, live.memory_bytes())?;
        Ok((Self { live }, texture))
    }

    pub(crate) fn is_registered(
        &self,
        images: &ResourceManager<Texture<'static>>,
        token: &str,
    ) -> bool {
        images
            .resident(token)
            .is_some_and(|texture| self.live.matches_texture(&texture))
    }

    pub(crate) fn advance(
        &mut self,
        images: &ResourceManager<Texture<'static>>,
        token: &str,
        dt_ns: u64,
    ) -> bool {
        if self.live.is_finished() || !self.is_registered(images, token) {
            return false;
        }
        self.live.advance_ns(dt_ns).unwrap_or(false)
    }
}
