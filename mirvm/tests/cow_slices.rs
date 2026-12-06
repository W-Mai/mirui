#![cfg(feature = "std")]
//! `Cow<'static, [T]>` across the native boundary: `Borrowed` of a slice
//! constant crosses as its kept static copy, `Owned` as a vector of the
//! module; a `Borrowed` result crosses back as the constant it came from,
//! and one that came from no constant of the module as a new vector.

use std::rc::Rc;

use mirui::api::NativeApi;
use mirui::app::App;
use mirui::types::Fixed;
use mirvm::format::{FunctionFlags, FunctionSlots, Inst, ModuleBuilder, Op};
use mirvm::runtime::{FnId, VmRuntime};
use mirvm::val::{RefRegion, Val};

mod ext {
    use std::borrow::Cow;

    use mirui::types::Fixed;

    /// A table native code owns.
    pub static NATIVE: [Fixed; 2] = [Fixed::ONE, Fixed::HALF];

    /// How many elements `c` holds, and whether it borrows them.
    #[mirui::native(namespace = "cowtest", path = "")]
    pub fn cow_len(c: Cow<'static, [Fixed]>) -> (u32, bool) {
        (c.len() as u32, matches!(c, Cow::Borrowed(_)))
    }

    /// `c` itself.
    #[mirui::native(namespace = "cowtest", path = "")]
    pub fn cow_echo(c: Cow<'static, [Fixed]>) -> Cow<'static, [Fixed]> {
        c
    }

    /// The native table, borrowed.
    #[mirui::native(namespace = "cowtest", path = "")]
    pub fn cow_native() -> Cow<'static, [Fixed]> {
        Cow::Borrowed(&NATIVE)
    }

    mirui::native_manifest! {
        pub CowTest;
        namespace = "cowtest";
        version = 1;
        fns: [cow_len, cow_echo, cow_native];
    }
}

const fn slots(param_slots: u16, ret_slots: u16, max_stack: u16) -> FunctionSlots {
    FunctionSlots {
        param_slots,
        ret_slots,
        local_slots: param_slots,
        max_stack,
    }
}

struct Fns {
    borrowed_len: u16,
    echo: u16,
    owned_len: u16,
    native_echo: u16,
}

fn module() -> (Vec<u8>, u16, Fns) {
    let mut b = ModuleBuilder::new();
    let dep = b.add_native_dependency("cowtest", 1, ext::CowTest::description().fingerprint);
    let len = b.add_native_import(dep, 0, 3, 2);
    let echo = b.add_native_import(dep, 1, 3, 3);
    let native = b.add_native_import(dep, 2, 0, 3);
    let table = b.add_const_data(&[
        Val::fixed(Fixed::from_int(1)),
        Val::fixed(Fixed::from_int(2)),
        Val::fixed(Fixed::from_int(3)),
    ]);
    let borrowed = [
        Inst::new(Op::PushSmallI32, 0, 0),
        Inst::new(Op::ConstRef, 0, table),
        Inst::new(Op::PushSmallI32, 0, 3),
    ];
    let scoped = FunctionFlags::SCOPED_STRINGS;
    let mut body = |name: &str, ret: u16, tail: &[Inst], prefix: &[Inst]| {
        let mut code = prefix.to_vec();
        code.extend_from_slice(tail);
        code.push(Inst::op(Op::Ret));
        b.add_function_slots(name, scoped, slots(0, ret, 4), code)
    };
    let fns = Fns {
        borrowed_len: body(
            "borrowed_len",
            2,
            &[Inst::new(Op::NativeCall, 0, len)],
            &borrowed,
        ),
        echo: body("echo", 3, &[Inst::new(Op::NativeCall, 0, echo)], &borrowed),
        owned_len: body(
            "owned_len",
            2,
            &[
                Inst::new(Op::NativeCall, 0, native),
                Inst::new(Op::NativeCall, 0, len),
            ],
            &[],
        ),
        native_echo: body(
            "native_echo",
            2,
            &[
                Inst::new(Op::NativeCall, 0, native),
                Inst::new(Op::NativeCall, 0, echo),
                Inst::new(Op::NativeCall, 0, len),
            ],
            &[],
        ),
    };
    (b.encode(), table, fns)
}

#[test]
fn cow_slices_cross_borrowed_and_owned() {
    let (bytes, table, fns) = module();
    let mut app = App::headless(16, 16);
    app.world
        .insert_resource(VmRuntime::new().with_native_api::<ext::CowTest>().unwrap());
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(bytes)).unwrap();
    let world = &mut app.world;
    let mut two = [Val::UNIT; 2];
    let mut three = [Val::UNIT; 3];

    // A constant crosses borrowed.
    VmRuntime::call_slots(world, id, FnId(fns.borrowed_len), &[], &mut two).unwrap();
    assert_eq!(two, [Val::u32(3), Val::bool(true)]);

    // Back out, it is the same constant again.
    VmRuntime::call_slots(world, id, FnId(fns.echo), &[], &mut three).unwrap();
    assert_eq!(three[0].as_u32(), Ok(0));
    assert_eq!(
        three[1].as_reference(),
        Some((RefRegion::Const, 0, u32::from(table)))
    );
    assert_eq!(three[2].as_u32(), Ok(3));

    // A borrowed table of native code is no constant of the module: it
    // comes in as a vector, and crosses again owned.
    let heap =
        |world: &mut mirui::ecs::World| world.resource::<VmRuntime>().unwrap().heap_bytes_used(id);
    VmRuntime::call_slots(world, id, FnId(fns.owned_len), &[], &mut two).unwrap();
    assert_eq!(two, [Val::u32(2), Val::bool(false)]);
    VmRuntime::call_slots(world, id, FnId(fns.native_echo), &[], &mut two).unwrap();
    assert_eq!(two, [Val::u32(2), Val::bool(false)]);
    let used = heap(world);
    for _ in 0..8 {
        VmRuntime::call_slots(world, id, FnId(fns.native_echo), &[], &mut two).unwrap();
    }
    assert_eq!(heap(world), used, "each vector is freed with its frame");
}
