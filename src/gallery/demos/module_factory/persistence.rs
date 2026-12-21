use crate::core::persistence::EncodeOutcome;
use crate::core::persistence::{ModelCodec, PersistenceError, PersistencePlugin};
use crate::gallery::play::factory::{FactoryModel, FactoryProgress, SAVE_LEN};
use crate::prelude::{App, RendererFactory, Surface};

/// Keeps the stars of every order and the open order.
pub(super) struct FactoryArchive;

impl ModelCodec for FactoryArchive {
    type Model = FactoryModel;
    type Prepared = FactoryProgress;

    fn encode(
        &self,
        model: &FactoryModel,
        output: &mut alloc::vec::Vec<u8>,
    ) -> Result<EncodeOutcome, PersistenceError> {
        output.clear();
        output
            .try_reserve_exact(SAVE_LEN)
            .map_err(|_| PersistenceError::Capacity)?;
        output.resize(SAVE_LEN, 0);
        model
            .encode_progress(output)
            .map_err(|_| PersistenceError::Encoding)?;
        Ok(EncodeOutcome::Encoded)
    }

    fn prepare(&self, _: &FactoryModel, bytes: &[u8]) -> Result<FactoryProgress, PersistenceError> {
        FactoryModel::decode_progress(bytes).map_err(|_| PersistenceError::InvalidArchive)
    }

    fn apply(&self, model: &mut FactoryModel, prepared: FactoryProgress) {
        model.apply_progress(prepared);
    }
}

pub(super) fn install_persistence<B, F>(app: &mut App<B, F>)
where
    B: Surface,
    F: RendererFactory<B>,
{
    use crate::gallery::play::storage::gallery_storage;

    let storage = match gallery_storage("mirui_module_factory.bin") {
        Ok(storage) => storage,
        Err(error) => {
            crate::warn!("module_factory persistence unavailable: {error}");
            return;
        }
    };

    let plugin = PersistencePlugin::new(storage)
        .codec(FactoryArchive)
        .autosave(1000);
    app.add_plugin(plugin);
}

#[cfg(test)]
#[path = "../../../../tests/unit/gallery/demos/module_factory/persistence.rs"]
mod tests;
