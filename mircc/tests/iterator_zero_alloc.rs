//! Steady-state zero-allocation and native-vs-VM parity verification for
//! typed iterator chains (`zip`, `chain`, `flatten`, `rev`, `skip`, `take`,
//! `filter`, `map`, `enumerate`, `fold`, and returned `impl Iterator`).

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::path::Path;
use std::rc::Rc;

use mircc::new_pipeline::{self, Input};
use mirui::app::App;
use mirvm::format::ModuleBuilder;
use mirvm::runtime::{FnId, VmRuntime};
use mirvm::val::Val;

struct CountingAlloc;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.with(Cell::get) {
            ALLOCS.with(|n| n.set(n.get() + 1));
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

fn allocations<R>(f: impl FnOnce() -> R) -> (R, usize) {
    ALLOCS.with(|n| n.set(0));
    COUNTING.with(|c| c.set(true));
    let res = f();
    COUNTING.with(|c| c.set(false));
    (res, ALLOCS.with(Cell::get))
}

const SOURCE: &str = r#"
fn odds(xs: &[i32]) -> impl Iterator<Item = i32> + '_ {
    xs.iter().copied().filter(|x| *x % 2 != 0)
}

fn scaled_pairs(xs: &[i32], k: i32) -> impl Iterator<Item = i32> + '_ {
    xs.iter().copied().map(move |x| x * k)
}

pub fn steady_iter(seed: i32) -> i32 {
    let a = [seed, seed + 1, seed + 2, seed + 3, seed + 4, seed + 5];
    let b = [10, 20, 30, 40];

    // zip with adapters on both sides
    let mut zipped = 0;
    for (x, y) in a.iter().skip(1).zip(b.iter().rev().take(3)) {
        zipped += *x * *y;
    }

    // chain across slice, range, and Option
    let extra = if seed % 2 == 0 { Some(7) } else { None };
    let chained: i32 = a
        .iter()
        .copied()
        .take(2)
        .chain(1..4)
        .chain(extra.into_iter())
        .sum();

    // flatten over Option and nested Option
    let opts = [Some(seed), None, Some(seed + 2), Some(seed + 4)];
    let flat_sum: i32 = opts.iter().copied().flatten().filter(|x| *x > 0).sum();
    let nested = [Some(Some(1)), Some(None), None, Some(Some(2))];
    let deep_sum: i32 = nested.into_iter().flatten().flatten().sum();

    // impl Iterator returned from helpers, composed with map/zip/fold/for
    let via_impl: i32 = odds(&a).map(|x| x * 2).fold(0, |acc, x| acc + x);
    let mut via_zip = 0;
    for (p, q) in odds(&a).zip(scaled_pairs(&b, 3)) {
        via_zip += p + q;
    }

    // enumerate + position + any/all
    let pos = a.iter().position(|x| *x == seed + 3).unwrap_or(99) as i32;
    let flag = if a.iter().any(|x| *x > seed + 4) && b.iter().all(|x| *x >= 10) {
        1
    } else {
        0
    };

    zipped + chained + flat_sum + deep_sum + via_impl + via_zip + pos * 10 + flag
}
"#;

fn native_steady_iter(seed: i32) -> i32 {
    fn odds(xs: &[i32]) -> impl Iterator<Item = i32> + '_ {
        xs.iter().copied().filter(|x| *x % 2 != 0)
    }
    fn scaled_pairs(xs: &[i32], k: i32) -> impl Iterator<Item = i32> + '_ {
        xs.iter().copied().map(move |x| x * k)
    }
    let a = [seed, seed + 1, seed + 2, seed + 3, seed + 4, seed + 5];
    let b = [10, 20, 30, 40];
    let mut zipped = 0;
    for (x, y) in a.iter().skip(1).zip(b.iter().rev().take(3)) {
        zipped += *x * *y;
    }
    let extra = if seed % 2 == 0 { Some(7) } else { None };
    let chained: i32 = a.iter().copied().take(2).chain(1..4).chain(extra).sum();
    let opts = [Some(seed), None, Some(seed + 2), Some(seed + 4)];
    let flat_sum: i32 = opts.into_iter().flatten().filter(|x| *x > 0).sum();
    let nested = [Some(Some(1)), Some(None), None, Some(Some(2))];
    let deep_sum: i32 = nested.into_iter().flatten().flatten().sum();
    let via_impl: i32 = odds(&a).map(|x| x * 2).sum();
    let mut via_zip = 0;
    for (p, q) in odds(&a).zip(scaled_pairs(&b, 3)) {
        via_zip += p + q;
    }
    let pos = a.iter().position(|x| *x == seed + 3).unwrap_or(99) as i32;
    let flag = if a.iter().any(|x| *x > seed + 4) && b.iter().all(|x| *x >= 10) {
        1
    } else {
        0
    };
    zipped + chained + flat_sum + deep_sum + via_impl + via_zip + pos * 10 + flag
}

#[test]
fn iterator_chains_allocate_zero_in_steady_state_and_match_native() {
    let apis = new_pipeline::catalog_apis(&[]);
    let program = new_pipeline::program(
        &Input::Text {
            path: Path::new("iter.rs"),
            text: SOURCE,
        },
        &apis,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let module = new_pipeline::codegen(&program, &apis).expect("codegen");
    let fn_idx = module
        .functions
        .iter()
        .position(|f| f.name == "steady_iter")
        .expect("steady_iter") as u16;
    let mut builder = ModuleBuilder::new().with_module_name("iter_zero_alloc");
    module.emit_into(&mut builder, 0).expect("emit");

    let mut app = App::headless(16, 16);
    app.world.insert_resource(VmRuntime::new());
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(builder.encode())).expect("load");
    let mut out = [Val::UNIT];

    // Warm up and verify parity on even & odd seeds.
    for seed in [1, 2, 7, 12] {
        VmRuntime::call_slots(
            &mut app.world,
            id,
            FnId(fn_idx),
            &[Val::i32(seed)],
            &mut out,
        )
        .expect("call");
        assert_eq!(out[0].data as i32, native_steady_iter(seed), "seed {seed}");
    }

    // Steady state: 200 iterations must perform zero heap allocations.
    let (acc, allocs) = allocations(|| {
        let mut sum = 0i32;
        for seed in 0..200 {
            VmRuntime::call_slots(
                &mut app.world,
                id,
                FnId(fn_idx),
                &[Val::i32(seed)],
                &mut out,
            )
            .expect("call");
            sum = sum.wrapping_add(out[0].data as i32);
        }
        sum
    });
    let expected: i32 = (0..200)
        .map(native_steady_iter)
        .fold(0i32, i32::wrapping_add);
    assert_eq!(acc, expected);
    assert_eq!(
        allocs, 0,
        "steady-state iterator chains must perform 0 heap allocations, got {allocs}"
    );
}
