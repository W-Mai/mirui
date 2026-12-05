// A codec's encode step as native code writes it: reserve, resize, fill,
// and report through `PersistenceError` and `EncodeOutcome`.
// Native: 4 bytes of 7 → 28, + 100 (Encoded) + 3000 (Storage(Io)) + 40000
// (Deferred skips the write and keeps the output empty) = 43128.
// expect: 43128
use mirui::core::persistence::{EncodeOutcome, PersistenceError};
use mirui::core::storage::StorageError;

fn encode(defer: bool, output: &mut Vec<u8>) -> Result<EncodeOutcome, PersistenceError> {
    if defer {
        return Ok(EncodeOutcome::Deferred);
    }
    output.clear();
    output
        .try_reserve_exact(4)
        .map_err(|_| PersistenceError::Capacity)?;
    output.resize(6, 0);
    output.resize(4, 0);
    for byte in output.iter_mut() {
        *byte = 7;
    }
    Ok(EncodeOutcome::Encoded)
}

fn code(e: PersistenceError) -> i32 {
    match e {
        PersistenceError::Storage(StorageError::Io) => 3,
        PersistenceError::Capacity => 9,
        _ => 0,
    }
}

fn probe() -> i32 {
    let mut out = Vec::new();
    let mut total = 0;
    if encode(false, &mut out) == Ok(EncodeOutcome::Encoded) {
        total += 100;
    }
    for b in out.iter() {
        total += *b as i32;
    }
    total += 1000 * code(PersistenceError::Storage(StorageError::Io));
    let mut empty = Vec::new();
    if encode(true, &mut empty) == Ok(EncodeOutcome::Deferred) && empty.is_empty() {
        total += 40000;
    }
    total
}
