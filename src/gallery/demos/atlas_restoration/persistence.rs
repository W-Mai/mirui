use crate::core::persistence::{EncodeOutcome, ModelCodec, PersistenceError, PersistencePlugin};
use crate::gallery::play::picture::{PictureModel, SAVE_LEN};
use crate::prelude::{App, RendererFactory, Surface};

struct PictureArchive;

impl ModelCodec for PictureArchive {
    type Model = PictureModel;
    type Prepared = PictureModel;

    fn encode(
        &self,
        model: &PictureModel,
        output: &mut alloc::vec::Vec<u8>,
    ) -> Result<EncodeOutcome, PersistenceError> {
        if model.stroke_active() {
            return Ok(EncodeOutcome::Deferred);
        }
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

    fn prepare(&self, _: &PictureModel, bytes: &[u8]) -> Result<PictureModel, PersistenceError> {
        PictureModel::decode(bytes).map_err(|_| PersistenceError::InvalidArchive)
    }

    fn apply(&self, model: &mut PictureModel, prepared: PictureModel) {
        *model = prepared;
    }
}

pub(super) fn install_persistence<B, F>(app: &mut App<B, F>)
where
    B: Surface,
    F: RendererFactory<B>,
{
    use crate::gallery::play::storage::gallery_storage;

    let storage = match gallery_storage("mirui_atlas_restoration.bin") {
        Ok(storage) => storage,
        Err(error) => {
            crate::warn!("atlas_restoration persistence unavailable: {error}");
            return;
        }
    };

    let plugin = PersistencePlugin::new(storage)
        .codec(PictureArchive)
        .autosave(1000);
    app.add_plugin(plugin);
}

#[cfg(test)]
#[path = "../../../../tests/unit/gallery/demos/atlas_restoration/persistence.rs"]
mod tests;
