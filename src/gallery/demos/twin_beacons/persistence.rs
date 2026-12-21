use crate::core::persistence::EncodeOutcome;
use crate::core::persistence::{ModelCodec, PersistenceError, PersistencePlugin};
use crate::gallery::play::twin::{SAVE_LEN, TwinModel};
use crate::prelude::{App, RendererFactory, Surface};

pub(super) struct TwinArchive;

impl ModelCodec for TwinArchive {
    type Model = TwinModel;
    type Prepared = TwinModel;

    fn encode(
        &self,
        model: &TwinModel,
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

    fn prepare(&self, _: &TwinModel, bytes: &[u8]) -> Result<TwinModel, PersistenceError> {
        TwinModel::decode(bytes).map_err(|_| PersistenceError::InvalidArchive)
    }

    fn apply(&self, model: &mut TwinModel, prepared: TwinModel) {
        *model = prepared;
    }
}

pub(super) fn install_persistence<B, F>(app: &mut App<B, F>)
where
    B: Surface,
    F: RendererFactory<B>,
{
    use crate::gallery::play::storage::gallery_storage;

    let storage = match gallery_storage("mirui_twin_beacons.bin") {
        Ok(storage) => storage,
        Err(error) => {
            crate::warn!("twin_beacons persistence unavailable: {error}");
            return;
        }
    };

    let plugin = PersistencePlugin::new(storage)
        .codec(TwinArchive)
        .autosave(1000);
    app.add_plugin(plugin);
}

#[cfg(test)]
#[path = "../../../../tests/unit/gallery/demos/twin_beacons/persistence.rs"]
mod tests;
