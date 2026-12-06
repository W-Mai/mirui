//! Items `mirui` re-exports from another namespace (`render::scene`'s
//! `MirxColor` is `mirx::types::Color`, `render::canvas::LineJoin` is
//! `mirx::scene::LineJoin`) resolve in typed code at the path native code
//! names them by, renames included, and run as natively.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirvm::Val;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    use mirui::render::canvas::LineJoin as Join;
    use mirui::render::scene::{LineCap, MirxColor, MirxFixed};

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
        let c = MirxColor::rgb(10, 20, 30);
        let total = c.r as i32 + c.b as i32 + k;
        let cap = if k > 2 { LineCap::Round } else { LineCap::Square };
        let join = if k > 2 { Join::Bevel } else { mirui::render::scene::LineJoin::Miter };
        let one = MirxFixed::from_int(k) == MirxFixed::ONE;
        let (cap, join) = (cap_code(cap), join_code(join));
        ui! {
            Column {
                Text (id: "out", capacity: 32, "{} {} {} {}", total, cap, join, one)
            }
        }
    }
});

#[test]
fn reexported_items_resolve_and_run_like_native() {
    let module = compile_with(&Compiler::new().with_new_pipeline(), module::SOURCE).unwrap();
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
        native.with_default_widgets().with_default_systems();
        let native_root = native.spawn_root().id();
        native.compose(native_root, module::panel(k));

        let mut vm: Headless = App::headless(160, 60);
        vm.with_default_widgets().with_default_systems();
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
