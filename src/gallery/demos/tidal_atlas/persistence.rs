use crate::core::persistence::EncodeOutcome;
use crate::core::persistence::{ModelCodec, PersistenceError, PersistencePlugin};
use crate::gallery::play::storage::{ReplayKind, TidalReplayLog, replay_tide};
use crate::gallery::play::tidal::TideModel;
use crate::prelude::{App, RendererFactory, Surface};

pub(super) struct TideArchive;

impl ModelCodec for TideArchive {
    type Model = TideModel;
    type Prepared = TideModel;
    fn encode(
        &self,
        model: &TideModel,
        output: &mut alloc::vec::Vec<u8>,
    ) -> Result<EncodeOutcome, PersistenceError> {
        model.encode_replay(output).map(|()| EncodeOutcome::Encoded)
    }
    fn prepare(&self, _: &TideModel, bytes: &[u8]) -> Result<TideModel, PersistenceError> {
        let log = TidalReplayLog::decode(bytes, ReplayKind::Tidal)
            .map_err(|_| PersistenceError::InvalidArchive)?;
        let mut model = replay_tide(&log).map_err(|_| PersistenceError::InvalidArchive)?;
        // The game reopens still: the last drop and harvest have played.
        model.rest();
        Ok(model)
    }
    fn apply(&self, model: &mut TideModel, prepared: TideModel) {
        *model = prepared;
    }
}

pub(super) fn install_persistence<B, F>(app: &mut App<B, F>)
where
    B: Surface,
    F: RendererFactory<B>,
{
    use crate::gallery::play::storage::gallery_storage;

    let storage = match gallery_storage("mirui_tidal_atlas.bin") {
        Ok(storage) => storage,
        Err(error) => {
            crate::warn!("tidal_atlas persistence unavailable: {error}");
            return;
        }
    };

    let plugin = PersistencePlugin::new(storage)
        .codec(TideArchive)
        .autosave(1000);
    app.add_plugin(plugin);
}

#[cfg(test)]
#[path = "../../../../tests/unit/gallery/demos/tidal_atlas/persistence.rs"]
mod tests;
