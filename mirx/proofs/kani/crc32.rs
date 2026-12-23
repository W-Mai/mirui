use super::{Crc32, compute};

#[kani::proof]
#[kani::unwind(5)]
fn proof_crc32_split_invariance() {
    let buf: [u8; 4] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= buf.len());
    let split: usize = kani::any();
    kani::assume(split <= len);

    let whole = compute(&buf[..len]);
    let mut stream = Crc32::new();
    stream.update(&buf[..split]);
    stream.update(&buf[split..len]);
    assert_eq!(stream.finish(), whole);
}
