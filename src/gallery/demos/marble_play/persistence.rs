use crate::core::persistence::{EncodeOutcome, ModelCodec, PersistenceError, PersistencePlugin};
use crate::gallery::play::marble::{MarbleLayout, MarbleModel, SAVE_LEN};
use crate::prelude::{App, RendererFactory, Surface};

/// The scene, its settings and the pads, under `marble_play/layout`.
pub(super) struct MarbleArchive;

impl ModelCodec for MarbleArchive {
    type Model = MarbleModel;
    type Prepared = MarbleLayout;

    fn encode(
        &self,
        model: &MarbleModel,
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

    fn prepare(&self, _: &MarbleModel, bytes: &[u8]) -> Result<MarbleLayout, PersistenceError> {
        MarbleLayout::decode(bytes).map_err(|_| PersistenceError::InvalidArchive)
    }

    fn apply(&self, model: &mut MarbleModel, prepared: MarbleLayout) {
        model.restore(prepared);
    }
}

pub(super) fn install_persistence<B, F>(app: &mut App<B, F>)
where
    B: Surface,
    F: RendererFactory<B>,
{
    use crate::gallery::play::storage::gallery_storage;

    let storage = match gallery_storage("mirui_marble_play.bin") {
        Ok(storage) => storage,
        Err(error) => {
            crate::warn!("marble_play persistence unavailable: {error}");
            return;
        }
    };
    app.add_plugin(
        PersistencePlugin::new(storage)
            .codec(MarbleArchive)
            .autosave(1000),
    );
}

#[cfg(test)]
#[path = "../../../../tests/unit/gallery/demos/marble_play/persistence.rs"]
mod tests;
