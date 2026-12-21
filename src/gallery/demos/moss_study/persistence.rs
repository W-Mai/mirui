use crate::core::persistence::EncodeOutcome;
use crate::core::persistence::{ModelCodec, PersistenceError, PersistencePlugin};
use crate::gallery::play::moss::{MossGarden, MossModel, SAVE_LEN};
use crate::prelude::{App, RendererFactory, Surface};

/// Keeps the garden as it stands, its generation, seed and pace.
pub(super) struct MossArchive;

impl ModelCodec for MossArchive {
    type Model = MossModel;
    type Prepared = MossGarden;

    fn encode(
        &self,
        model: &MossModel,
        output: &mut alloc::vec::Vec<u8>,
    ) -> Result<EncodeOutcome, PersistenceError> {
        // A drag in progress is saved once it is committed or cancelled.
        if model.stroking() {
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

    fn prepare(&self, _: &MossModel, bytes: &[u8]) -> Result<MossGarden, PersistenceError> {
        MossModel::decode_garden(bytes).map_err(|_| PersistenceError::InvalidArchive)
    }

    fn apply(&self, model: &mut MossModel, garden: MossGarden) {
        model.restore_garden(garden);
    }
}

pub(super) fn install_persistence<B, F>(app: &mut App<B, F>)
where
    B: Surface,
    F: RendererFactory<B>,
{
    use crate::gallery::play::storage::gallery_storage;

    let storage = match gallery_storage("mirui_moss_study.bin") {
        Ok(storage) => storage,
        Err(error) => {
            crate::warn!("moss_study garden is not saved: {error}");
            return;
        }
    };
    app.add_plugin(
        PersistencePlugin::new(storage)
            .codec(MossArchive)
            .autosave(1000),
    );
}

#[cfg(test)]
#[path = "../../../../tests/unit/gallery/demos/moss_study/persistence.rs"]
mod tests;
