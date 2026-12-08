//! End-to-end native-vs-VM parity tests for `Cow<'static, [T]>` in `miril` + `mircc`:
//! `Cow::Borrowed(&[...])`, `Cow::Owned(vec)`, passing to and returning from
//! described native APIs, `.as_ref()`, deref coercion, indexing, slicing,
//! iteration, cloning, pattern matching, `const` `Cow`, and zero heap leaks.

use std::path::Path as FilePath;
use std::rc::Rc;

use mircc::frontend::{self, Input};
use mirui::api::NativeApi;
use mirui::app::App;
use mirvm::format::ModuleBuilder;
use mirvm::runtime::{FnId, VmRuntime};
use mirvm::val::Val;

mod ext_cow {
    use std::borrow::Cow;

    use mirui::types::Fixed;

    pub static NATIVE: [Fixed; 2] = [Fixed::ONE, Fixed::HALF];

    /// Length and whether `c` arrived borrowed.
    #[mirui::native(namespace = "ext_cow", path = "")]
    pub fn cow_len(c: Cow<'static, [Fixed]>) -> (u32, bool) {
        (c.len() as u32, matches!(c, Cow::Borrowed(_)))
    }

    /// Sum of elements in `c` (scaled by 2, as integer).
    #[mirui::native(namespace = "ext_cow", path = "")]
    pub fn cow_sum2(c: Cow<'static, [Fixed]>) -> i32 {
        c.iter().map(|v| (*v * 2).to_int()).sum()
    }

    /// Echo `c` unchanged.
    #[mirui::native(namespace = "ext_cow", path = "")]
    pub fn cow_echo(c: Cow<'static, [Fixed]>) -> Cow<'static, [Fixed]> {
        c
    }

    /// Return a native `'static` borrowed slice.
    #[mirui::native(namespace = "ext_cow", path = "")]
    pub fn cow_native() -> Cow<'static, [Fixed]> {
        Cow::Borrowed(&NATIVE)
    }

    /// Return an owned `Cow::Owned` built on the native side.
    #[mirui::native(namespace = "ext_cow", path = "")]
    pub fn cow_owned(a: Fixed, b: Fixed) -> Cow<'static, [Fixed]> {
        Cow::Owned(vec![a, b])
    }

    mirui::native_manifest! {
        pub ExtCow;
        namespace = "ext_cow";
        version = 1;
        fns: [cow_len, cow_sum2, cow_echo, cow_native, cow_owned];
    }
}

use ext_cow::ExtCow;

mod native_ref {
    use std::borrow::Cow;

    use mirui::types::Fixed;

    use super::ext_cow::{cow_echo, cow_len, cow_native, cow_owned, cow_sum2};

    const TABLE: &[Fixed] = &[Fixed::from_int(1), Fixed::from_int(2), Fixed::from_int(3)];
    const CONST_COW: Cow<'static, [Fixed]> =
        Cow::Borrowed(&[Fixed::from_int(10), Fixed::from_int(20)]);

    fn sum_slice(s: &[Fixed]) -> i32 {
        let mut total = 0;
        for v in s.iter() {
            total += (*v * 2).to_int();
        }
        total
    }

    pub fn borrowed_literal() -> (u32, bool) {
        cow_len(Cow::Borrowed(
            const { &[Fixed::from_int(1), Fixed::from_int(2), Fixed::from_int(3)] },
        ))
    }

    pub fn borrowed_const_slice() -> (u32, bool) {
        cow_len(Cow::Borrowed(TABLE))
    }

    pub fn borrowed_const_cow() -> (u32, bool) {
        cow_len(CONST_COW)
    }

    pub fn owned_vec() -> (u32, bool) {
        let mut v = Vec::new();
        v.push(Fixed::from_int(4));
        v.push(Fixed::from_int(5));
        cow_len(Cow::Owned(v))
    }

    pub fn echo_borrowed_roundtrip() -> i32 {
        let c = cow_echo(Cow::Borrowed(TABLE));
        let is_borrowed = match &c {
            Cow::Borrowed(_) => 1000,
            Cow::Owned(_) => 0,
        };
        let by_as_ref = sum_slice(c.as_ref());
        let by_deref = sum_slice(&c);
        let by_index = (c[0] * 2).to_int() + (c[2] * 2).to_int();
        let by_sub = sum_slice(&c[1..]);
        let mut by_iter = 0;
        for x in c.iter() {
            by_iter += (*x * 2).to_int();
        }
        is_borrowed + by_as_ref + by_deref + by_index + by_sub + by_iter
    }

    pub fn native_borrowed_reads() -> i32 {
        let c = cow_native();
        let cloned = c.clone();
        let by_as_ref = sum_slice(c.as_ref());
        let by_deref = sum_slice(&cloned);
        let by_host = cow_sum2(cloned);
        let owned = c.into_owned();
        by_as_ref + by_deref + by_host + owned.len() as i32
    }

    pub fn native_owned_reads() -> i32 {
        let c = cow_owned(Fixed::from_int(3), Fixed::from_int(7));
        let tail = sum_slice(&c[1..]);
        let full = sum_slice(c.as_ref());
        let def: Cow<'static, [Fixed]> = Cow::default();
        let (dlen, dbor) = cow_len(def);
        full + tail + dlen as i32 + if dbor { 100 } else { 0 }
    }

    pub fn native_echo_sum() -> i32 {
        cow_sum2(cow_echo(cow_native()))
    }
}

const SOURCE: &str = r#"
    use std::borrow::Cow;
    use ext_cow::{cow_echo, cow_len, cow_native, cow_owned, cow_sum2};
    use mirui::types::Fixed;

    const TABLE: &[Fixed] = &[Fixed::from_int(1), Fixed::from_int(2), Fixed::from_int(3)];
    const CONST_COW: Cow<'static, [Fixed]> =
        Cow::Borrowed(&[Fixed::from_int(10), Fixed::from_int(20)]);

    fn sum_slice(s: &[Fixed]) -> i32 {
        let mut total = 0;
        for v in s.iter() {
            total += (*v * 2).to_int();
        }
        total
    }

    fn borrowed_literal() -> (u32, bool) {
        cow_len(Cow::Borrowed(&[
            Fixed::from_int(1),
            Fixed::from_int(2),
            Fixed::from_int(3),
        ]))
    }

    fn borrowed_const_slice() -> (u32, bool) {
        cow_len(Cow::Borrowed(TABLE))
    }

    fn borrowed_const_cow() -> (u32, bool) {
        cow_len(CONST_COW)
    }

    fn owned_vec() -> (u32, bool) {
        let mut v = Vec::new();
        v.push(Fixed::from_int(4));
        v.push(Fixed::from_int(5));
        cow_len(Cow::Owned(v))
    }

    fn echo_borrowed_roundtrip() -> i32 {
        let c = cow_echo(Cow::Borrowed(TABLE));
        let is_borrowed = match &c {
            Cow::Borrowed(_) => 1000,
            Cow::Owned(_) => 0,
        };
        let by_as_ref = sum_slice(c.as_ref());
        let by_deref = sum_slice(&c);
        let by_index = (c[0] * 2).to_int() + (c[2] * 2).to_int();
        let by_sub = sum_slice(&c[1..]);
        let mut by_iter = 0;
        for x in c.iter() {
            by_iter += (*x * 2).to_int();
        }
        is_borrowed + by_as_ref + by_deref + by_index + by_sub + by_iter
    }

    fn native_borrowed_reads() -> i32 {
        let c = cow_native();
        let cloned = c.clone();
        let by_as_ref = sum_slice(c.as_ref());
        let by_deref = sum_slice(&cloned);
        let by_host = cow_sum2(cloned);
        let owned = c.into_owned();
        by_as_ref + by_deref + by_host + owned.len() as i32
    }

    fn native_owned_reads() -> i32 {
        let c = cow_owned(Fixed::from_int(3), Fixed::from_int(7));
        let tail = sum_slice(&c[1..]);
        let full = sum_slice(c.as_ref());
        let def: Cow<'static, [Fixed]> = Cow::default();
        let (dlen, dbor) = cow_len(def);
        full + tail + dlen as i32 + if dbor { 100 } else { 0 }
    }

    fn native_echo_sum() -> i32 {
        cow_sum2(cow_echo(cow_native()))
    }
"#;

fn compile(names: &[&str]) -> (Vec<u8>, Vec<u16>) {
    let path = FilePath::new(env!("CARGO_MANIFEST_DIR")).join("tests/typed_cow_slices_input.rs");
    let apis = frontend::catalog_apis(&[ExtCow::description()]);
    let program = frontend::program(
        &Input::Text {
            path: &path,
            text: SOURCE,
        },
        &apis,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let module = frontend::codegen(&program, &apis).unwrap_or_else(|e| panic!("{e}"));
    let fns = names
        .iter()
        .map(|name| {
            module
                .functions
                .iter()
                .position(|f| f.name == *name || f.name.ends_with(&format!("::{name}")))
                .unwrap_or_else(|| panic!("{name}")) as u16
        })
        .collect();
    let mut builder = ModuleBuilder::new().with_module_name("cows");
    module.emit_into(&mut builder, 0).unwrap();
    (builder.encode(), fns)
}

fn call_tuple(world: &mut mirui::ecs::World, id: mirvm::ModuleId, fn_idx: u16) -> (u32, bool) {
    let mut out = [Val::UNIT; 2];
    VmRuntime::call_slots(world, id, FnId(fn_idx), &[], &mut out).unwrap();
    (out[0].as_u32().unwrap(), out[1].as_bool().unwrap())
}

fn call_i32(world: &mut mirui::ecs::World, id: mirvm::ModuleId, fn_idx: u16) -> i32 {
    let mut out = [Val::UNIT];
    VmRuntime::call_slots(world, id, FnId(fn_idx), &[], &mut out).unwrap();
    out[0].as_i32().unwrap()
}

#[test]
fn cow_slices_native_vs_vm_parity() {
    let (bytes, fns) = compile(&[
        "borrowed_literal",
        "borrowed_const_slice",
        "borrowed_const_cow",
        "owned_vec",
        "echo_borrowed_roundtrip",
        "native_borrowed_reads",
        "native_owned_reads",
        "native_echo_sum",
    ]);
    let mut app = App::headless(16, 16);
    app.world
        .insert_resource(VmRuntime::new().with_native_api::<ExtCow>().unwrap());
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(bytes)).unwrap();
    let world = &mut app.world;

    assert_eq!(
        call_tuple(world, id, fns[0]),
        native_ref::borrowed_literal()
    );
    assert_eq!(
        call_tuple(world, id, fns[1]),
        native_ref::borrowed_const_slice()
    );
    assert_eq!(
        call_tuple(world, id, fns[2]),
        native_ref::borrowed_const_cow()
    );
    assert_eq!(call_tuple(world, id, fns[3]), native_ref::owned_vec());
    assert_eq!(
        call_i32(world, id, fns[4]),
        native_ref::echo_borrowed_roundtrip()
    );
    assert_eq!(
        call_i32(world, id, fns[5]),
        native_ref::native_borrowed_reads()
    );
    assert_eq!(
        call_i32(world, id, fns[6]),
        native_ref::native_owned_reads()
    );

    // Repeated calls returning native borrowed slices do not leak VM heap.
    let expected = native_ref::native_echo_sum();
    assert_eq!(call_i32(world, id, fns[7]), expected);
    let used = world.resource::<VmRuntime>().unwrap().heap_bytes_used(id);
    for _ in 0..8 {
        assert_eq!(call_i32(world, id, fns[7]), expected);
    }
    assert_eq!(
        world.resource::<VmRuntime>().unwrap().heap_bytes_used(id),
        used,
        "each Cow::Owned vector is freed with its frame"
    );
}
