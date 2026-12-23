//! Multi-dimensional performance benchmark and stress-test suite for the
//! `miril` + `mircc` + `mirvm` dynamic module stack.
//!
//! Run in release mode for realistic numbers:
//! ```sh
//! cargo run -p mircc --example vm_perf_bench --release
//! ```
//!
//! Covers 9 dimensions:
//! 1. Single-parse compile (`miril` + `mircc`) & single-pass `verify_module` throughput
//! 2. Pure compute, zero-alloc iterator chains & deep recursion (Native vs VM)
//! 3. Reactive `#[model(export)]` + `ui!` + `app.step()` software render (Native vs VM)
//! 4. Collections (`ModelList`, `ModelMap`, `ModelSet`) scale, persistence & churn
//! 5. Type-erased generic `Signal<T>` & `Cow<'static, [T]>` hot-path allocs
//! 6. ECS 200-entity query + `commands.set::<prop::P>` & 64-widget local `#[view]` paint
//! 7. Described native `#[compose(export)]` `prop!(T)` & `NativeAbi::put_ref` (`PathStore::get`)
//! 8. 200 consecutive atomic hot-reloads churn & leak check
//! 9. Adversarial trap stress (fuel exhaustion, OOB slice, heap budget) & recovery

#![allow(clippy::too_many_lines)]

use std::cell::RefCell;
use std::hint::black_box;
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use mircc::Compiler;
use mirui::api::NativeApi;
use mirui::app::App;
use mirui::core::persistence::PersistencePlugin;
use mirui::core::storage::{MemoryStorage, Storage, StorageError, WriteOutcome};
use mirui::render::path::PathStore;
use mirui::types::Fixed;
use mirvm::error::{TrapCode, VmError};
use mirvm::format::{CapabilityMask, VerifyLimits, verify_module};
use mirvm::runtime::{MirvmAppExt, VmLimits, VmRuntime};
use mirvm::val::Val;
use mirvm::{Module, ModuleResourcesPlugin};

mirui_test_support::install_tracking_allocator!();

#[derive(Clone, Copy, Debug)]
struct AllocSnapshot {
    allocs: usize,
    bytes: usize,
    live_allocs: isize,
    live_bytes: isize,
}

fn measure_allocs<R>(f: impl FnOnce() -> R) -> (R, AllocSnapshot) {
    let (result, stats) = mirui_test_support::alloc_track::tracked_stats(f);
    let snap = AllocSnapshot {
        allocs: stats.count,
        bytes: stats.allocated,
        live_allocs: stats.net_live_allocations(),
        live_bytes: stats.net_live_bytes(),
    };
    (result, snap)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct VmRowRecord {
    name: String,
    avg_ns: f64,
    p50_ns: u64,
    p95_ns: u64,
    p99_ns: u64,
    ops_per_sec: f64,
    notes: String,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct VmSectionRecord {
    id: String,
    title: String,
    rows: Vec<VmRowRecord>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct VmBenchExport {
    schema_version: u32,
    kind: &'static str,
    profile_id: &'static str,
    mirui_version: &'static str,
    build_profile: &'static str,
    host_os: &'static str,
    host_arch: &'static str,
    sections: Vec<VmSectionRecord>,
}

fn report_sink() -> &'static Mutex<Vec<VmSectionRecord>> {
    static SINK: OnceLock<Mutex<Vec<VmSectionRecord>>> = OnceLock::new();
    SINK.get_or_init(|| Mutex::new(Vec::new()))
}

#[derive(Clone, Copy, Debug)]
struct Stats {
    avg_ns: f64,
    p50_ns: u64,
    p95_ns: u64,
    p99_ns: u64,
    ops_per_sec: f64,
}

fn percentile(sorted: &[u64], p: f64) -> u64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn bench_latency(warmup: usize, iters: usize, mut f: impl FnMut()) -> Stats {
    for _ in 0..warmup {
        f();
    }
    let mut samples = Vec::with_capacity(iters);
    let total_start = Instant::now();
    for _ in 0..iters {
        let t0 = Instant::now();
        f();
        samples.push(t0.elapsed().as_nanos() as u64);
    }
    let total_ns = total_start.elapsed().as_nanos() as f64;
    samples.sort_unstable();
    let sum: u64 = samples.iter().sum();
    let avg_ns = sum as f64 / iters.max(1) as f64;
    Stats {
        avg_ns,
        p50_ns: percentile(&samples, 0.50),
        p95_ns: percentile(&samples, 0.95),
        p99_ns: percentile(&samples, 0.99),
        ops_per_sec: if total_ns > 0.0 {
            (iters as f64) * 1e9 / total_ns
        } else {
            0.0
        },
    }
}

fn fmt_dur(ns: f64) -> String {
    if ns >= 1_000_000.0 {
        format!("{:.2} ms", ns / 1_000_000.0)
    } else if ns >= 1_000.0 {
        format!("{:.2} us", ns / 1_000.0)
    } else {
        format!("{:.1} ns", ns)
    }
}

fn print_row(name: &str, s: Stats, extra: &str) {
    println!(
        "  {:<38} | {:>9} | {:>9} | {:>9} | {:>9} | {:>10.0}/s | {}",
        name,
        fmt_dur(s.avg_ns),
        fmt_dur(s.p50_ns as f64),
        fmt_dur(s.p95_ns as f64),
        fmt_dur(s.p99_ns as f64),
        s.ops_per_sec,
        extra,
    );
    if let Ok(mut sections) = report_sink().lock()
        && let Some(section) = sections.last_mut()
    {
        section.rows.push(VmRowRecord {
            name: name.to_string(),
            avg_ns: (s.avg_ns * 100.0).round() / 100.0,
            p50_ns: s.p50_ns,
            p95_ns: s.p95_ns,
            p99_ns: s.p99_ns,
            ops_per_sec: (s.ops_per_sec * 100.0).round() / 100.0,
            notes: extra.to_string(),
        });
    }
}

fn print_header(title: &str) {
    println!(
        "\n================================================================================================================"
    );
    println!("[{title}]");
    println!(
        "  {:<38} | {:>9} | {:>9} | {:>9} | {:>9} | {:>12} | notes / allocs",
        "benchmark", "avg", "p50", "p95", "p99", "throughput"
    );
    println!("  {}", "-".repeat(108));
    if let Ok(mut sections) = report_sink().lock() {
        let idx = sections.len() + 1;
        sections.push(VmSectionRecord {
            id: format!("dim_{idx}"),
            title: title.to_string(),
            rows: Vec::new(),
        });
    }
}

// ---------------------------------------------------------------------------
// Native baselines & self-contained extension for Benchmark 3, 6, 7
// ---------------------------------------------------------------------------

mod native_hud {
    use mirui::prelude::*;

    #[model(export)]
    pub struct NativeHud {
        #[observe]
        pub rpm: i32,
        #[observe]
        pub boost: bool,
    }

    #[model]
    impl NativeHud {
        pub fn new() -> Self {
            Self {
                rpm: 2400,
                boost: false,
            }
        }

        pub fn tick(&mut self, delta: i32) {
            self.rpm = (self.rpm + delta) % 9000;
            self.boost = self.rpm > 6000;
        }
    }

    #[compose]
    pub fn panel(state: model!(NativeHud)) -> Entity {
        ui! {
            Column (padding: 8, gap: 6, bg_color: ColorToken::Surface) {
                Text (capacity: 16, font_size: 16, ${ format_args!("RPM {:04}", state.rpm()) })
                if ${ state.boost() } {
                    Text ("BOOST", font_size: 12, text_color: Color::rgb(255, 110, 64))
                } else {
                    Text ("CRUISE", font_size: 12, text_color: Color::rgb(120, 220, 140))
                }
            }
        }
    }
}

mod native_view_bench {
    use mirui::prelude::draw::*;
    use mirui::prelude::*;
    use mirui::render::FillRule;
    use mirui::render::command::{DrawCommand, Paint};
    use mirui::types::Transform;

    const TRI: Path = path!(M 0 0 L 16 8 L 0 16 Z);

    #[mirui::component]
    #[derive(Clone, Copy)]
    pub struct Tile {
        pub color: Color,
    }

    impl Default for Tile {
        fn default() -> Self {
            Self {
                color: Color::rgb(255, 255, 255),
            }
        }
    }

    #[mirui::view(component = Tile, name = "Tile", priority = 60)]
    pub fn tile_render(component: component!(), paint: paint!()) {
        let r = paint.rect();
        let t = paint.transform().compose(&Transform::translate(r.x, r.y));
        let fill = Paint::Color(component.color);
        paint.draw(&DrawCommand::FillPath {
            path: &TRI,
            transform: t,
            paint: &fill,
            opa: 255,
            fill_rule: FillRule::NonZero,
        });
    }

    #[compose]
    pub fn grid64() -> Entity {
        ui! {
            Row (padding: 4, gap: 2, bg_color: ColorToken::Surface) {
                walk 0..64 with i {
                    View (width: 16, height: 16) [Tile {
                        color: Color::rgb(((i * 7) % 255) as u8, 140, 220),
                    }]
                }
            }
        }
    }
}

mod bench_ext {
    use mirui::prelude::*;

    #[compose(export)]
    pub fn meter_badge(label: &str, value: prop!(i32)) -> Entity {
        let title = label.to_string();
        ui! {
            Row (gap: 4) {
                Text (title.clone(), font_size: 12)
                Text (capacity: 12, font_size: 12, ${ format_args!("{}", value.get()) })
            }
        }
    }

    mirui::native_manifest! {
        pub BenchExt;
        namespace = "bench_ext";
        version = 1;
        composes: [meter_badge];
    }
}

#[derive(Clone, Default)]
struct SharedStore(Rc<RefCell<MemoryStorage>>);

impl Storage for SharedStore {
    fn read(&self, key: &str) -> Result<Option<Vec<u8>>, StorageError> {
        self.0.borrow().read(key)
    }

    fn write(&mut self, key: &str, bytes: &[u8]) -> Result<WriteOutcome, StorageError> {
        self.0.borrow_mut().write(key, bytes)
    }

    fn remove(&mut self, key: &str) -> Result<(), StorageError> {
        self.0.borrow_mut().remove(key)
    }
}

// ---------------------------------------------------------------------------
// Dynamic module sources
// ---------------------------------------------------------------------------

const SRC_SMALL_HUD: &str = r#"
use mirui::prelude::*;

#[model(export)]
pub struct Hud {
    #[observe]
    pub rpm: i32,
    #[observe]
    pub boost: bool,
}

#[model]
impl Hud {
    pub fn new() -> Self {
        Self { rpm: 2400, boost: false }
    }

    pub fn tick(&mut self, delta: i32) {
        self.rpm = (self.rpm + delta) % 9000;
        self.boost = self.rpm > 6000;
    }
}

#[compose(export)]
pub fn panel(state: model!(Hud)) -> Entity {
    ui! {
        Column (padding: 8, gap: 6, bg_color: ColorToken::Surface) {
            Text (capacity: 16, font_size: 16, ${ format_args!("RPM {:04}", state.rpm()) })
            if ${ state.boost() } {
                Text ("BOOST", font_size: 12, text_color: Color::rgb(255, 110, 64))
            } else {
                Text ("CRUISE", font_size: 12, text_color: Color::rgb(120, 220, 140))
            }
        }
    }
}
"#;

const SRC_COMPUTE: &str = r#"
use mirui::types::Fixed;

pub fn int_sieve_checksum(limit: i32) -> i32 {
    let mut sum: i32 = 0;
    let mut n: i32 = 2;
    while n < limit {
        let mut prime = true;
        let mut d: i32 = 2;
        while d * d <= n {
            if n % d == 0 {
                prime = false;
                break;
            }
            d += 1;
        }
        if prime {
            sum = sum.wrapping_add(n);
        }
        n += 1;
    }
    sum
}

pub fn fixed_physics_steps(steps: i32) -> i32 {
    let dt = Fixed::from_ratio(1, 60);
    let gravity = Fixed::from_ratio(981, 100);
    let drag = Fixed::from_ratio(99, 100);
    let mut x = Fixed::ZERO;
    let mut v = Fixed::from_int(12);
    let mut i = 0;
    while i < steps {
        v = (v - gravity * dt) * drag;
        x += v * dt;
        if x < Fixed::ZERO {
            x = Fixed::ZERO;
            v = -v * Fixed::from_ratio(8, 10);
        }
        i += 1;
    }
    x.to_int()
}

pub fn iter_pipeline(seed: i32) -> i32 {
    let mut arr = [0i32; 256];
    let mut i = 0usize;
    while i < 256 {
        arr[i] = seed.wrapping_add((i as i32).wrapping_mul(3));
        i += 1;
    }
    arr.iter()
        .copied()
        .filter(|x| *x % 3 != 0)
        .map(|x| x.wrapping_mul(5).wrapping_add(1))
        .enumerate()
        .fold(0i32, |acc, (idx, v)| acc.wrapping_add(v ^ (idx as i32)))
}

fn recurse(depth: i32, acc: i32) -> i32 {
    if depth <= 0 {
        acc
    } else {
        recurse(depth - 1, acc.wrapping_add(depth * 3))
    }
}

pub fn deep_call(depth: i32) -> i32 {
    recurse(depth, 7)
}
"#;

const SRC_COLLECTIONS: &str = r#"
use mirui::prelude::*;

#[model(persistence)]
pub struct Entry {
    #[observe]
    #[persist]
    pub score: i32,
    #[persist]
    pub flags: u32,
}

#[model]
impl Entry {
    pub fn new() -> Self {
        Self { score: 0, flags: 0 }
    }
    pub fn bump(&mut self, delta: i32) {
        self.score += delta;
        self.flags ^= 1;
    }
}

#[model(export, persistence(key = "bench/collections"))]
pub struct Store {
    #[persist]
    pub list: model!(owned ModelList<Entry>),
    #[persist]
    pub map: model!(owned ModelMap<i32, Entry>),
    #[persist]
    pub set: model!(owned ModelSet<i32>),
}

#[model]
impl Store {
    pub fn new() -> Self {
        Self {
            list: ModelList::new().into(),
            map: ModelMap::new().into(),
            set: ModelSet::new().into(),
        }
    }

    pub fn fill_all(&mut self, n: i32) -> i32 {
        self.list.clear();
        self.map.clear();
        self.set.clear();
        let _ = self.list.reserve(n as usize);
        let _ = self.map.reserve(n as usize);
        let _ = self.set.reserve(n as usize);
        let mut i = 0;
        while i < n {
            let mut e = Entry::new();
            e.score = i * 10;
            e.flags = i as u32;
            let _ = self.list.try_push(e);
            let mut m = Entry::new();
            m.score = i * 20;
            m.flags = i as u32;
            let _ = self.map.insert(i, m);
            let _ = self.set.insert(i);
            i += 1;
        }
        self.list.len() as i32
    }

    pub fn lookup_sum(&self, n: i32) -> i32 {
        let mut total = 0i32;
        let mut i = 0;
        while i < n {
            if let Some(item) = self.list.get(i as usize) {
                total = total.wrapping_add(item.score());
            }
            if let Some(item) = self.map.get(&i) {
                total = total.wrapping_add(item.score());
            }
            if self.set.contains(&i) {
                total = total.wrapping_add(1);
            }
            i += 1;
        }
        total
    }

    pub fn mutate_all(&mut self, n: i32) -> i32 {
        let mut i = 0;
        while i < n {
            if let Some(item) = self.map.get_mut(&i) {
                item.bump(1);
            }
            i += 1;
        }
        self.map.len() as i32
    }

    pub fn clear_all(&mut self) {
        self.list.clear();
        self.map.clear();
        self.set.clear();
    }
}
"#;

const SRC_SIGNAL_COW: &str = r#"
extern crate alloc;
use alloc::borrow::Cow;
use alloc::vec::Vec;
use mirui::prelude::*;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Gauge {
    pub a: i32,
    pub b: i32,
    pub c: u32,
}

const STATIC_DATA: [i32; 64] = [
    1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16,
    17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32,
    33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48,
    49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64,
];

pub fn cow_borrowed_sum(k: i32) -> i32 {
    let slice: Cow<'static, [i32]> = Cow::Borrowed(&STATIC_DATA);
    let mut sum = 0i32;
    for v in slice.as_ref() {
        sum = sum.wrapping_add(*v * k);
    }
    sum
}

pub fn cow_owned_sum(n: i32) -> i32 {
    let mut vec = Vec::new();
    let mut i = 0;
    while i < n {
        vec.push(i * 2);
        i += 1;
    }
    let owned: Cow<'static, [i32]> = Cow::Owned(vec);
    let mut sum = 0i32;
    for v in owned.as_ref() {
        sum = sum.wrapping_add(*v);
    }
    sum
}

pub fn generic_signal_burst(iters: i32) -> i32 {
    let sig = Signal::new(Gauge { a: 1, b: 2, c: 3 });
    let mut acc = 0i32;
    let mut i = 0;
    while i < iters {
        sig.set(Gauge { a: i, b: i * 2, c: i as u32 });
        let g = sig.get();
        acc = acc.wrapping_add(g.a + g.b);
        i += 1;
    }
    acc
}
"#;

const SRC_ECS_AND_VIEW: &str = r#"
use mirui::prelude::draw::*;
use mirui::prelude::*;
use mirui::render::FillRule;
use mirui::render::command::{DrawCommand, Paint};
use mirui::types::Transform;
use mirui::ui::property::prop;

const TRI: Path = path!(M 0 0 L 16 8 L 0 16 Z);

#[component]
#[derive(Clone, Copy, Default)]
pub struct Mover {
    pub x: i32,
    pub vx: i32,
}

#[component]
#[derive(Clone, Copy)]
pub struct Tile {
    pub color: Color,
}

impl Default for Tile {
    fn default() -> Self {
        Self {
            color: Color::rgb(255, 255, 255),
        }
    }
}

#[view(component = Tile, name = "Tile", priority = 60)]
pub fn tile_render(component: component!(), paint: paint!()) {
    let r = paint.rect();
    let t = paint.transform().compose(&Transform::translate(r.x, r.y));
    let fill = Paint::Color(component.color);
    paint.draw(&DrawCommand::FillPath {
        path: &TRI,
        transform: t,
        paint: &fill,
        opa: 255,
        fill_rule: FillRule::NonZero,
    });
}

#[system(export)]
pub fn move_200(rows: query!(Entity, mut Mover), commands: commands!()) {
    for (entity, mover) in rows {
        mover.x = (mover.x + mover.vx) % 240;
        commands.set::<prop::Left>(entity, Dimension::Px(Fixed::from_int(mover.x)));
    }
}

#[compose(export)]
pub fn ecs_scene() -> Entity {
    ui! {
        View (width: 320, height: 240) {
            walk 0..200 with i {
                View (left: i, top: i % 100, width: 4, height: 4) [Mover { x: i, vx: 3 }]
            }
        }
    }
}

#[compose(export)]
pub fn grid64() -> Entity {
    ui! {
        Row (padding: 4, gap: 2, bg_color: ColorToken::Surface) {
            walk 0..64 with i {
                View (width: 16, height: 16) [Tile {
                    color: Color::rgb(((i * 7) % 255) as u8, 140, 220),
                }]
            }
        }
    }
}
"#;

const SRC_EXT_AND_REF: &str = r#"
use bench_ext::meter_badge;
use mirui::prelude::draw::*;
use mirui::prelude::*;
use mirui::render::path::{PathId, PathStore};

const STAR: Path = path!(M 0 0 L 10 10 L 0 10 Z);

#[model(export)]
pub struct ExtState {
    #[observe]
    pub reading: i32,
    pub path_id: Option<PathId>,
}

#[model]
impl ExtState {
    pub fn new() -> Self {
        Self { reading: 10, path_id: None }
    }
    pub fn set_path(&mut self, id: PathId) {
        self.path_id = Some(id);
    }
    pub fn get_path(&self) -> Option<PathId> {
        self.path_id
    }
    pub fn step(&mut self, d: i32) {
        self.reading = self.reading.wrapping_add(d);
    }
}

#[compose(export)]
pub fn panel(state: model!(ExtState)) -> Entity {
    let pid = cx.paths().insert(STAR.clone()).unwrap();
    let _ = state.set_path(pid);
    ui! {
        Column (padding: 4, gap: 4) {
            meter_badge("EXT", ${ state.reading() })
        }
    }
}

#[system(export)]
pub fn probe_paths(state: model!(ExtState), paths: res!(PathStore)) {
    if let Some(pid) = state.get_path() {
        let mut i = 0u32;
        while i < 64 {
            if let Ok(p) = paths.get(pid) {
                let _ = p.bbox();
            }
            i += 1;
        }
    }
}
"#;

const SRC_RELOAD_V1: &str = r#"
use mirui::prelude::*;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Pair {
    pub a: i32,
    pub b: i32,
}

#[model]
pub struct RowItem {
    #[observe]
    pub v: i32,
}

#[model]
impl RowItem {
    pub fn new() -> Self { Self { v: 1 } }
}

#[model(export)]
pub struct ReloadState {
    #[observe]
    pub counter: i32,
    pub items: model!(owned ModelList<RowItem>),
    pub index: model!(owned ModelMap<i32, RowItem>),
    pub tags: model!(owned ModelSet<i32>),
}

#[model]
impl ReloadState {
    pub fn new() -> Self {
        Self {
            counter: 1,
            items: ModelList::new().into(),
            index: ModelMap::new().into(),
            tags: ModelSet::new().into(),
        }
    }
    pub fn bump(&mut self) {
        self.counter += 1;
        if self.items.len() < 8 {
            let _ = self.items.reserve(1);
            let _ = self.index.reserve(1);
            let _ = self.tags.reserve(1);
            let mut r = RowItem::new();
            r.v = self.counter;
            let _ = self.items.try_push(r);
            let mut m = RowItem::new();
            m.v = self.counter * 2;
            let _ = self.index.insert(self.counter % 8, m);
            let _ = self.tags.insert(self.counter % 8);
        }
    }
}

#[compose(export)]
pub fn panel(state: model!(ReloadState)) -> Entity {
    let sig = Signal::new(Pair { a: 1, b: 2 });
    ui! {
        Column (padding: 4, gap: 4) {
            Text (capacity: 20, ${ format_args!("v1:{} s:{}", state.counter(), sig.get().a) })
        }
    }
}
"#;

const SRC_RELOAD_V2: &str = r#"
use mirui::prelude::*;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Pair {
    pub a: i32,
    pub b: i32,
}

#[model]
pub struct RowItem {
    #[observe]
    pub v: i32,
}

#[model]
impl RowItem {
    pub fn new() -> Self { Self { v: 2 } }
}

#[model(export)]
pub struct ReloadState {
    #[observe]
    pub counter: i32,
    #[observe]
    pub extra: i32,
    pub items: model!(owned ModelList<RowItem>),
    pub index: model!(owned ModelMap<i32, RowItem>),
    pub tags: model!(owned ModelSet<i32>),
}

#[model]
impl ReloadState {
    pub fn new() -> Self {
        Self {
            counter: 1,
            extra: 42,
            items: ModelList::new().into(),
            index: ModelMap::new().into(),
            tags: ModelSet::new().into(),
        }
    }
    pub fn bump(&mut self) {
        self.counter += 1;
        self.extra = self.counter * 3;
    }
}

#[compose(export)]
pub fn panel(state: model!(ReloadState)) -> Entity {
    let sig = Signal::new(Pair { a: 3, b: 4 });
    ui! {
        Column (padding: 6, gap: 6) {
            Text (capacity: 24, ${ format_args!("v2:{}/{} s:{}", state.counter(), state.extra(), sig.get().b) })
        }
    }
}
"#;

const SRC_ADVERSARIAL_TRAPS: &str = r#"
extern crate alloc;
use alloc::vec::Vec;

pub fn spin_forever() -> i32 {
    let mut x = 0i32;
    loop {
        x = x.wrapping_add(1);
    }
}

pub fn oob_read(idx: usize) -> i32 {
    let arr = [10i32, 20, 30, 40];
    arr[idx]
}

pub fn blow_heap(n: usize) -> usize {
    let mut v: Vec<i32> = Vec::new();
    let mut i = 0;
    while i < n {
        v.push(i as i32);
        i += 1;
    }
    v.len()
}
"#;

// ---------------------------------------------------------------------------
// Native compute baselines for Benchmark 2
// ---------------------------------------------------------------------------

fn native_int_sieve_checksum(limit: i32) -> i32 {
    let mut sum: i32 = 0;
    let mut n: i32 = 2;
    while n < limit {
        let mut prime = true;
        let mut d: i32 = 2;
        while d * d <= n {
            if n % d == 0 {
                prime = false;
                break;
            }
            d += 1;
        }
        if prime {
            sum = sum.wrapping_add(n);
        }
        n += 1;
    }
    sum
}

fn native_fixed_physics_steps(steps: i32) -> i32 {
    let dt = Fixed::from_ratio(1, 60);
    let gravity = Fixed::from_ratio(981, 100);
    let drag = Fixed::from_ratio(99, 100);
    let mut x = Fixed::ZERO;
    let mut v = Fixed::from_int(12);
    let mut i = 0;
    while i < steps {
        v = (v - gravity * dt) * drag;
        x += v * dt;
        if x < Fixed::ZERO {
            x = Fixed::ZERO;
            v = -v * Fixed::from_ratio(8, 10);
        }
        i += 1;
    }
    x.to_int()
}

fn native_iter_pipeline(seed: i32) -> i32 {
    let mut arr = [0i32; 256];
    for (i, slot) in arr.iter_mut().enumerate() {
        *slot = seed.wrapping_add((i as i32).wrapping_mul(3));
    }
    arr.iter()
        .copied()
        .filter(|x| *x % 3 != 0)
        .map(|x| x.wrapping_mul(5).wrapping_add(1))
        .enumerate()
        .fold(0i32, |acc, (idx, v)| acc.wrapping_add(v ^ (idx as i32)))
}

fn native_recurse(depth: i32, acc: i32) -> i32 {
    if depth <= 0 {
        acc
    } else {
        native_recurse(depth - 1, acc.wrapping_add(depth * 3))
    }
}

// ---------------------------------------------------------------------------
// Benchmark runners
// ---------------------------------------------------------------------------

fn bench_1_compile_and_verify() {
    print_header("1. Compile Pipeline (Single-Parse miril+mircc) & Verifier Throughput");
    let cc = Compiler::new();
    let ecs_lab_src = include_str!("../../docs/examples/mirvm-playground/src/presets/ecs_lab.rs");
    let orbit_src =
        include_str!("../../docs/examples/mirvm-playground/src/presets/orbit_console.rs");
    let cases = [
        ("compile: small_hud", SRC_SMALL_HUD, 20),
        ("compile: collections (List+Map+Set)", SRC_COLLECTIONS, 15),
        ("compile: playground ecs_lab", ecs_lab_src, 10),
        ("compile: playground orbit_console", orbit_src, 10),
    ];

    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };

    for (label, src, iters) in cases {
        let mut last_bytes = Vec::new();
        let mut fns = 0;
        let mut bps = 0;
        let s = bench_latency(2, iters, || {
            let out = cc.compile_str(black_box(src)).expect("compile");
            fns = out.summary.function_count;
            bps = out.summary.blueprint_count;
            last_bytes = out.mrvm_bytes;
        });
        print_row(
            label,
            s,
            &format!(
                "src={}B -> mrvm={}B ({fns} fns, {bps} bps)",
                src.len(),
                last_bytes.len()
            ),
        );

        let verify_stats = bench_latency(10, 500, || {
            verify_module(black_box(&last_bytes), &limits).expect("verify");
        });
        let mb_s = (last_bytes.len() as f64 / (1024.0 * 1024.0)) * verify_stats.ops_per_sec;
        print_row(
            &format!("  verify: {}", label.trim_start_matches("compile: ")),
            verify_stats,
            &format!("{mb_s:.1} MB/s"),
        );
    }
}

fn bench_2_compute_native_vs_vm() {
    print_header("2. Pure Compute, Zero-Alloc Iterators & Deep Call Stack (Native vs VM)");
    let out = Compiler::new()
        .with_module_name("compute")
        .compile_str(SRC_COMPUTE)
        .expect("compile compute");
    let mut app = App::headless(64, 64);
    let limits = VmLimits {
        fuel_per_callback: 5_000_000,
        max_call_depth: 64,
        value_stack_slots: 4096,
        ..Default::default()
    };
    app.world
        .insert_resource(VmRuntime::new().with_vm_limits(limits));
    let module = Module::from_mrvm(out.mrvm_bytes).expect("module");
    let id = app.load_module(&module).expect("load").id();

    // Prime and assert exact parity first.
    assert_eq!(
        VmRuntime::call_named(&mut app.world, id, "int_sieve_checksum", &[Val::i32(400)]).unwrap(),
        Val::i32(native_int_sieve_checksum(400))
    );
    assert_eq!(
        VmRuntime::call_named(&mut app.world, id, "fixed_physics_steps", &[Val::i32(200)]).unwrap(),
        Val::i32(native_fixed_physics_steps(200))
    );
    assert_eq!(
        VmRuntime::call_named(&mut app.world, id, "iter_pipeline", &[Val::i32(17)]).unwrap(),
        Val::i32(native_iter_pipeline(17))
    );
    assert_eq!(
        VmRuntime::call_named(&mut app.world, id, "deep_call", &[Val::i32(32)]).unwrap(),
        Val::i32(native_recurse(32, 7))
    );

    // 2a. Prime sieve (limit=400)
    let nat = bench_latency(50, 2000, || {
        black_box(native_int_sieve_checksum(black_box(400)));
    });
    let vm = bench_latency(20, 500, || {
        black_box(
            VmRuntime::call_named(&mut app.world, id, "int_sieve_checksum", &[Val::i32(400)])
                .unwrap(),
        );
    });
    let (_, allocs) = measure_allocs(|| {
        VmRuntime::call_named(&mut app.world, id, "int_sieve_checksum", &[Val::i32(400)]).unwrap()
    });
    print_row("prime_sieve(400) [native]", nat, "baseline");
    print_row(
        "prime_sieve(400) [vm]",
        vm,
        &format!(
            "{:.1}x vs native | {} allocs ({}B)",
            vm.avg_ns / nat.avg_ns.max(1.0),
            allocs.allocs,
            allocs.bytes
        ),
    );

    // 2b. Fixed physics (200 steps)
    let nat = bench_latency(50, 2000, || {
        black_box(native_fixed_physics_steps(black_box(200)));
    });
    let vm = bench_latency(20, 500, || {
        black_box(
            VmRuntime::call_named(&mut app.world, id, "fixed_physics_steps", &[Val::i32(200)])
                .unwrap(),
        );
    });
    let (_, allocs) = measure_allocs(|| {
        VmRuntime::call_named(&mut app.world, id, "fixed_physics_steps", &[Val::i32(200)]).unwrap()
    });
    print_row("fixed_physics(200) [native]", nat, "baseline");
    print_row(
        "fixed_physics(200) [vm]",
        vm,
        &format!(
            "{:.1}x vs native | {} allocs ({}B)",
            vm.avg_ns / nat.avg_ns.max(1.0),
            allocs.allocs,
            allocs.bytes
        ),
    );

    // 2c. Iterator pipeline ([i32; 256])
    let nat = bench_latency(50, 2000, || {
        black_box(native_iter_pipeline(black_box(17)));
    });
    let vm = bench_latency(20, 500, || {
        black_box(
            VmRuntime::call_named(&mut app.world, id, "iter_pipeline", &[Val::i32(17)]).unwrap(),
        );
    });
    let (_, allocs) = measure_allocs(|| {
        VmRuntime::call_named(&mut app.world, id, "iter_pipeline", &[Val::i32(17)]).unwrap()
    });
    print_row("iter_pipeline(256) [native]", nat, "baseline");
    print_row(
        "iter_pipeline(256) [vm]",
        vm,
        &format!(
            "{:.1}x vs native | {} allocs ({}B)",
            vm.avg_ns / nat.avg_ns.max(1.0),
            allocs.allocs,
            allocs.bytes
        ),
    );

    // 2d. Deep recursion (depth=32)
    let nat = bench_latency(100, 5000, || {
        black_box(native_recurse(black_box(32), 7));
    });
    let vm = bench_latency(50, 2000, || {
        black_box(VmRuntime::call_named(&mut app.world, id, "deep_call", &[Val::i32(32)]).unwrap());
    });
    let (_, allocs) = measure_allocs(|| {
        VmRuntime::call_named(&mut app.world, id, "deep_call", &[Val::i32(32)]).unwrap()
    });
    print_row("deep_call(depth=32) [native]", nat, "baseline");
    print_row(
        "deep_call(depth=32) [vm]",
        vm,
        &format!(
            "{:.1}x vs native | {} allocs ({}B)",
            vm.avg_ns / nat.avg_ns.max(1.0),
            allocs.allocs,
            allocs.bytes
        ),
    );
}

fn bench_3_reactive_hud_frame() {
    print_header("3. Reactive Model Mutation + UI Frame Step & SW Render (Native vs VM)");

    // Native app
    let mut nat_app = App::headless(240, 120);
    let nat_model = nat_app.add_model(native_hud::NativeHud::new()).finish();
    let nat_root = nat_app.spawn_root().id();
    nat_app.compose(nat_root, native_hud::panel(nat_model.clone()));
    nat_app.step();

    let nat_stats = bench_latency(30, 400, || {
        nat_model.tick(350);
        nat_app.step();
    });
    let (_, nat_allocs) = measure_allocs(|| {
        nat_model.tick(350);
        nat_app.step();
    });

    // Dynamic VM app
    let out = Compiler::new()
        .with_module_name("hud")
        .compile_str(SRC_SMALL_HUD)
        .expect("compile hud");
    let mut vm_app = App::headless(240, 120);
    let module = Module::from_mrvm(out.mrvm_bytes).expect("module");
    let handle = vm_app.load_module(&module).expect("load");
    let id = handle.id();
    let vm_root = vm_app.spawn_root().id();
    vm_app.compose(vm_root, handle.mount("panel"));
    vm_app.step();

    let vm_stats = bench_latency(30, 400, || {
        VmRuntime::call_named(&mut vm_app.world, id, "Hud::tick", &[Val::i32(350)]).unwrap();
        vm_app.step();
    });
    let (_, vm_allocs) = measure_allocs(|| {
        VmRuntime::call_named(&mut vm_app.world, id, "Hud::tick", &[Val::i32(350)]).unwrap();
        vm_app.step();
    });

    print_row(
        "hud model+step+render [native]",
        nat_stats,
        &format!("{} allocs ({}B)/frame", nat_allocs.allocs, nat_allocs.bytes),
    );
    print_row(
        "hud model+step+render [vm]",
        vm_stats,
        &format!(
            "{:.2}x vs native | {} allocs ({}B)/frame",
            vm_stats.avg_ns / nat_stats.avg_ns.max(1.0),
            vm_allocs.allocs,
            vm_allocs.bytes
        ),
    );
}

fn bench_4_collections_and_persistence() {
    print_header("4. Collections Scale (ModelList / ModelMap / ModelSet), Persistence & Churn");
    let out = Compiler::new()
        .with_module_name("coll")
        .compile_str(SRC_COLLECTIONS)
        .expect("compile collections");
    let module = Module::from_mrvm(out.mrvm_bytes).expect("module");

    for n in [100i32, 500i32] {
        let store = SharedStore::default();
        let mut app = App::headless(64, 64);
        app.add_plugin(PersistencePlugin::new(store.clone()));
        let limits = VmLimits {
            fuel_per_callback: 5_000_000,
            model_slots: 4096,
            heap_bytes: 2 * 1024 * 1024,
            ..Default::default()
        };
        app.world
            .insert_resource(VmRuntime::new().with_vm_limits(limits));
        let id = app.load_module(&module).expect("load").id();

        let fill_stats = bench_latency(2, 10, || {
            let res = VmRuntime::call_named(&mut app.world, id, "Store::fill_all", &[Val::i32(n)])
                .unwrap();
            assert_eq!(res, Val::i32(n));
        });
        print_row(
            &format!("fill List+Map+Set (N={n})"),
            fill_stats,
            "3xN inserts",
        );

        let lookup_stats = bench_latency(5, 30, || {
            black_box(
                VmRuntime::call_named(&mut app.world, id, "Store::lookup_sum", &[Val::i32(n)])
                    .unwrap(),
            );
        });
        print_row(
            &format!("lookup List+Map+Set (N={n})"),
            lookup_stats,
            "3xN lookups",
        );

        let mut_stats = bench_latency(3, 20, || {
            black_box(
                VmRuntime::call_named(&mut app.world, id, "Store::mutate_all", &[Val::i32(n)])
                    .unwrap(),
            );
        });
        print_row(
            &format!("mutate ModelMap items (N={n})"),
            mut_stats,
            "N handle bumps",
        );

        // Persistence save latency & byte size
        let save_stats = bench_latency(2, 15, || {
            VmRuntime::call_named(&mut app.world, id, "Store::mutate_all", &[Val::i32(1)]).unwrap();
            app.step();
            app.persistence().save_all().expect("save");
        });
        let saved_len = store
            .read("bench/collections")
            .unwrap()
            .map_or(0, |b| b.len());
        print_row(
            &format!("persist save archive (N={n})"),
            save_stats,
            &format!("archive={saved_len}B"),
        );

        // Churn leak check: 20 fill + clear cycles
        VmRuntime::call_named(&mut app.world, id, "Store::fill_all", &[Val::i32(n)]).unwrap();
        VmRuntime::call_named(&mut app.world, id, "Store::clear_all", &[]).unwrap();
        let (_, churn) = measure_allocs(|| {
            for _ in 0..20 {
                VmRuntime::call_named(&mut app.world, id, "Store::fill_all", &[Val::i32(n)])
                    .unwrap();
                VmRuntime::call_named(&mut app.world, id, "Store::clear_all", &[]).unwrap();
            }
        });
        println!(
            "  {:<38} | churn 20x(fill+clear N={n}): net_live_allocs={:+} net_live_bytes={:+}B",
            format!("leak_check collections (N={n})"),
            churn.live_allocs,
            churn.live_bytes
        );
    }
}

fn bench_5_signal_and_cow() {
    print_header("5. Type-Erased Generic Signal<T> & Cow<'static, [T]> Hot Path");
    let out = Compiler::new()
        .with_module_name("sigcow")
        .compile_str(SRC_SIGNAL_COW)
        .expect("compile sigcow");
    let mut app = App::headless(64, 64);
    let limits = VmLimits {
        fuel_per_callback: 5_000_000,
        ..Default::default()
    };
    app.world
        .insert_resource(VmRuntime::new().with_vm_limits(limits));
    let module = Module::from_mrvm(out.mrvm_bytes).expect("module");
    let id = app.load_module(&module).expect("load").id();

    let cow_b = bench_latency(30, 1000, || {
        black_box(
            VmRuntime::call_named(&mut app.world, id, "cow_borrowed_sum", &[Val::i32(3)]).unwrap(),
        );
    });
    let (_, cow_b_allocs) = measure_allocs(|| {
        VmRuntime::call_named(&mut app.world, id, "cow_borrowed_sum", &[Val::i32(3)]).unwrap()
    });
    print_row(
        "Cow::Borrowed([i32; 64]) sum",
        cow_b,
        &format!(
            "{} allocs ({}B) live={:+}",
            cow_b_allocs.allocs, cow_b_allocs.bytes, cow_b_allocs.live_allocs
        ),
    );

    let cow_o = bench_latency(20, 500, || {
        black_box(
            VmRuntime::call_named(&mut app.world, id, "cow_owned_sum", &[Val::i32(64)]).unwrap(),
        );
    });
    let (_, cow_o_allocs) = measure_allocs(|| {
        VmRuntime::call_named(&mut app.world, id, "cow_owned_sum", &[Val::i32(64)]).unwrap()
    });
    print_row(
        "Cow::Owned(Vec 64) build+sum",
        cow_o,
        &format!(
            "{} allocs ({}B) live={:+}",
            cow_o_allocs.allocs, cow_o_allocs.bytes, cow_o_allocs.live_allocs
        ),
    );

    let sig_stats = bench_latency(10, 100, || {
        black_box(
            VmRuntime::call_named(&mut app.world, id, "generic_signal_burst", &[Val::i32(200)])
                .unwrap(),
        );
    });
    let (_, sig_allocs) = measure_allocs(|| {
        VmRuntime::call_named(&mut app.world, id, "generic_signal_burst", &[Val::i32(200)]).unwrap()
    });
    print_row(
        "Signal<Gauge> 200x (set+get)",
        sig_stats,
        &format!(
            "{} allocs ({}B) net_live={:+} ({:+}B)",
            sig_allocs.allocs, sig_allocs.bytes, sig_allocs.live_allocs, sig_allocs.live_bytes
        ),
    );
}

fn bench_6_ecs_and_custom_view() {
    print_header("6. ECS 200-Entity Query + commands.set::<prop::P> & 64-Widget Local #[view]");
    let out = Compiler::new()
        .with_module_name("ecsview")
        .compile_str(SRC_ECS_AND_VIEW)
        .expect("compile ecsview");
    let module = Module::from_mrvm(out.mrvm_bytes).expect("module");

    // 6a. 200-entity ECS query + commands.set::<prop::Left>
    let mut app = App::headless(320, 240);
    let limits = VmLimits {
        fuel_per_callback: 5_000_000,
        ..Default::default()
    };
    app.world
        .insert_resource(VmRuntime::new().with_vm_limits(limits));
    let handle = app.load_module(&module).expect("load");
    let root = app.spawn_root().id();
    app.compose(root, handle.mount("ecs_scene"));
    app.add_system(handle.system("move_200").expect("system"));
    app.step();

    let ecs_stats = bench_latency(20, 200, || {
        app.step();
    });
    let (_, ecs_allocs) = measure_allocs(|| {
        app.step();
    });
    print_row(
        "200 entities query+commands.set [vm]",
        ecs_stats,
        &format!("{} allocs ({}B)/step", ecs_allocs.allocs, ecs_allocs.bytes),
    );

    // 6b. 64-widget custom #[view] paint: Native vs VM
    let mut nat_app = App::headless(256, 64);
    nat_app.with_widget(native_view_bench::tile_render::view());
    let nat_root = nat_app.spawn_root().id();
    nat_app.compose(nat_root, native_view_bench::grid64());
    nat_app.step();
    let nat_view = bench_latency(20, 200, || {
        nat_app.world.mark_subtree_dirty(nat_root);
        nat_app.step();
    });
    let (_, nat_v_allocs) = measure_allocs(|| {
        nat_app.world.mark_subtree_dirty(nat_root);
        nat_app.step();
    });

    let mut vm_app = App::headless(256, 64);
    let limits = VmLimits {
        fuel_per_callback: 5_000_000,
        ..Default::default()
    };
    vm_app
        .world
        .insert_resource(VmRuntime::new().with_vm_limits(limits));
    let vhandle = vm_app.load_module(&module).expect("load");
    let vroot = vm_app.spawn_root().id();
    vm_app.compose(vroot, vhandle.mount("grid64"));
    vm_app.step();
    let vm_view = bench_latency(20, 200, || {
        vm_app.world.mark_subtree_dirty(vroot);
        vm_app.step();
    });
    let (_, vm_v_allocs) = measure_allocs(|| {
        vm_app.world.mark_subtree_dirty(vroot);
        vm_app.step();
    });

    print_row(
        "64x local #[view] FillPath [native]",
        nat_view,
        &format!(
            "{} allocs ({}B)/frame",
            nat_v_allocs.allocs, nat_v_allocs.bytes
        ),
    );
    print_row(
        "64x local #[view] FillPath [vm]",
        vm_view,
        &format!(
            "{:.2}x vs native | {} allocs ({}B)/frame",
            vm_view.avg_ns / nat_view.avg_ns.max(1.0),
            vm_v_allocs.allocs,
            vm_v_allocs.bytes
        ),
    );
}

fn bench_7_native_compose_and_put_ref() {
    print_header("7. Described Native #[compose(export)] prop!(T) & NativeAbi::put_ref");
    let out = Compiler::new()
        .with_module_name("extbench")
        .with_api(bench_ext::BenchExt::description())
        .compile_str(SRC_EXT_AND_REF)
        .expect("compile extbench");
    let module = Module::from_mrvm(out.mrvm_bytes).expect("module");

    let mut app = App::headless(200, 80);
    app.add_plugin(ModuleResourcesPlugin::new().with_native_api::<bench_ext::BenchExt>());
    app.world
        .insert_resource(PathStore::new(16).expect("path store"));
    let handle = app.load_module(&module).expect("load");
    let id = handle.id();
    let root = app.spawn_root().id();
    app.compose(root, handle.mount("panel"));
    app.add_system(handle.system("probe_paths").expect("probe_paths"));
    app.step();

    let prop_stats = bench_latency(20, 400, || {
        VmRuntime::call_named(&mut app.world, id, "ExtState::step", &[Val::i32(1)]).unwrap();
        app.step();
    });
    let (_, prop_allocs) = measure_allocs(|| {
        VmRuntime::call_named(&mut app.world, id, "ExtState::step", &[Val::i32(1)]).unwrap();
        app.step();
    });
    print_row(
        "native compose prop!(i32) + put_ref",
        prop_stats,
        &format!(
            "{} allocs ({}B)/step net_live={:+}",
            prop_allocs.allocs, prop_allocs.bytes, prop_allocs.live_allocs
        ),
    );
}

fn bench_8_hot_reload_churn() {
    print_header("8. Atomic Hot-Reload Churn Stress (200 Consecutive v1 <-> v2 Reloads)");
    let cc = Compiler::new().with_module_name("hot");
    let v1_bytes = cc.compile_str(SRC_RELOAD_V1).expect("v1").mrvm_bytes;
    let v2_bytes = cc.compile_str(SRC_RELOAD_V2).expect("v2").mrvm_bytes;
    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };
    let mod_v1 = Module::from_mrvm_with(v1_bytes, &limits).expect("mod_v1");
    let mod_v2 = Module::from_mrvm_with(v2_bytes, &limits).expect("mod_v2");

    let mut app = App::headless(240, 80);
    let handle = app.load_module(&mod_v1).expect("load v1");
    let id = handle.id();
    let root = app.spawn_root().id();
    app.compose(root, handle.mount("panel"));
    app.step();

    // Warmup 20 reloads to establish steady-state allocator arenas/caches.
    for i in 0..20 {
        VmRuntime::call_named(&mut app.world, id, "ReloadState::bump", &[]).unwrap();
        let next = if i % 2 == 0 { &mod_v2 } else { &mod_v1 };
        app.reload_module(&handle, next).expect("warmup reload");
        app.step();
    }

    let mut toggle = false;
    let (stats, churn) = measure_allocs(|| {
        bench_latency(0, 180, || {
            VmRuntime::call_named(&mut app.world, id, "ReloadState::bump", &[]).unwrap();
            let next = if toggle { &mod_v1 } else { &mod_v2 };
            toggle = !toggle;
            app.reload_module(&handle, next).expect("reload");
            app.step();
        })
    });
    let per_reload_live_allocs = churn.live_allocs as f64 / 180.0;
    let per_reload_live_bytes = churn.live_bytes as f64 / 180.0;
    print_row(
        "atomic hot-reload + step (180x)",
        stats,
        &format!(
            "net_live={:+} ({:+}B) [{:+.2} allocs, {:+.1}B / reload]",
            churn.live_allocs, churn.live_bytes, per_reload_live_allocs, per_reload_live_bytes
        ),
    );
}

fn bench_9_adversarial_traps() {
    print_header("9. Adversarial Trap Stress (Fuel Exhaustion, OOB Slice, Heap Budget)");
    let out = Compiler::new()
        .with_module_name("traps")
        .compile_str(SRC_ADVERSARIAL_TRAPS)
        .expect("compile traps");
    let module = Module::from_mrvm(out.mrvm_bytes).expect("module");

    let mut app = App::headless(64, 64);
    let limits = VmLimits {
        fuel_per_callback: 10_000,
        heap_bytes: 4096,
        ..Default::default()
    };
    app.world
        .insert_resource(VmRuntime::new().with_vm_limits(limits));
    let id = app.load_module(&module).expect("load").id();

    // Warm up each trap path outside measure_allocs so one-time runtime
    // high-water buffer allocations (vstack, call_stack, heap Vec) are
    // separated from per-trap leak detection over 500 steady-state traps.
    for _ in 0..50 {
        let err = VmRuntime::call_named(&mut app.world, id, "spin_forever", &[]).unwrap_err();
        assert!(matches!(err, VmError::OutOfFuel), "got {err:?}");
    }
    let (fuel_stats, fuel_allocs) = measure_allocs(|| {
        bench_latency(0, 500, || {
            let err = VmRuntime::call_named(&mut app.world, id, "spin_forever", &[]).unwrap_err();
            assert!(matches!(err, VmError::OutOfFuel), "got {err:?}");
        })
    });
    print_row(
        "trap: OutOfFuel (10k fuel, 500x)",
        fuel_stats,
        &format!(
            "net_live={:+} ({:+}B)",
            fuel_allocs.live_allocs, fuel_allocs.live_bytes
        ),
    );

    for _ in 0..50 {
        let err =
            VmRuntime::call_named(&mut app.world, id, "oob_read", &[Val::u32(99)]).unwrap_err();
        assert!(
            matches!(
                err,
                VmError::Trap(ref info) if matches!(info.code, TrapCode::OutOfBounds { .. })
            ),
            "got {err:?}"
        );
    }
    let (oob_stats, oob_allocs) = measure_allocs(|| {
        bench_latency(0, 500, || {
            let err =
                VmRuntime::call_named(&mut app.world, id, "oob_read", &[Val::u32(99)]).unwrap_err();
            assert!(
                matches!(
                    err,
                    VmError::Trap(ref info) if matches!(info.code, TrapCode::OutOfBounds { .. })
                ),
                "got {err:?}"
            );
        })
    });
    print_row(
        "trap: OutOfBounds (500x)",
        oob_stats,
        &format!(
            "net_live={:+} ({:+}B)",
            oob_allocs.live_allocs, oob_allocs.live_bytes
        ),
    );

    for _ in 0..50 {
        let err = VmRuntime::call_named(&mut app.world, id, "blow_heap", &[Val::u32(100_000)])
            .unwrap_err();
        assert!(
            matches!(
                err,
                VmError::Trap(ref info) if matches!(info.code, TrapCode::HeapBudget)
            ),
            "got {err:?}"
        );
    }
    let (heap_stats, heap_allocs) = measure_allocs(|| {
        bench_latency(0, 500, || {
            let err = VmRuntime::call_named(&mut app.world, id, "blow_heap", &[Val::u32(100_000)])
                .unwrap_err();
            assert!(
                matches!(
                    err,
                    VmError::Trap(ref info) if matches!(info.code, TrapCode::HeapBudget)
                ),
                "got {err:?}"
            );
        })
    });
    print_row(
        "trap: HeapBudget (4KB cap, 500x)",
        heap_stats,
        &format!(
            "net_live={:+} ({:+}B)",
            heap_allocs.live_allocs, heap_allocs.live_bytes
        ),
    );
}

fn main() {
    let mut json_out: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--json" {
            json_out = Some(args.next().expect("--json requires an output path"));
        } else if let Some(path) = arg.strip_prefix("--json=") {
            json_out = Some(path.to_string());
        } else {
            panic!("unknown argument `{arg}` (expected `--json <path>`)");
        }
    }

    println!("mirui dynamic-language multi-aspect benchmark & stress suite");
    println!(
        "profile: {}",
        if cfg!(debug_assertions) {
            "debug (use --release for realistic numbers!)"
        } else {
            "release"
        }
    );
    bench_1_compile_and_verify();
    bench_2_compute_native_vs_vm();
    bench_3_reactive_hud_frame();
    bench_4_collections_and_persistence();
    bench_5_signal_and_cow();
    bench_6_ecs_and_custom_view();
    bench_7_native_compose_and_put_ref();
    bench_8_hot_reload_churn();
    bench_9_adversarial_traps();

    if let Some(path) = json_out {
        let sections = report_sink().lock().expect("lock report sink");
        let export = VmBenchExport {
            schema_version: 1,
            kind: "mirvm-host",
            profile_id: "mirvm-host",
            mirui_version: env!("CARGO_PKG_VERSION"),
            build_profile: if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            },
            host_os: std::env::consts::OS,
            host_arch: std::env::consts::ARCH,
            sections: sections
                .iter()
                .map(|s| VmSectionRecord {
                    id: s.id.clone(),
                    title: s.title.clone(),
                    rows: s
                        .rows
                        .iter()
                        .map(|r| VmRowRecord {
                            name: r.name.clone(),
                            avg_ns: r.avg_ns,
                            p50_ns: r.p50_ns,
                            p95_ns: r.p95_ns,
                            p99_ns: r.p99_ns,
                            ops_per_sec: r.ops_per_sec,
                            notes: r.notes.clone(),
                        })
                        .collect(),
                })
                .collect(),
        };
        if let Some(parent) = std::path::Path::new(&path).parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).expect("create json output directory");
        }
        let body = serde_json::to_string_pretty(&export).expect("serialize vm bench json");
        std::fs::write(&path, format!("{body}\n")).expect("write vm bench json");
        println!("\nWrote JSON report to {path}");
    }
    println!("\nALL 9 BENCHMARK & STRESS SUITES COMPLETED SUCCESSFULLY.");
}
