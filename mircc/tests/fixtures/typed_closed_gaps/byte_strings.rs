// Byte strings are `&'static [u8; N]` and the file-including macros read
// their file at compile time, relative to this source file, as in Rust.
// expect: 319
const MAGIC: &[u8] = b"MIR\x01";
const ABC: &[u8; 3] = b"abc";
const GREETING: &str = include_str!("byte_strings/greeting.txt");

fn probe() -> i32 {
    let c = b'x';
    let s: &[u8] = b"hi\n";
    let empty: &[u8] = b"";
    let raw = br"a\b";
    let data = include_bytes!("byte_strings/greeting.txt");
    let mut sum = 0;
    for b in data.iter() {
        sum += *b as i32;
    }
    MAGIC.len() as i32
        + MAGIC[3] as i32
        + ABC[1] as i32
        + c as i32
        + s[2] as i32
        + empty.len() as i32
        + raw.len() as i32
        + GREETING.len() as i32
        + (sum - 1100)
}
