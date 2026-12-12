#![cfg(feature = "std")]
//! `mirx::scene::Paint` and its gradients cross the native boundary through
//! their mirrors: a gradient whose stops native code borrows comes in as a
//! vector of the module, crosses back unchanged, and is freed with the frame.

use std::rc::Rc;

use mirui::api::{ApiType, NativeApi, TyRef, TypeKind};
use mirui::app::App;
use mirvm::format::{FunctionFlags, FunctionSlots, Inst, ModuleBuilder, Op};
use mirvm::runtime::{FnId, VmRuntime};
use mirvm::val::Val;

mod ext {
    use std::borrow::Cow;

    use mirx::scene::{GradientStop, GradientUnits, LinearGradient, Paint, SpreadMode};
    use mirx::types::{Color, Fixed, Point, Transform};

    pub static STOPS: [GradientStop; 2] = [
        GradientStop {
            offset: Fixed::ZERO,
            color: Color::rgb(255, 0, 0),
        },
        GradientStop {
            offset: Fixed::ONE,
            color: Color::rgb(0, 0, 255),
        },
    ];

    pub fn gradient_value() -> Paint {
        Paint::LinearGradient(LinearGradient {
            start: Point::new(Fixed::ZERO, Fixed::ZERO),
            end: Point::new(Fixed::ONE, Fixed::ZERO),
            stops: Cow::Borrowed(&STOPS),
            spread: SpreadMode::Reflect,
            units: GradientUnits::ObjectBoundingBox,
            transform: Transform::IDENTITY,
        })
    }

    /// A linear gradient over a table native code owns.
    #[mirui::native(namespace = "painttest", path = "")]
    pub fn gradient() -> Paint {
        gradient_value()
    }

    /// A solid paint.
    #[mirui::native(namespace = "painttest", path = "")]
    pub fn solid(r: u8) -> Paint {
        Paint::Color(Color::rgb(r, 2, 3))
    }

    /// Whether `p` is the gradient [`gradient`] returns, compared by value;
    /// a solid paint gives its red channel.
    #[mirui::native(namespace = "painttest", path = "")]
    pub fn check(p: Paint) -> u32 {
        match p {
            Paint::Color(c) => u32::from(c.r),
            p => u32::from(p == gradient_value()) + 1000,
        }
    }

    mirui::native_manifest! {
        pub PaintTest;
        namespace = "painttest";
        version = 1;
        fns: [gradient, solid, check];
    }
}

const SLOTS: u16 = <mirx::scene::Paint as ApiType>::SLOTS as u16;

fn module() -> (Vec<u8>, u16, u16) {
    let mut b = ModuleBuilder::new();
    let dep = b.add_native_dependency("painttest", 1, ext::PaintTest::description().fingerprint);
    let gradient = b.add_native_import(dep, 0, 0, SLOTS);
    let solid = b.add_native_import(dep, 1, 1, SLOTS);
    let check = b.add_native_import(dep, 2, SLOTS, 1);
    let slots = FunctionSlots {
        param_slots: 0,
        ret_slots: 1,
        local_slots: 0,
        max_stack: SLOTS + 1,
    };
    let scoped = FunctionFlags::SCOPED_STRINGS;
    let gradient_fn = b.add_function_slots(
        "gradient",
        scoped,
        slots,
        vec![
            Inst::new(Op::NativeCall, 0, gradient),
            Inst::new(Op::NativeCall, 0, check),
            Inst::op(Op::Ret),
        ],
    );
    let solid_fn = b.add_function_slots(
        "solid",
        scoped,
        slots,
        vec![
            Inst::new(Op::PushSmallI32, 0, 7),
            Inst::new(Op::NativeCall, 0, solid),
            Inst::new(Op::NativeCall, 0, check),
            Inst::op(Op::Ret),
        ],
    );
    (b.encode(), gradient_fn, solid_fn)
}

#[test]
fn paints_cross_both_ways() {
    let (bytes, gradient, solid) = module();
    let mut app = App::headless(16, 16);
    app.world.insert_resource(
        VmRuntime::new()
            .with_native_api::<ext::PaintTest>()
            .unwrap(),
    );
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(bytes)).unwrap();
    let world = &mut app.world;
    let mut out = [Val::UNIT];

    VmRuntime::call_slots(world, id, FnId(solid), &[], &mut out).unwrap();
    assert_eq!(out[0].as_u32(), Ok(7));

    VmRuntime::call_slots(world, id, FnId(gradient), &[], &mut out).unwrap();
    assert_eq!(out[0].as_u32(), Ok(1001));
    let heap =
        |world: &mut mirui::ecs::World| world.resource::<VmRuntime>().unwrap().heap_bytes_used(id);
    let used = heap(world);
    for _ in 0..8 {
        VmRuntime::call_slots(world, id, FnId(gradient), &[], &mut out).unwrap();
        assert_eq!(out[0].as_u32(), Ok(1001));
    }
    assert_eq!(
        heap(world),
        used,
        "each stop vector is freed with its frame"
    );
}

#[test]
fn paint_and_gradients_are_described_in_the_mirx_namespace() {
    let desc = mirui::api::Mirx::description();
    let paint = desc.find_type("Paint").unwrap();
    let TypeKind::Enum { variants } = paint.kind else {
        panic!("Paint is an enum");
    };
    assert_eq!(
        variants.iter().map(|v| v.name).collect::<Vec<_>>(),
        ["Color", "LinearGradient", "RadialGradient"]
    );
    for name in ["LinearGradient", "RadialGradient"] {
        let ty = desc.find_type(name).unwrap();
        let TypeKind::Struct { fields, .. } = ty.kind else {
            panic!("{name} is a struct");
        };
        let stops = fields.iter().find(|f| f.name == "stops").unwrap();
        assert!(matches!(stops.ty, TyRef::Cow(_)), "{name}");
    }
}

#[test]
fn container_support_is_independent_of_the_mirx_script_namespace() {
    use mirui::api::{ApiCatalog, Mirx, SliceCatalog};
    use mirvm::{MirvmAppExt, Module, ModulePackage, VmError};

    let package = |b: ModuleBuilder| {
        Module::from_mirx(ModulePackage::new(b.encode()).encode_mirx().unwrap()).unwrap()
    };
    let mut app = App::headless(64, 32);
    app.load_module(&package(ModuleBuilder::new())).unwrap();

    let registry = &app.world.resource::<VmRuntime>().unwrap().registry;
    assert!(registry.natives().dependency("mirui").is_some());
    assert_eq!(
        registry.natives().dependency("mirx").is_some(),
        cfg!(feature = "mirx-api")
    );

    let desc = Mirx::description();
    let rgb = SliceCatalog(&[desc])
        .find_method("mirx", "Color", "rgb")
        .unwrap()
        .id
        .unwrap();
    let mut builder = ModuleBuilder::new();
    let dep = builder.add_native_dependency(desc.namespace, desc.version, desc.fingerprint);
    let returns = <mirx::types::Color as ApiType>::SLOTS as u16;
    let call = builder.add_native_import(dep, rgb, 3, returns);
    let test = builder.add_function_slots(
        "color",
        FunctionFlags::NONE,
        FunctionSlots {
            param_slots: 0,
            ret_slots: returns,
            local_slots: 0,
            max_stack: returns.max(3),
        },
        vec![
            Inst::new(Op::PushSmallI32, 0, 10),
            Inst::new(Op::PushSmallI32, 0, 20),
            Inst::new(Op::PushSmallI32, 0, 30),
            Inst::new(Op::NativeCall, 0, call),
            Inst::op(Op::Ret),
        ],
    );
    let module = package(builder);
    if !cfg!(feature = "mirx-api") {
        assert!(matches!(
            app.load_module(&module),
            Err(VmError::NativeDependencyMismatch { index: 0 })
        ));
        app.world
            .resource_mut::<VmRuntime>()
            .unwrap()
            .registry
            .register_native::<Mirx>()
            .unwrap();
    }
    let id = app.load_module(&module).unwrap().id();
    let mut values = [Val::UNIT; <mirx::types::Color as ApiType>::SLOTS];
    VmRuntime::call_slots(&mut app.world, id, mirvm::FnId(test), &[], &mut values).unwrap();
    assert_eq!(values, [10, 20, 30, 255].map(Val::u32));
}
