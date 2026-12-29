use crate::core::persistence::{EncodeOutcome, ModelCodec, PersistenceError};
use crate::gallery::play::shell_town::{Checkpoint, SAVE_LEN, Town};

use crate::prelude::*;

#[derive(Default)]
pub(super) struct Saved(u32);

// Only publish at a safe point. Queueing the operation keeps it outside both
// the input callback and the model's audio effect delivery.
#[system(order=PreRender)]
pub(super) fn flush(model: model!(Town), saved: res!(mut Saved), commands: commands!()) {
    let revision = model.sample(|game| game.revision);
    if revision != saved.0 {
        saved.0 = revision;
        commands.persistence().save_all();
    }
}

pub(super) struct PortLedger;

impl ModelCodec for PortLedger {
    type Model = Town;
    type Prepared = Checkpoint;

    fn encode(
        &self,
        model: &Town,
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

    fn prepare(&self, _: &Town, bytes: &[u8]) -> Result<Checkpoint, PersistenceError> {
        Checkpoint::decode(bytes).map_err(|_| PersistenceError::InvalidArchive)
    }

    fn apply(&self, model: &mut Town, prepared: Checkpoint) {
        model.restore(prepared);
    }
}
