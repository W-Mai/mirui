//! Native-vs-VM parity for reactive `$` `Text` and `Button` bindings reading
//! `tr!(..)` / `Phrase::get()` and `locale()`, updating live on `set_locale`.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::core::i18n::{I18n, Locale};
use mirui::ui::widgets::Text;
use mirui::ui::{Children, IdMap};
use mirvm::Module;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use support::Headless;
use support::conformance::{compile_with, pixels};

crate::dual_module!(i18n_mod {
    use mirui::core::i18n::{Locale, Phrase, locale};
    use mirui::tr;

    const TITLE: Phrase = tr!(en: "Levels", zh: "选关");

    #[model]
    pub struct Counter {
        #[observe]
        pub count: i32,
    }

    #[model]
    impl Counter {
        pub fn new() -> Self {
            Self { count: 1 }
        }

        pub fn bump(&mut self) {
            self.count += 1;
        }
    }

    #[compose(export)]
    pub fn panel(counter: model!(Counter)) -> Entity {
        ui! {
            Column (width: 120, height: 120) {
                Text (id: "phrase", ${ TITLE.get() })
                Text (id: "inline_tr", ${ tr!(en: "Play", zh: "开始").get() })
                Text (id: "formatted", ${ format!("{}: {}", TITLE.get(), counter.count()) })
                Text (
                    id: "bounded",
                    capacity: 32,
                    ${ format!("{} ({})", TITLE.get(), counter.count()) }
                )
                Text (
                    id: "loc",
                    ${
                        match locale() {
                            Locale::EnUs => "en",
                            Locale::ZhCn => "zh",
                            _ => "other",
                        }
                    }
                )
                Button (id: "btn", ${ tr!(en: "Go", zh: "前往").get() })
            }
        }
    }
});

fn read_texts(app: &Headless) -> [String; 6] {
    let i18n = app.world.resource::<I18n>();
    let ids = app.world.resource::<IdMap>().expect("IdMap");
    let text_of = |name: &str| {
        let e = ids.get(name).unwrap_or_else(|| panic!("missing `{name}`"));
        if let Some(t) = app.world.get::<Text>(e) {
            return t.resolve(i18n).into_owned();
        }
        // Button keeps its label on a child Text entity.
        let child = app
            .world
            .get::<Children>(e)
            .and_then(|c| c.0.iter().copied().find(|&ch| app.world.has::<Text>(ch)))
            .unwrap_or_else(|| panic!("missing label child on `{name}`"));
        app.world
            .get::<Text>(child)
            .unwrap()
            .resolve(i18n)
            .into_owned()
    };
    [
        text_of("phrase"),
        text_of("inline_tr"),
        text_of("formatted"),
        text_of("bounded"),
        text_of("loc"),
        text_of("btn"),
    ]
}

#[test]
fn reactive_phrase_and_locale_bindings_update_on_set_locale_like_native() {
    let module: Module = compile_with(&Compiler::new().with_new_pipeline(), i18n_mod::SOURCE)
        .unwrap_or_else(|e| panic!("compile failed:\n{e}"));
    assert!(
        module
            .view()
            .unwrap()
            .find_function("panel#spawn")
            .is_some(),
        "the typed pipeline must own `panel`"
    );

    let mut native: Headless = App::headless(120, 120);
    native.with_default_widgets().with_default_systems();
    native.add_resource(I18n::new(Locale::EnUs));
    let ncounter = native.add_model(i18n_mod::Counter::new()).finish();
    let nroot = native.spawn_root().id();
    native.compose(nroot, i18n_mod::panel(ncounter.clone()));

    let mut vm: Headless = App::headless(120, 120);
    vm.with_default_widgets().with_default_systems();
    vm.add_resource(I18n::new(Locale::EnUs));
    let vroot = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    let slot = vm
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .module_model_slots(id)
        .unwrap()[0];
    VmRuntime::mount(&mut vm.world, vroot, id, "panel", &[]).unwrap();

    native.step();
    vm.step();
    assert_eq!(
        read_texts(&native),
        ["Levels", "Play", "Levels: 1", "Levels (1)", "en", "Go"]
    );
    assert_eq!(read_texts(&vm), read_texts(&native));
    assert_eq!(pixels(&mut vm), pixels(&mut native));

    // Switch locale to ZhCn: every reactive Phrase::get() and locale() binding updates.
    native
        .world
        .resource::<I18n>()
        .unwrap()
        .set_locale(Locale::ZhCn);
    vm.world
        .resource::<I18n>()
        .unwrap()
        .set_locale(Locale::ZhCn);
    native.render_dirty().unwrap();
    vm.render_dirty().unwrap();
    assert_eq!(
        read_texts(&native),
        ["选关", "开始", "选关: 1", "选关 (1)", "zh", "前往"]
    );
    assert_eq!(read_texts(&vm), read_texts(&native));

    // Mutate model state while in ZhCn: combined Phrase + model bindings stay localized.
    mirui::__macro_support::with_world_scope(&mut native.world, || ncounter.bump());
    vm.call_model_method(id, slot, "bump", &[]).unwrap();
    native.step();
    vm.step();
    assert_eq!(
        read_texts(&native),
        ["选关", "开始", "选关: 2", "选关 (2)", "zh", "前往"]
    );
    assert_eq!(read_texts(&vm), read_texts(&native));

    // Switch back to EnUs.
    native
        .world
        .resource::<I18n>()
        .unwrap()
        .set_locale(Locale::EnUs);
    vm.world
        .resource::<I18n>()
        .unwrap()
        .set_locale(Locale::EnUs);
    native.render_dirty().unwrap();
    vm.render_dirty().unwrap();
    assert_eq!(
        read_texts(&native),
        ["Levels", "Play", "Levels: 2", "Levels (2)", "en", "Go"]
    );
    assert_eq!(read_texts(&vm), read_texts(&native));
    assert_eq!(pixels(&mut vm), pixels(&mut native));
}
