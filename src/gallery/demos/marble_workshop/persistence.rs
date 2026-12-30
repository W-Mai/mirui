use crate::core::persistence::{EncodeOutcome, ModelCodec, PersistenceError};
use crate::gallery::play::marble_workshop::{Checkpoint, SAVE_LEN, Workshop};
use crate::prelude::*;

#[derive(Default)]
pub(super) struct Saved(u32);

#[system(order=PreRender)]
pub(super) fn flush(model: model!(Workshop), saved: res!(mut Saved), commands: commands!()) {
    let revision = model.sample(|g| g.revision);
    if saved.0 != revision {
        saved.0 = revision;
        commands.persistence().save_all();
    }
}

pub(super) struct MarbleSave;

impl ModelCodec for MarbleSave {
    type Model = Workshop;
    type Prepared = Checkpoint;
    fn encode(
        &self,
        model: &Workshop,
        output: &mut alloc::vec::Vec<u8>,
    ) -> Result<EncodeOutcome, PersistenceError> {
        output.clear();
        output
            .try_reserve_exact(SAVE_LEN)
            .map_err(|_| PersistenceError::Capacity)?;
        output.extend_from_slice(&model.checkpoint.0);
        Ok(EncodeOutcome::Encoded)
    }
    fn prepare(&self, _: &Workshop, bytes: &[u8]) -> Result<Checkpoint, PersistenceError> {
        Checkpoint::decode(bytes).ok_or(PersistenceError::InvalidArchive)
    }
    fn apply(&self, model: &mut Workshop, prepared: Checkpoint) {
        model.restore(prepared);
    }
}

/// Summary for the save picker on hosts with several games or profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckpointSummary {
    /// Current stage, starting at one.
    pub stage: u32,
    /// Most stages cleared during a single run.
    pub best: u32,
    /// Marbles available for a full turn.
    pub capacity: u8,
}

impl CheckpointSummary {
    /// Inspect a validated `marble_workshop/run` entry before loading it.
    pub fn read(data: &[u8]) -> Option<Self> {
        let run = Checkpoint::decode(data)?.run();
        Some(Self {
            stage: run.stage,
            best: run.best,
            capacity: run.capacity(),
        })
    }
}
