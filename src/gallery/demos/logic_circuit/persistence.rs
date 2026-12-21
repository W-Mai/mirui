use crate::core::persistence::EncodeOutcome;
use crate::core::persistence::{ModelCodec, PersistenceError, PersistencePlugin};
use crate::gallery::play::circuit::{CircuitModel, CircuitProgress, SAVE_LEN};
use crate::prelude::{App, RendererFactory, Surface};

/// Keeps the stars of every task and the open task.
pub(super) struct CircuitArchive;

impl ModelCodec for CircuitArchive {
    type Model = CircuitModel;
    type Prepared = CircuitProgress;

    fn encode(
        &self,
        model: &CircuitModel,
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

    fn prepare(&self, _: &CircuitModel, bytes: &[u8]) -> Result<CircuitProgress, PersistenceError> {
        CircuitModel::decode_progress(bytes).map_err(|_| PersistenceError::InvalidArchive)
    }

    fn apply(&self, model: &mut CircuitModel, prepared: CircuitProgress) {
        model.apply_progress(prepared);
    }
}

pub(super) fn install_persistence<B, F>(app: &mut App<B, F>)
where
    B: Surface,
    F: RendererFactory<B>,
{
    use crate::gallery::play::storage::gallery_storage;

    let storage = match gallery_storage("mirui_logic_circuit.bin") {
        Ok(storage) => storage,
        Err(error) => {
            crate::warn!("logic_circuit persistence unavailable: {error}");
            return;
        }
    };

    let plugin = PersistencePlugin::new(storage)
        .codec(CircuitArchive)
        .autosave(1000);
    app.add_plugin(plugin);
}

#[cfg(test)]
#[path = "../../../../tests/unit/gallery/demos/logic_circuit/persistence.rs"]
mod tests;
