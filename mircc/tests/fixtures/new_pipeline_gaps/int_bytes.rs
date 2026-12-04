// `u32::from_le_bytes` / `to_le_bytes` and friends, `is_multiple_of`.
// Native: 0x04030201 % 1000 = 67305985 % 1000 = 985; 985 + 1 + 20 + 300.
// expect: 1306
fn probe() -> i32 {
    let v = u32::from_le_bytes([1, 2, 3, 4]);
    let b = 0x0102u16.to_be_bytes();
    let w = i16::from_be_bytes([0xff, 0xfe]);
    let mut r = (v % 1000) as i32;
    if 12u32.is_multiple_of(4) && !12u32.is_multiple_of(5) {
        r += 1;
    }
    r += b[1] as i32 * 10;
    r - w as i32 * 149
}
