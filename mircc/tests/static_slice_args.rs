//! A described `&'static [T]` parameter (`Path::from_static`, which
//! `path!` expands to): typed code passes a slice constant, which the
//! compiler folds into the module's constant data, framework `const fn`
//! values included. A borrowed array of constants (`path!`'s commands) is
//! such a constant, as Rust promotes it to `'static` data. The VM keeps one
//! copy of each distinct content for the life of the program; a constant
//! that crossed before crosses again by where it sits, with no comparison
//! and no allocation. A slice that is not a constant is refused, as native
//! refuses it as not `'static`.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::path::Path as FilePath;
use std::rc::Rc;

use mircc::new_pipeline::{self, Input};
use mirui::api::NativeApi;
use mirui::app::App;
use mirui::ecs::World;
use mirui::render::path::Path;
use mirvm::format::ModuleBuilder;
use mirvm::runtime::{FnId, ModuleId, VmRuntime};
use mirvm::val::Val;

mod ext_slices {
    use mirui::render::path::PathCmd;

    /// How many commands `cmds` holds.
    #[mirui::native(namespace = "ext_slices", path = "")]
    pub fn command_count(cmds: &'static [PathCmd]) -> u32 {
        cmds.len() as u32
    }

    /// How long `name` is.
    #[mirui::native(namespace = "ext_slices", path = "")]
    pub fn name_len(name: &'static str) -> u32 {
        name.len() as u32
    }

    mirui::native_manifest! {
        pub ExtSlices;
        namespace = "ext_slices";
        version = 1;
        fns: [command_count, name_len];
    }
}

use ext_slices::ExtSlices;

const SOURCE: &str = r#"
    use ext_slices::{command_count, name_len};
    use mirui::render::path::{Path, PathCmd};
    use mirui::types::{Fixed, Point};

    const fn at(x: i32, y: i32) -> Point {
        Point {
            x: Fixed::from_int(x),
            y: Fixed::from_int(y),
        }
    }

    const WRITTEN: &[PathCmd] = &[
        PathCmd::MoveTo(at(6, -4)),
        PathCmd::CubicTo {
            ctrl1: at(20, -46),
            ctrl2: at(58, -86),
            end: at(100, -74),
        },
        PathCmd::LineTo(at(66, 12)),
        PathCmd::Close,
    ];

    const WING: &[PathCmd] = &[
        PathCmd::MoveTo(Point { x: Fixed::from_ratio(1536, 256), y: Fixed::from_ratio(-1024, 256) }),
        PathCmd::CubicTo {
            ctrl1: Point { x: Fixed::from_int(20), y: Fixed::from_int(-46) },
            ctrl2: Point { x: Fixed::from_int(58), y: Fixed::from_int(-86) },
            end: Point { x: Fixed::from_int(100), y: Fixed::from_int(-74) },
        },
        PathCmd::LineTo(Point { x: Fixed::from_int(66), y: Fixed::from_int(12) }),
        PathCmd::Close,
    ];

    const OTHER: &[PathCmd] = &[
        PathCmd::MoveTo(at(0, 0)),
        PathCmd::LineTo(at(1, 1)),
        PathCmd::Close,
    ];

    fn wing() -> Path {
        Path::from_static(WING)
    }

    fn drawn() -> Path {
        mirui::path!("M 6 -4 C 20 -46 58 -86 100 -74 L 66 12 Z")
    }

    fn borrowed() -> u32 {
        command_count(&[PathCmd::MoveTo(at(0, 0)), PathCmd::Close])
    }

    fn written() -> Path {
        Path::from_static(WRITTEN)
    }

    fn other() -> Path {
        Path::from_static(OTHER)
    }

    fn counts() -> u32 {
        command_count(WING) + command_count(OTHER) + name_len("wing") + borrowed()
    }

    fn built_inline(x: i32) -> Path {
        Path::from_static(&[PathCmd::MoveTo(at(x, 0)), PathCmd::Close])
    }

    fn built(x: i32) -> Path {
        let cmds = [PathCmd::MoveTo(at(x, 0)), PathCmd::Close];
        Path::from_static(&cmds)
    }
"#;

thread_local! {
    static TRACK: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<usize> = const { Cell::new(0) };
}

struct CountingAlloc;

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if TRACK.with(Cell::get) {
            COUNT.with(|n| n.set(n.get() + 1));
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

/// The allocations `f` makes on this thread.
fn allocations(f: impl FnOnce()) -> usize {
    COUNT.with(|n| n.set(0));
    TRACK.with(|t| t.set(true));
    f();
    TRACK.with(|t| t.set(false));
    COUNT.with(Cell::get)
}

/// `source` compiled, with the index of each function named in `names`.
fn compile(source: &str, names: &[&str]) -> (Vec<u8>, Vec<u16>) {
    let path = FilePath::new(env!("CARGO_MANIFEST_DIR")).join("tests/static_slice_args_input.rs");
    let apis = new_pipeline::catalog_apis(&[ExtSlices::description()]);
    let program = new_pipeline::program(
        &Input::Text {
            path: &path,
            text: source,
        },
        &apis,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let module = new_pipeline::codegen(&program, &apis).unwrap_or_else(|e| panic!("{e}"));
    let index = |name: &str| {
        module
            .functions
            .iter()
            .position(|f| f.name == name || f.name.ends_with(&format!("::{name}")))
            .unwrap_or_else(|| panic!("{name}")) as u16
    };
    let fns = names.iter().map(|n| index(n)).collect();
    let mut builder = ModuleBuilder::new().with_module_name("paths");
    module.emit_into(&mut builder, 0).unwrap();
    (builder.encode(), fns)
}

fn call(world: &mut World, id: ModuleId, f: u16, args: &[Val]) -> Result<Path, String> {
    let mut out = [Val::UNIT];
    VmRuntime::call_slots(world, id, FnId(f), args, &mut out).map_err(|e| format!("{e:?}"))?;
    Ok(world
        .resource::<VmRuntime>()
        .unwrap()
        .native_value(id, out[0])
        .expect("a path")
        .downcast_ref::<Path>()
        .expect("Path")
        .clone())
}

#[test]
fn slice_constants_cross_as_one_kept_static_slice() {
    let (bytes, fns) = compile(SOURCE, &["wing", "written", "other", "drawn"]);
    let [wing, written, other, drawn] = fns[..] else {
        unreachable!()
    };
    let mut app = App::headless(16, 16);
    app.world
        .insert_resource(VmRuntime::new().with_native_api::<ExtSlices>().unwrap());
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(bytes)).unwrap();
    let world = &mut app.world;

    let native = mirui::path!("M 6 -4 C 20 -46 58 -86 100 -74 L 66 12 Z");
    let first = call(world, id, wing, &[]).unwrap();
    assert_eq!(first, native);
    assert!(first.is_borrowed());
    // The same constant again, and an equal one written another way, borrow
    // the one kept copy.
    let again = call(world, id, wing, &[]).unwrap();
    let by_hand = call(world, id, written, &[]).unwrap();
    assert_eq!(by_hand, native);
    assert!(core::ptr::eq(first.commands(), again.commands()));
    assert!(core::ptr::eq(first.commands(), by_hand.commands()));
    // `path!` borrows its commands as a constant, as native does.
    let drawn = call(world, id, drawn, &[]).unwrap();
    assert!(core::ptr::eq(first.commands(), drawn.commands()));
    // Another constant is another copy.
    let other = call(world, id, other, &[]).unwrap();
    assert_eq!(other, mirui::path!("M 0 0 L 1 1 Z"));
    assert!(!core::ptr::eq(first.commands(), other.commands()));
}

#[test]
fn a_constant_that_crossed_crosses_again_without_allocating() {
    let (bytes, fns) = compile(SOURCE, &["counts"]);
    let mut app = App::headless(16, 16);
    app.world
        .insert_resource(VmRuntime::new().with_native_api::<ExtSlices>().unwrap());
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(bytes)).unwrap();
    let world = &mut app.world;
    let mut out = [Val::UNIT];
    VmRuntime::call_slots(world, id, FnId(fns[0]), &[], &mut out).unwrap();
    assert_eq!(out[0].as_u32(), Ok(4 + 3 + 4 + 2));
    let n = allocations(|| {
        for _ in 0..8 {
            VmRuntime::call_slots(world, id, FnId(fns[0]), &[], &mut out).unwrap();
        }
    });
    assert_eq!(n, 0);
}

#[test]
fn a_slice_built_at_run_time_is_refused() {
    let (bytes, fns) = compile(SOURCE, &["built", "built_inline"]);
    let mut app = App::headless(16, 16);
    app.world
        .insert_resource(VmRuntime::new().with_native_api::<ExtSlices>().unwrap());
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(bytes)).unwrap();
    for f in fns {
        let trap = call(&mut app.world, id, f, &[Val::i32(3)]).unwrap_err();
        assert!(trap.contains("BadSlot"), "{trap}");
    }
}

#[test]
fn a_reload_crosses_the_new_constants() {
    let (v1, fns) = compile(SOURCE, &["wing"]);
    let changed = SOURCE.replace("Fixed::from_ratio(1536, 256)", "Fixed::from_int(7)");
    let (v2, fns2) = compile(&changed, &["wing"]);
    let (v3, fns3) = compile(SOURCE, &["wing"]);
    assert_eq!(fns, fns2);
    assert_eq!(fns, fns3);
    let mut app = App::headless(16, 16);
    app.world
        .insert_resource(VmRuntime::new().with_native_api::<ExtSlices>().unwrap());
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(v1)).unwrap();
    let before = call(&mut app.world, id, fns[0], &[]).unwrap();
    assert_eq!(
        before,
        mirui::path!("M 6 -4 C 20 -46 58 -86 100 -74 L 66 12 Z")
    );
    let reload = |world: &mut World, bytes: Vec<u8>| {
        let module = mirvm::Module::from_mrvm(Rc::from(bytes)).expect("module");
        VmRuntime::reload_module(world, id, &module).expect("reload");
    };
    reload(&mut app.world, v2);
    let after = call(&mut app.world, id, fns[0], &[]).unwrap();
    assert_eq!(
        after,
        mirui::path!("M 7 -4 C 20 -46 58 -86 100 -74 L 66 12 Z")
    );
    // Back to the first content: the copy kept for it is shared again.
    reload(&mut app.world, v3);
    let back = call(&mut app.world, id, fns[0], &[]).unwrap();
    assert!(core::ptr::eq(before.commands(), back.commands()));
}
