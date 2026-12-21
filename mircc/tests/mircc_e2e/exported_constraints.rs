//! Both orders of the native and component annotations expose the same writes.
use mircc::Compiler;
use mirui::api::NativeApi;
use mirui::core::reactive::flush_signal_dirty;
use mirui::prelude::*;
use mirvm::{Module, ModulePackage, VmRuntime, runtime::MirvmAppExt};

mod bounds {
    macro_rules! gauge {
        ($name:ident, $(#[$attr:meta])*) => {
            $(#[$attr])*
            #[derive(Default,Clone)]
            pub struct $name {
                #[property(layout, constrain = Self::limit(cap, level))]
                pub level: i32,
                #[property(constrain = Self::limit(ceiling, cap))]
                pub cap: i32,
                #[property]
                pub ceiling: i32,
                #[allow(dead_code)]
                pub raw: i32,
                #[cfg(any())]
                #[property]
                pub hidden: i32,
                #[cfg_attr(any(), property)]
                #[allow(dead_code)]
                pub not_an_input: i32,
                #[native(skip)]
                #[property]
                #[allow(dead_code)]
                pub internal: i32,
            }
            impl $name {
                fn limit(cap: i32, level: i32) -> i32 { level.min(cap) }
            }
        }
    }
    gauge!(Meter,
        #[mirui::native(namespace="bounds",opaque,widget)]
        #[mirui::component(default_style = StylePreset::EXPAND)]
    );
    gauge!(Dial,
        #[mirui::component(default_style = StylePreset::EXPAND)]
        #[mirui::native(namespace="bounds",opaque,widget)]
    );
    #[mirui::component]
    #[mirui::native(namespace = "bounds", widget)]
    #[derive(Default, Clone)]
    pub struct Scale {
        #[cfg(any())]
        #[property]
        pub hidden: i32,
        #[cfg_attr(all(), property)]
        pub level: i32,
        #[native(skip)]
        #[property]
        pub native_only: i32,
    }

    mirui::native_manifest! {
        pub Bounds;
        namespace = "bounds";
        version = 1;
        types: [Meter, Dial, Scale];
        widgets: [Meter, Dial, Scale];
    }
}

#[test]
fn both_annotation_orders_resolve_static_and_subscribed_fields_on_the_host() {
    let code = r#"
        use mirui::prelude::*;
        use bounds::{Meter,Dial};
        #[model] pub struct Mode {
            #[observe] pub cap: i32,
            #[observe] pub level: i32,
        }
        #[model] impl Mode {
            pub fn new() -> Self {Self {cap: 50, level: 80}}
            pub fn widen(&mut self) {self.cap = 100;}
        }
        #[compose(export)] pub fn panel(m: model!(Mode)) {
            ui! {Column{
                Meter(id:"a",level:$ m.level(), cap:$ m.level()+5, ceiling:$ m.cap())
                Dial(id:"b",ceiling:$ m.cap(),cap:$ m.level()+5,level:$ m.level())
                Meter(id:"c",level:80,cap:$ m.cap(),ceiling:100)
                Dial(id:"d",level:80,cap:60,ceiling:100)
            }}
        }
    "#;
    let api = bounds::Bounds::description();
    for widget in &api.widgets[..2] {
        assert_eq!(
            widget.props.iter().map(|p| p.name).collect::<Vec<_>>(),
            ["level", "cap", "ceiling"]
        );
        assert_eq!(
            widget.default_style,
            mirui_schema::widget::DefaultStyle::Expand
        );
    }
    let wire = mirui::api::wire::encode(api);
    let output = Compiler::new()
        .with_api(mirui::api::wire::decode(&wire).unwrap())
        .compile_str(code)
        .unwrap();
    let bytes = ModulePackage::new(output.mrvm_bytes).encode_mirx().unwrap();
    let module = Module::from_mirx(bytes).unwrap();
    let mut app = App::headless(120, 100);
    app.world.insert_resource(
        VmRuntime::new()
            .with_native_api::<bounds::Bounds>()
            .unwrap(),
    );
    let root = app.spawn_root().id();
    let mid = app.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut app.world, root, mid, "panel", &[]).unwrap();
    for expected in [50, 80] {
        if expected == 80 {
            let slot = app.module_model_slot(mid, "Mode").unwrap();
            app.call_model_method(mid, slot, "widen", &[]).unwrap();
            flush_signal_dirty(&mut app.world);
        }
        let id = |name| app.find_by_id(name).unwrap();
        assert_eq!(
            app.world.get::<bounds::Meter>(id("a")).unwrap().level,
            expected
        );
        assert_eq!(
            app.world.get::<bounds::Dial>(id("b")).unwrap().level,
            expected
        );
        let limit = if expected == 50 { 50 } else { 85 };
        assert_eq!(app.world.get::<bounds::Meter>(id("a")).unwrap().cap, limit);
        assert_eq!(app.world.get::<bounds::Dial>(id("b")).unwrap().cap, limit);
        for name in ["a", "b", "c", "d"] {
            assert_eq!(
                app.world.get::<Style>(id(name)).unwrap().layout.grow,
                Fixed::ONE
            );
        }
        assert_eq!(app.world.get::<bounds::Meter>(id("c")).unwrap().level, 50);
        assert_eq!(app.world.get::<bounds::Dial>(id("d")).unwrap().level, 60);
    }
}

#[test]
fn ordinary_and_opaque_exports_hide_excluded_fields() {
    let api = bounds::Bounds::description();
    let c = Compiler::new().with_api(api);
    let check = |node: &str| {
        c.compile_str(&format!(
        "use mirui::prelude::*; use bounds::{{Scale,Meter,Dial}};\n#[compose(export)] pub fn panel() {{ ui! {{ {node} }} }}"
    ))
    };
    assert_eq!(api.widgets[2].props.len(), 1);
    check("Scale(level: 3)").unwrap();
    for node in [
        "Scale(native_only:3)",
        "Meter(raw:4)",
        "Dial(internal:$ 8)",
        "Meter(not_an_input:1)",
    ] {
        let Err(err) = check(node) else {
            panic!("unexpected input {node}")
        };
        assert!(err.to_string().contains("2:"), "{node}: {err}");
    }
}
