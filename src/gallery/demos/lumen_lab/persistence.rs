use crate::core::persistence::EncodeOutcome;
use crate::core::persistence::{ModelCodec, PersistenceError, PersistencePlugin};
use crate::gallery::play::lumen::{LumenModel, LumenProgress, SAVE_LEN};
use crate::prelude::{App, RendererFactory, Surface};

/// Keeps the best stars of every puzzle and the one in play.
pub(super) struct LumenArchive;

impl ModelCodec for LumenArchive {
    type Model = LumenModel;
    type Prepared = LumenProgress;

    fn encode(
        &self,
        model: &LumenModel,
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

    fn prepare(&self, _: &LumenModel, bytes: &[u8]) -> Result<LumenProgress, PersistenceError> {
        LumenModel::decode_progress(bytes).map_err(|_| PersistenceError::InvalidArchive)
    }

    fn apply(&self, model: &mut LumenModel, progress: LumenProgress) {
        model.restore(progress);
    }
}

pub(super) fn install_persistence<B, F>(app: &mut App<B, F>)
where
    B: Surface,
    F: RendererFactory<B>,
{
    use crate::gallery::play::storage::gallery_storage;

    let storage = match gallery_storage("mirui_lumen_lab.bin") {
        Ok(storage) => storage,
        Err(error) => {
            crate::warn!("lumen_lab progress is not saved: {error}");
            return;
        }
    };
    app.add_plugin(
        PersistencePlugin::new(storage)
            .codec(LumenArchive)
            .autosave(1000),
    );
}

#[cfg(test)]
#[path = "../../../../tests/unit/gallery/demos/lumen_lab/persistence.rs"]
mod tests;
