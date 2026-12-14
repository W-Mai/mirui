//! Non-literal static `PrimaryText` on `Text` and `Button` in typed
//! `#[compose]`: `format!(..)`, `&str`, `String`, `tr!(..)` / `Phrase`,
//! `t!(..)` / `Localized`, `Text` values, and bounded `capacity:` match
//! native `ui!` (including live locale changes on `Phrase` and `Localized`).

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::core::i18n::{I18n, Locale, Translation};
use mirui::ecs::{Entity, World};
use mirui::ui::Children;
use mirui::ui::widgets::Text;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::{Module, Val};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

const TABLE: &[Translation] = &[
    (Locale::EnUs, "welcome", "Welcome"),
    (Locale::ZhCn, "welcome", "欢迎"),
    (Locale::EnUs, "ok", "OK"),
    (Locale::ZhCn, "ok", "确定"),
];

crate::dual_module!(module {
    use mirui::core::i18n::{Localized, Phrase};
    use mirui::ui::widgets::{ParagraphStyle, Text, TextAlign};
    use mirui::{t, tr};

    const TITLE: Phrase = tr!(en: "Levels", zh: "选关");

    #[compose(export)]
    pub fn panel(n: i32) -> Entity {
        let tag = if n > 2 { "high" } else { "low" };
        let owned = format!("own={n}");
        let btn_owned = format!("btn={n}");
        ui! {
            Column {
                Text (format!("val={n}"))
                Text (format!("sum={}", n + 1), text_align: TextAlign::Center)
                Text (tag)
                Text (owned)
                Text (TITLE)
                Text (tr!(en: "Hint", zh: "提示"), paragraph: ParagraphStyle::label())
                Text (t!("welcome"))
                Text (text: Localized::new("ok"), text_align: TextAlign::End)
                Text (text: Text::new("built"))
                Text (capacity: 16, format!("cap={n}"))
                Text (capacity: 16, tag)
                Text (capacity: 16, TITLE)
                Text (capacity: 16, t!("welcome"))
                Text (capacity: 8, n * 10)
                Button (format!("go:{n}"))
                Button (tag)
                Button (btn_owned, text_align: TextAlign::Start)
                Button (TITLE)
                Button (t!("ok"))
                Button (text: Text::new("raw"))
                Button (capacity: 16, format!("b={n}"))
                Button (capacity: 16, t!("ok"))
            }
        }
    }
});

fn typed_module() -> Module {
    let module = compile_with(&Compiler::new(), module::SOURCE).unwrap_or_else(|e| panic!("{e}"));
    assert!(
        module
            .view()
            .unwrap()
            .find_function("panel#spawn")
            .is_some(),
        "the typed pipeline owns `panel`"
    );
    module
}

fn texts(world: &World, root: Entity) -> Vec<String> {
    let i18n = world.resource::<I18n>();
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(entity) = stack.pop() {
        if let Some(t) = world.get::<Text>(entity) {
            out.push(format!(
                "{:?} {:?} {:?}",
                t.resolve(i18n).into_owned(),
                t.paragraph(),
                t.capacity(),
            ));
        }
        if let Some(children) = world.get::<Children>(entity) {
            stack.extend(children.0.iter().rev());
        }
    }
    out
}

#[test]
fn non_literal_static_primary_text_matches_native() {
    let module = typed_module();

    for (n, initial_locale) in [(1, Locale::EnUs), (5, Locale::ZhCn)] {
        let mut native: Headless = App::headless(120, 120);
        native.with_default_systems();
        native.add_resource(I18n::new(initial_locale).with_translations(TABLE));
        let native_root = native.spawn_root().id();
        native.compose(native_root, module::panel(n));

        let mut vm: Headless = App::headless(120, 120);
        vm.with_default_systems();
        vm.add_resource(I18n::new(initial_locale).with_translations(TABLE));
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut vm.world, vm_root, id, "panel", &[Val::i32(n)]).unwrap();

        native.step();
        vm.step();
        let first_native = texts(&native.world, native_root);
        let first_vm = texts(&vm.world, vm_root);
        assert_eq!(first_native, first_vm, "n={n} {initial_locale:?}");
        assert_eq!(
            dump_tree(&native.world, native_root),
            dump_tree(&vm.world, vm_root),
            "n={n} {initial_locale:?} tree"
        );

        let next_locale = if initial_locale == Locale::EnUs {
            Locale::ZhCn
        } else {
            Locale::EnUs
        };
        // Switch locale live: Phrase and Localized static Texts resolve in the new locale like native.
        native
            .world
            .resource_mut::<I18n>()
            .unwrap()
            .set_locale(next_locale);
        vm.world
            .resource_mut::<I18n>()
            .unwrap()
            .set_locale(next_locale);
        native.step();
        vm.step();
        let next_native = texts(&native.world, native_root);
        let next_vm = texts(&vm.world, vm_root);
        assert_eq!(next_native, next_vm, "n={n} {next_locale:?}");
    }
}

#[test]
fn unbounded_non_text_primary_value_is_rejected_like_native() {
    for source in [
        "#[compose(export)] pub fn bad() -> Entity { ui! { Text (42) } }",
        "#[compose(export)] pub fn bad() -> Entity { ui! { Button (42) } }",
    ] {
        let Err(error) = Compiler::new().compile_str(source) else {
            panic!("accepted {source}");
        };
        assert!(error.to_string().contains("String"), "{source}: {error}");
    }
}

#[test]
fn bounded_widgets_do_not_import_a_dynamic_debug_formatter_for_reservation() {
    use mirui::api::{Mirui, NativeApi};
    use mirui_schema::api::{ApiCatalog, CallableRef, SliceCatalog};

    let apis = [Mirui::description()];
    let catalog = SliceCatalog(&apis);
    let uses_formatter = |body| {
        let module = compile_with(&Compiler::new(), body).unwrap_or_else(|err| panic!("{err}"));
        let view = module.view().unwrap();
        (0..view.native_import_count()).any(|index| {
            let import = view.get_native_import(index).unwrap();
            let dep = view.get_native_dep(import.dependency).unwrap();
            let namespace = view.get_str(dep.namespace_str_idx).unwrap();
            matches!(
                catalog.callable(namespace, import.local_id),
                Some(CallableRef::Method { item, .. }) if item.name == "fmt"
            )
        })
    };

    assert!(!uses_formatter(
        r#"
        use mirui::prelude::*;
        #[compose(export)]
        fn panel() -> Entity {
            ui! { Column {
                Text (capacity: 12, "count")
                Button (capacity: 12, "reset")
            } }
        }
    "#
    ));

    assert!(uses_formatter(
        r#"
        use mirui::prelude::*;
        use mirui::__macro_support::widget::insert_bounded_text;
        #[system(export)]
        fn build(items: query!(Entity, Text)) {
            for (e, _) in items {
                insert_bounded_text(e, 12, None).expect("reserve");
            }
        }
    "#
    ));
}
