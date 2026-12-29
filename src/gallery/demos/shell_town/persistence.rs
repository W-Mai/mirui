use crate::core::persistence::{EncodeOutcome, ModelCodec, PersistenceError};
use crate::gallery::play::shell_town::{Checkpoint, SAVE_LEN, Town};

use crate::prelude::*;

#[derive(Default)]
pub(super) struct Saved(u32);

/// Progress shown by a host before loading a saved crossing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckpointSummary {
    /// Best consecutive run, in tides.
    pub best: u32,
    /// Ports built from abandoned shells.
    pub ports: u32,
    /// Different species in the fishing log.
    pub species: u8,
    /// Route seals earned for completed orders.
    pub seals: u8,
    /// Best catch at the fish market, in items.
    pub market_record: u16,
    /// Ships successfully guided to port.
    pub ships: u16,
    /// Distinct sail patterns earned by using paired parts against the octopus.
    pub sails: u8,
}

impl CheckpointSummary {
    /// Read the value of the `shell_town/crossing` storage entry without
    /// mounting the game. Invalid or incomplete records return `None`.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let save = Checkpoint::decode(bytes).ok()?;
        Some(Self {
            best: save.home.record,
            ports: save.home.towns(),
            species: save.ledger.caught().count_ones() as u8,
            seals: save.ledger.stamps.count_ones() as u8,
            market_record: save.ledger.best,
            ships: save.ledger.wins[2],
            sails: save.rig.count(),
        })
    }
}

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
