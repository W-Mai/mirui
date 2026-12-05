//! A described function taking `&[T]` or `&mut [T]`: typed code passes a
//! borrowed array or slice as the reference and length the native ABI
//! takes, and sees the elements a `&mut [T]` callee changed.

use std::path::Path;
use std::rc::Rc;

use mircc::new_pipeline::{self, Input};
use mirui::api::NativeApi;
use mirui::app::App;
use mirvm::format::ModuleBuilder;
use mirvm::runtime::{FnId, VmRuntime};
use mirvm::val::Val;

mod ext_slice {
    #[mirui::native(namespace = "ext_slice", path = "")]
    pub fn total(xs: &[i32], bias: i32) -> i32 {
        xs.iter().sum::<i32>() + bias
    }

    #[mirui::native(namespace = "ext_slice", path = "")]
    pub fn bump_all(xs: &mut [i32], k: i32) -> u32 {
        for x in xs.iter_mut() {
            *x += k;
        }
        xs.len() as u32
    }

    mirui::native_manifest! {
        pub ExtSlice;
        namespace = "ext_slice";
        version = 1;
        fns: [total, bump_all];
    }
}

use ext_slice::{ExtSlice, bump_all, total};

fn program(text: &str) -> miril::thir::Program {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/slice_args_input.rs");
    let apis = new_pipeline::catalog_apis(&[ExtSlice::description()]);
    new_pipeline::program(&Input::Text { path: &path, text }, &apis)
        .unwrap_or_else(|e| panic!("{e}"))
}

fn run_probe(text: &str) -> i32 {
    let apis = new_pipeline::catalog_apis(&[ExtSlice::description()]);
    let module = new_pipeline::codegen(&program(text), &apis).unwrap_or_else(|e| panic!("{e}"));
    let index = module
        .functions
        .iter()
        .position(|f| f.name == "probe" || f.name.ends_with("::probe"))
        .expect("probe");
    let mut builder = ModuleBuilder::new().with_module_name("slices");
    module.emit_into(&mut builder, 0).unwrap();
    let mut app = App::headless(16, 16);
    app.world
        .insert_resource(VmRuntime::new().with_native_api::<ExtSlice>().unwrap());
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(builder.encode())).unwrap();
    let mut out = [Val::UNIT];
    VmRuntime::call_slots(&mut app.world, id, FnId(index as u16), &[], &mut out)
        .unwrap_or_else(|e| panic!("trap {e:?}"));
    out[0].data as i32
}

const SOURCE: &str = r#"
    use ext_slice::{bump_all, total};

    fn probe() -> i32 {
        let mut xs = [1, 2, 3];
        let n = bump_all(&mut xs, 10) as i32;
        let head = &xs[..2];
        total(&xs, n) * 100 + total(head, 0)
    }
"#;

#[test]
fn slices_pass_and_write_back_like_native() {
    fn native() -> i32 {
        let mut xs = [1, 2, 3];
        let n = bump_all(&mut xs, 10) as i32;
        let head = &xs[..2];
        total(&xs, n) * 100 + total(head, 0)
    }
    assert_eq!(run_probe(SOURCE), native());
}
