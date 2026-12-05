//! A described `&'static [T]` parameter (`Path::from_static`, which
//! `path!` expands to): typed code passes a slice literal, the VM keeps one
//! copy of each distinct content for the life of the program, and every
//! later crossing of an equal literal borrows that copy.

use std::path::Path as FilePath;
use std::rc::Rc;

use mircc::new_pipeline::{self, Input};
use mirui::app::App;
use mirui::render::path::Path;
use mirvm::format::ModuleBuilder;
use mirvm::runtime::{FnId, VmRuntime};
use mirvm::val::Val;

const SOURCE: &str = r#"
    use mirui::render::path::{Path, PathCmd};
    use mirui::types::Point;

    fn wing() -> Path {
        mirui::path!("M 6 -4 C 20 -46 58 -86 100 -74 L 66 12 Z")
    }

    fn written() -> Path {
        Path::from_static(&[
            PathCmd::MoveTo(Point::new(6, -4)),
            PathCmd::CubicTo {
                ctrl1: Point::new(20, -46),
                ctrl2: Point::new(58, -86),
                end: Point::new(100, -74),
            },
            PathCmd::LineTo(Point::new(66, 12)),
            PathCmd::Close,
        ])
    }

    fn other() -> Path {
        mirui::path!("M 0 0 L 1 1 Z")
    }
"#;

#[test]
fn slice_literals_cross_as_one_kept_static_slice() {
    let path = FilePath::new(env!("CARGO_MANIFEST_DIR")).join("tests/static_slice_args_input.rs");
    let apis = new_pipeline::catalog_apis(&[]);
    let program = new_pipeline::program(
        &Input::Text {
            path: &path,
            text: SOURCE,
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
    let (wing, written, other) = (index("wing"), index("written"), index("other"));
    let mut builder = ModuleBuilder::new().with_module_name("paths");
    module.emit_into(&mut builder, 0).unwrap();
    let mut app = App::headless(16, 16);
    app.world.insert_resource(VmRuntime::new());
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(builder.encode())).unwrap();
    let mut call = |f: u16| -> Path {
        let mut out = [Val::UNIT];
        VmRuntime::call_slots(&mut app.world, id, FnId(f), &[], &mut out).expect("call");
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .native_value(id, out[0])
            .expect("a path")
            .downcast_ref::<Path>()
            .expect("Path")
            .clone()
    };

    let native = mirui::path!("M 6 -4 C 20 -46 58 -86 100 -74 L 66 12 Z");
    let first = call(wing);
    assert_eq!(first, native);
    assert!(first.is_borrowed());
    // The same literal again, and an equal one written out by hand, borrow
    // the one kept copy.
    let again = call(wing);
    let by_hand = call(written);
    assert_eq!(by_hand, native);
    assert!(core::ptr::eq(first.commands(), again.commands()));
    assert!(core::ptr::eq(first.commands(), by_hand.commands()));
    // Another literal is another copy.
    let other = call(other);
    assert_eq!(other, mirui::path!("M 0 0 L 1 1 Z"));
    assert!(!core::ptr::eq(first.commands(), other.commands()));
}
