use crate::core::persistence::{EncodeOutcome, ModelCodec, PersistenceError, PersistencePlugin};
use crate::gallery::play::pixel::{PixelModel, PixelSave, SAVE_LEN};
use crate::prelude::{App, RendererFactory, Surface};

/// The four frames and the editor settings, under `pixel_loom/frames`.
pub(super) struct PixelArchive;

impl ModelCodec for PixelArchive {
    type Model = PixelModel;
    type Prepared = PixelSave;

    fn encode(
        &self,
        model: &PixelModel,
        output: &mut alloc::vec::Vec<u8>,
    ) -> Result<EncodeOutcome, PersistenceError> {
        output.clear();
        output
            .try_reserve_exact(SAVE_LEN)
            .map_err(|_| PersistenceError::Capacity)?;
        output.resize(SAVE_LEN, 0);
        model
            .encode_into(output)
            .map_err(|_| PersistenceError::Encoding)?;
        Ok(EncodeOutcome::Encoded)
    }

    fn prepare(&self, _: &PixelModel, bytes: &[u8]) -> Result<PixelSave, PersistenceError> {
        PixelSave::decode(bytes).map_err(|_| PersistenceError::InvalidArchive)
    }

    fn apply(&self, model: &mut PixelModel, prepared: PixelSave) {
        model.restore(prepared);
    }
}

pub(super) fn install_persistence<B, F>(app: &mut App<B, F>)
where
    B: Surface,
    F: RendererFactory<B>,
{
    use crate::gallery::play::storage::gallery_storage;

    let storage = match gallery_storage("mirui_pixel_loom.bin") {
        Ok(storage) => storage,
        Err(error) => {
            crate::warn!("pixel_loom persistence unavailable: {error}");
            return;
        }
    };
    app.add_plugin(
        PersistencePlugin::new(storage)
            .codec(PixelArchive)
            .autosave(1000),
    );
}

#[cfg(test)]
#[path = "../../../../tests/unit/gallery/demos/pixel_loom/persistence.rs"]
mod tests;
