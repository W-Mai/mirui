//! Items `mirui` re-exports from another namespace (`render::texture::Region`
//! is `mirx::image::Region`) and within its own namespace (`render::command::LineJoin`
//! is `render::raster::LineJoin`) resolve in typed code at the path native code
//! names them by, renames included, and run as natively.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirvm::Val;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    use mirui::render::command::LineJoin as Join;
    use mirui::render::scene::LineCap;
    use mirui::render::texture::Region as CropRegion;

    fn cap_code(c: LineCap) -> i32 {
        match c {
            LineCap::Butt => 1,
            LineCap::Round => 2,
            LineCap::Square => 3,
        }
    }

    fn join_code(j: Join) -> i32 {
        match j {
            Join::Miter => 10,
            Join::Round => 20,
            Join::Bevel => 30,
        }
    }

    #[compose(export)]
    pub fn panel(k: i32) -> Entity {
        let region = CropRegion::new(10, 20, 30, 40).unwrap();
        let total = region.x() as i32 + region.width() as i32 + k;
        let cap = if k > 2 { LineCap::Round } else { LineCap::Square };
        let join = if k > 2 { Join::Bevel } else { mirui::render::scene::LineJoin::Miter };
        let empty = region.is_empty();
        let (cap, join) = (cap_code(cap), join_code(join));
        ui! {
            Column {
                Text (id: "out", capacity: 32, "{} {} {} {}", total, cap, join, empty)
            }
        }
    }
});

#[test]
fn reexported_items_resolve_and_run_like_native() {
    let module = compile_with(&Compiler::new(), module::SOURCE).unwrap();
    assert!(
        module
            .view()
            .unwrap()
            .find_function("panel#spawn")
            .is_some(),
        "the typed pipeline owns `panel`"
    );
    for k in [1, 5] {
        let mut native: Headless = App::headless(160, 60);
        native.with_default_systems();
        let native_root = native.spawn_root().id();
        native.compose(native_root, module::panel(k));

        let mut vm: Headless = App::headless(160, 60);
        vm.with_default_systems();
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[Val::i32(k)]).unwrap();

        native.step();
        vm.step();
        assert_eq!(
            dump_tree(&native.world, native_root),
            dump_tree(&vm.world, vm_root),
            "k = {k}"
        );
    }
}
