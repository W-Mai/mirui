//! Deterministic 100,000-line Rust source generator backing the virtualized `CodeEditor` demo.
//!
//! Generates ~1.18 MiB of realistic Rust source and its `u32` line-start table at runtime without
//! bloating crate packages or WASM bundles with static text blobs. On `std` targets the corpus is
//! built once into a process-wide [`std::sync::OnceLock`] and borrowed zero-copy by every editor
//! instance.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write as _;

/// Number of logical lines generated for the default 100k stress document.
pub const INITIAL_LINE_COUNT: usize = 100_000;

/// Generated source text paired with its 0-based line-start byte offsets.
pub struct Corpus {
    pub source: String,
    pub line_starts: Vec<u32>,
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn range(&mut self, bound: usize) -> usize {
        (self.next() as usize) % bound
    }
}

/// Generate the deterministic 100,000-line Rust corpus and its `u32` line-start table.
#[must_use]
pub fn generate_corpus() -> Corpus {
    const VARS: [&str; 12] = ["a", "b", "c", "k", "m", "n", "p", "q", "v", "x", "y", "z"];
    const TYPES: [&str; 5] = ["u8", "u16", "u32", "i32", "usize"];
    const OPS: [&str; 5] = ["+", "-", "^", "|", "&"];
    const TAGS: [&str; 8] = ["spi", "dma", "irq", "pwm", "adc", "led", "bus", "crc"];

    let mut source = String::with_capacity(1_216 * 1024);
    let mut line_starts = Vec::with_capacity(INITIAL_LINE_COUNT);
    let mut rng = Rng(0xC310_0000_2026_u64);

    let mut emit = |line: &str, is_last: bool| {
        line_starts.push(source.len() as u32);
        source.push_str(line);
        if !is_last {
            source.push('\n');
        }
    };

    let mut line_no = 0usize;
    let mut buf = String::with_capacity(32);

    const TAIL: [&str; 6] = [
        "fn tail_100k(){",
        "  let a = 99;",
        "  let b = 0x1;",
        "  let ok = \"mirui\";",
        "  a + b",
        "} // 100k EOF!",
    ];
    let body_limit = INITIAL_LINE_COUNT - TAIL.len();

    emit("// 100k mirui", false);
    line_no += 1;

    while line_no + 8 <= body_limit {
        let func_id = (line_no / 7) % 10_000;
        let ty = TYPES[rng.range(TYPES.len())];
        let v1 = VARS[rng.range(VARS.len())];
        let v2 = VARS[rng.range(VARS.len())];
        let op = OPS[rng.range(OPS.len())];
        let tag = TAGS[rng.range(TAGS.len())];
        let n1 = rng.range(250) + 1;
        let n2 = rng.range(0xFF) + 1;

        buf.clear();
        let _ = write!(buf, "fn f{func_id:04}({v1}:{ty}){{");
        emit(&buf, false);
        line_no += 1;

        buf.clear();
        let _ = write!(buf, "  let {v2} = {n1};");
        emit(&buf, false);
        line_no += 1;

        buf.clear();
        let _ = write!(buf, "  let r = 0x{n2:02x};");
        emit(&buf, false);
        line_no += 1;

        buf.clear();
        let _ = write!(buf, "  // {tag} #{line_no}");
        emit(&buf, false);
        line_no += 1;

        buf.clear();
        let _ = write!(buf, "  if {v1} > {v2} {{");
        emit(&buf, false);
        line_no += 1;

        buf.clear();
        let _ = write!(buf, "    {v1} {op}= r;");
        emit(&buf, false);
        line_no += 1;

        emit("  }", false);
        line_no += 1;

        if line_no + 1 < INITIAL_LINE_COUNT {
            emit("}", false);
            line_no += 1;
        }
    }

    let remaining = INITIAL_LINE_COUNT - line_no;
    for i in 0..remaining {
        let is_last = i + 1 == remaining;
        let text = if i + TAIL.len() >= remaining {
            TAIL[i + TAIL.len() - remaining]
        } else {
            "// pad"
        };
        emit(text, is_last);
    }

    debug_assert_eq!(line_starts.len(), INITIAL_LINE_COUNT);
    Corpus {
        source,
        line_starts,
    }
}

/// Process-wide lazily initialized 100,000-line corpus shared zero-copy across editor instances.
#[cfg(feature = "std")]
#[must_use]
pub fn shared_corpus() -> &'static Corpus {
    static CORPUS: std::sync::OnceLock<Corpus> = std::sync::OnceLock::new();
    CORPUS.get_or_init(generate_corpus)
}
