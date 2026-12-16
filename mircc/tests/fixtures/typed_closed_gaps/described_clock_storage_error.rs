// `clock_now_ns` reads the host clock and `StorageError` is a value enum,
// as in native code.
// expect: 1400000
use mirui::core::storage::StorageError;
use mirui::core::time::clock_now_ns;

fn code(e: StorageError) -> i32 {
    match e {
        StorageError::Unavailable => 1,
        StorageError::Io => 2,
        StorageError::InvalidData => 3,
        StorageError::Capacity => 4,
        StorageError::UnexpectedEof => 5,
    }
}

fn probe() -> i32 {
    let ms = clock_now_ns() / 1_000_000;
    let clock = if ms < u64::MAX { 1 } else { 0 };
    let err = if StorageError::Io != StorageError::Capacity {
        code(StorageError::Capacity)
    } else {
        0
    };
    err * 100_000 + clock * 1_000_000
}
