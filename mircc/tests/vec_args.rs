//! A described `Vec<T>` parameter or result: typed code passes one of its
//! vectors, whose elements the native receives as its own `Vec`, and a
//! returned `Vec` becomes a vector of the module, as native code would
//! hand it over.

use std::path::Path as FilePath;
use std::rc::Rc;

use mircc::new_pipeline::{self, Input};
use mirui::api::NativeApi;
use mirui::app::App;
use mirvm::format::ModuleBuilder;
use mirvm::native::Trap;
use mirvm::runtime::{FnId, VmRuntime};
use mirvm::val::Val;

mod ext_vecs {
    use mirui::types::{Fixed, Point};

    /// The sum of the points' coordinates, in whole units.
    #[mirui::native(namespace = "ext_vecs", path = "")]
    pub fn total(points: Vec<Point>) -> i32 {
        points.iter().map(|p| (p.x + p.y).to_int()).sum()
    }

    /// `n` steps of a half from zero.
    #[mirui::native(namespace = "ext_vecs", path = "")]
    pub fn halves(n: u32) -> Vec<Fixed> {
        (0..n as i32).map(|i| Fixed::from_ratio(i, 2)).collect()
    }

    /// Names, which a vector of the module cannot own.
    #[mirui::native(namespace = "ext_vecs", path = "")]
    pub fn names() -> Vec<String> {
        vec!["a".into()]
    }

    mirui::native_manifest! {
        pub ExtVecs;
        namespace = "ext_vecs";
        version = 1;
        fns: [total, halves, names];
    }
}

use ext_vecs::ExtVecs;

const SOURCE: &str = r#"
    use ext_vecs::{halves, names, total};
    use mirui::types::{Fixed, Point};

    fn sum_of_built(n: i32) -> i32 {
        let mut points = Vec::new();
        let mut i = 0;
        while i < n {
            points.push(Point { x: Fixed::from_int(i), y: Fixed::from_int(1) });
            i += 1;
        }
        total(points)
    }

    fn from_native(n: u32) -> i32 {
        let steps = halves(n);
        let mut whole = 0;
        for step in steps.iter() {
            whole += (*step * 2).to_int();
        }
        whole * 100 + steps.len() as i32
    }

    fn named() -> u32 {
        names().len() as u32
    }
"#;

fn compile(names: &[&str]) -> (Vec<u8>, Vec<u16>) {
    let path = FilePath::new(env!("CARGO_MANIFEST_DIR")).join("tests/vec_args_input.rs");
    let apis = new_pipeline::catalog_apis(&[ExtVecs::description()]);
    let program = new_pipeline::program(
        &Input::Text {
            path: &path,
            text: SOURCE,
        },
        &apis,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let module = new_pipeline::codegen(&program, &apis).unwrap_or_else(|e| panic!("{e}"));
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
    let mut builder = ModuleBuilder::new().with_module_name("vecs");
    module.emit_into(&mut builder, 0).unwrap();
    (builder.encode(), fns)
}

#[test]
fn vectors_cross_both_ways() {
    let (bytes, fns) = compile(&["sum_of_built", "from_native", "named"]);
    let mut app = App::headless(16, 16);
    app.world
        .insert_resource(VmRuntime::new().with_native_api::<ExtVecs>().unwrap());
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(bytes)).unwrap();
    let world = &mut app.world;
    let mut out = [Val::UNIT];

    // 0+1 + 1+1 + 2+1 + 3+1
    VmRuntime::call_slots(world, id, FnId(fns[0]), &[Val::i32(4)], &mut out).unwrap();
    assert_eq!(out[0].as_i32(), Ok(10));
    VmRuntime::call_slots(world, id, FnId(fns[0]), &[Val::i32(0)], &mut out).unwrap();
    assert_eq!(out[0].as_i32(), Ok(0));

    // halves(4) = [0, 0.5, 1, 1.5]: doubled 0+1+2+3, four of them.
    VmRuntime::call_slots(world, id, FnId(fns[1]), &[Val::u32(4)], &mut out).unwrap();
    assert_eq!(out[0].as_i32(), Ok(604));
    let used = world.resource::<VmRuntime>().unwrap().heap_bytes_used(id);
    for _ in 0..8 {
        VmRuntime::call_slots(world, id, FnId(fns[1]), &[Val::u32(4)], &mut out).unwrap();
    }
    // Each returned vector is freed with the frame that held it.
    assert_eq!(
        world.resource::<VmRuntime>().unwrap().heap_bytes_used(id),
        used
    );

    let err = VmRuntime::call_slots(world, id, FnId(fns[2]), &[], &mut out).unwrap_err();
    assert!(
        format!("{err:?}").contains(&format!("{:?}", Trap::Unsupported)),
        "{err:?}"
    );
}
