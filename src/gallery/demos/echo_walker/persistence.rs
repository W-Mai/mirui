use crate::core::persistence::EncodeOutcome;
use crate::core::persistence::{ModelCodec, PersistenceError, PersistencePlugin};
use crate::gallery::play::echo::EchoModel;
use crate::gallery::play::storage::{EchoReplayLog, ReplayKind, replay_echo};
use crate::prelude::{App, RendererFactory, Surface};

pub(super) struct EchoArchive;

impl ModelCodec for EchoArchive {
    type Model = EchoModel;
    type Prepared = EchoModel;
    fn encode(
        &self,
        model: &EchoModel,
        output: &mut alloc::vec::Vec<u8>,
    ) -> Result<EncodeOutcome, PersistenceError> {
        model.encode_replay(output).map(|()| EncodeOutcome::Encoded)
    }
    fn prepare(&self, _: &EchoModel, bytes: &[u8]) -> Result<EchoModel, PersistenceError> {
        let log = EchoReplayLog::decode(bytes, ReplayKind::Echo)
            .map_err(|_| PersistenceError::InvalidArchive)?;
        replay_echo(&log).map_err(|_| PersistenceError::InvalidArchive)
    }
    fn apply(&self, model: &mut EchoModel, prepared: EchoModel) {
        *model = prepared;
    }
}

pub(super) fn install_persistence<B, F>(app: &mut App<B, F>)
where
    B: Surface,
    F: RendererFactory<B>,
{
    use crate::gallery::play::storage::gallery_storage;

    let storage = match gallery_storage("mirui_echo_walker.bin") {
        Ok(storage) => storage,
        Err(error) => {
            crate::warn!("echo_walker persistence unavailable: {error}");
            return;
        }
    };

    let plugin = PersistencePlugin::new(storage)
        .codec(EchoArchive)
        .autosave(1000);
    app.add_plugin(plugin);
}

#[cfg(test)]
#[path = "../../../../tests/unit/gallery/demos/echo_walker/persistence.rs"]
mod tests;
