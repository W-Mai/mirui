use std::rc::Rc;
use std::time::Instant;

use mirui::prelude::*;
use mirui::ui::IdMap;
use mirui::ui::widgets::Text;
use mirvm::linker::HostComposeBridge;
use mirvm::runtime::VmRuntime;

// --- Phase 3.2: Unified #[mirui::module] + #[model(export)] + #[resource(export)] + #[compose(export)] ---

#[mirui::resource(export)]
pub struct HostClockService {
    pub tick_hz: u32,
    #[export(skip)]
    _private_fd: u32,
}

#[mirui::module]
pub mod dual_mode_inline {
    use mirui::prelude::*;
    use mirui::ui::widgets::Text;

    #[model(export)]
    pub struct InlineCounter {
        #[observe]
        pub count: i32,
        #[export(skip)]
        pub internal: u8,
    }

    impl Default for InlineCounter {
        fn default() -> Self {
            Self::new()
        }
    }

    #[model]
    impl InlineCounter {
        pub fn new() -> Self {
            Self {
                count: 0,
                internal: 7,
            }
        }

        pub fn inc(&mut self) {
            self.count += 1;
        }
    }

    #[compose(export)]
    pub fn inline_panel(counter: model!(InlineCounter)) -> Entity {
        ui! {
            Column () {
                Text (id: "inline_txt", capacity: 16, ${ format_args!("N={}", counter.count()) })
            }
        }
    }
}

#[test]
fn unified_module_and_export_macros_compile_and_expose_metadata() {
    assert_eq!(dual_mode_inline::__MIRUI_MODULE_NAME, "dual_mode_inline");
    assert!(dual_mode_inline::__MIRUI_MODULE_SOURCE_FILE.ends_with("module_and_hot_reload.rs"));
    assert_eq!(
        dual_mode_inline::__MIRUI_SCHEMA_ABI,
        mirui_schema::schema_abi_fingerprint()
    );

    const { assert!(dual_mode_inline::InlineCounter::__MIRUI_EXPORTED_MODEL) };
    assert!(
        dual_mode_inline::InlineCounter::__MIRUI_SOURCE_FILE.ends_with("module_and_hot_reload.rs")
    );
    assert_eq!(
        dual_mode_inline::InlineCounter::__MIRUI_EXPORTED_FIELDS,
        &["count"]
    );

    const { assert!(HostClockService::__MIRUI_EXPORTED_RESOURCE) };
    assert_eq!(HostClockService::__MIRUI_EXPORT_NAME, "HostClockService");
    assert_eq!(HostClockService::__MIRUI_EXPORTED_FIELDS, &["tick_hz"]);

    // Verify the AOT path of #[mirui::module] works identically to ordinary mirui code!
    let mut app = App::headless(160, 80);
    let root = app.spawn_root().id();
    let counter = app
        .add_model(dual_mode_inline::InlineCounter::new())
        .finish();
    app.compose(root, dual_mode_inline::inline_panel(counter.clone()));
    app.step();

    let entity = app
        .world
        .resource::<IdMap>()
        .and_then(|m| m.get("inline_txt"))
        .expect("inline_txt");
    assert_eq!(
        app.world
            .get::<Text>(entity)
            .map(|t| t.resolve(None).into_owned())
            .as_deref(),
        Some("N=0")
    );
    counter.inc();
    app.step();
    assert_eq!(
        app.world
            .get::<Text>(entity)
            .map(|t| t.resolve(None).into_owned())
            .as_deref(),
        Some("N=1")
    );
}

// --- Phase 3.3: Desktop HotReloader + V1.5 Cross-Module Linking (mirx -> mirx & mirx -> host) ---

struct HostBannerBridge;

impl HostComposeBridge for HostBannerBridge {
    fn name(&self) -> &str {
        "host_banner"
    }

    fn mount(
        &self,
        world: &mut mirui::ecs::World,
        parent: Entity,
        _args: &[mirvm::val::Val],
    ) -> Result<Entity, mirvm::error::VmError> {
        let e = world.spawn_empty();
        world.insert(e, mirui::ui::Widget);
        world.insert(e, mirui::ui::Style::default());
        world.insert(e, Text::new("HOST BANNER"));
        world.insert(e, mirui::ui::NamedId::new("host_banner_txt"));
        world.insert(e, mirui::ui::Parent(parent));
        if let Some(c) = world.get_mut::<mirui::ui::Children>(parent) {
            c.0.push(e);
        } else {
            world.insert(parent, mirui::ui::Children(vec![e]));
        }
        if let Some(map) = world.resource_mut::<IdMap>() {
            map.insert(std::borrow::Cow::Borrowed("host_banner_txt"), e);
        }
        Ok(e)
    }
}

#[test]
fn cross_module_linking_mirx_to_mirx_and_mirx_to_host() {
    // Package B: independent `.mirx` exporting `badge` compose
    let pkg_b_src = r#"
        #[compose(export)]
        pub fn shared_badge() {
            ui! {
                Text (id: "badge_from_b", "BADGE_B")
            }
        }
    "#;
    let pkg_b = mircc::Compiler::new()
        .compile_str(pkg_b_src)
        .expect("compile pkg B");

    // Package A: independent `.mirx` invoking BOTH `host_banner()` (host AOT) and `shared_badge()` (pkg B .mirx)
    let pkg_a_src = r#"
        use app::host_banner;
        use module::shared_badge;

        #[compose(export)]
        pub fn main_view() {
            ui! {
                Column () {
                    host_banner ()
                    shared_badge ()
                    Text (id: "local_a", "LOCAL_A")
                }
            }
        }
    "#;
    let pkg_a = mircc::Compiler::new()
        .compile_str(pkg_a_src)
        .expect("compile pkg A");

    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();
    VmRuntime::ensure_installed(&mut app.world);
    app.world
        .resource_mut::<VmRuntime>()
        .unwrap()
        .registry
        .register_host_compose(HostBannerBridge);

    // Load Package B first (registers `shared_badge` export), then Package A!
    let _mod_b = VmRuntime::instantiate_module(&mut app.world, &load_mrvm_mod(pkg_b.mrvm_bytes))
        .expect("load B");
    let mod_a = VmRuntime::instantiate_module(&mut app.world, &load_mrvm_mod(pkg_a.mrvm_bytes))
        .expect("load A");
    VmRuntime::mount(&mut app.world, root, mod_a, "main_view", &[]).expect("mount A");
    app.step();

    let text_of = |name: &str| {
        let e = app.world.resource::<IdMap>()?.get(name)?;
        app.world
            .get::<Text>(e)
            .map(|t| t.resolve(None).into_owned())
    };
    assert_eq!(text_of("host_banner_txt").as_deref(), Some("HOST BANNER"));
    assert_eq!(text_of("badge_from_b").as_deref(), Some("BADGE_B"));
    assert_eq!(text_of("local_a").as_deref(), Some("LOCAL_A"));
}

#[test]
fn desktop_hot_reloader_recompiles_and_reloads_preserving_state() {
    let tmp_dir = std::env::temp_dir().join(format!("mirui_hot_reload_{}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).expect("create tmp dir");
    let src_path = tmp_dir.join("panel.rs");

    let v1 = r#"
        #[model]
        pub struct State {
            #[observe]
            pub ticks: i32,
        }
        #[model]
        impl State {
            pub fn bump(&mut self) { self.ticks += 1; }
        }
        #[compose(export)]
        pub fn view(s: model!(State)) {
            ui! {
                Text (id: "status", capacity: 32, ${ format_args!("v1:{:02}", s.ticks()) })
            }
        }
    "#;
    std::fs::write(&src_path, v1).expect("write v1");

    use mirvm::{MirvmAppExt, ModuleResourcesPlugin, mount};
    use std::cell::RefCell;

    let sync_log: Rc<RefCell<Vec<mirvm::ModuleSyncEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let sync_log_cb = Rc::clone(&sync_log);
    let src_for_loader = src_path.clone();

    let mut app = App::headless(200, 80);
    app.add_plugin(
        ModuleResourcesPlugin::new()
            .with_byte_loader(move |token| {
                if token != "hot_mod" {
                    return None;
                }
                let out = match mircc::Compiler::new().compile_file(&src_for_loader) {
                    Ok(o) => o,
                    Err(e) => return Some(Err(e.to_string())),
                };
                Some(
                    mirvm::ModulePackage::new(out.mrvm_bytes)
                        .encode_mirx()
                        .map_err(|e| e.to_string()),
                )
            })
            .watch_file("hot_mod", &src_path)
            .on_sync(move |ev| sync_log_cb.borrow_mut().push(ev.clone())),
    );
    let root = app.spawn_root().id();
    app.compose(root, mount("hot_mod::view"));
    app.step();

    let module_id = app.module("hot_mod").expect("hot_mod loaded").id();
    let slot_id = app
        .module_model_slot(module_id, "State")
        .expect("State slot");

    // Mutate state to 9
    for _ in 0..9 {
        app.call_model_method(module_id, slot_id, "bump", &[])
            .expect("bump");
    }
    mirui::core::reactive::flush_signal_dirty(&mut app.world);

    // Edit file to v2 with a different length + prefix and trigger reload
    let v2 = v1.replace("v1:{:02}", "v2-hot:{:02}");
    std::fs::write(&src_path, v2).expect("write v2");

    let t0 = Instant::now();
    app.reload_module_token("hot_mod")
        .expect("schedule reload v2");
    app.step();
    let elapsed = t0.elapsed();

    let status_entity = app
        .world
        .resource::<IdMap>()
        .and_then(|m| m.get("status"))
        .expect("status");
    assert_eq!(
        app.world
            .get::<Text>(status_entity)
            .map(|t| t.resolve(None).into_owned())
            .as_deref(),
        Some("v2-hot:09")
    );
    // Sanity check: even in debug mode, hot reload is fast!
    assert!(elapsed.as_millis() < 250, "reload took {:?}", elapsed);

    // Invalid edit (unsafe denylist) reports error cleanly and preserves UI + state!
    sync_log.borrow_mut().clear();
    std::fs::write(&src_path, "pub fn bad() { unsafe {} }").expect("write invalid");
    let _ = app.reload_module_token("hot_mod");
    app.step();
    assert!(
        sync_log.borrow().iter().any(|ev| ev.error.is_some()),
        "denylist error must be reported via on_sync"
    );
    assert_eq!(
        app.world
            .get::<Text>(status_entity)
            .map(|t| t.resolve(None).into_owned())
            .as_deref(),
        Some("v2-hot:09")
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn hot_reload_refreshes_exported_compose_registry_entries() {
    let cc = mircc::Compiler::new();
    let provider_v1 = cc
        .compile_str(
            r#"
            #[compose(export)]
            pub fn badge_v1() {
                ui! {
                    Text (id: "b1", "V1")
                }
            }
        "#,
        )
        .expect("compile provider v1");

    let provider_v2 = cc
        .compile_str(
            r#"
            #[compose(export)]
            pub fn badge_v2() {
                ui! {
                    Text (id: "b2", "V2")
                }
            }
        "#,
        )
        .expect("compile provider v2");

    let consumer = cc
        .compile_str(
            r#"
            use module::badge_v2;

            #[compose(export)]
            pub fn host_slot() {
                ui! {
                    Column () {
                        badge_v2 ()
                    }
                }
            }
        "#,
        )
        .expect("compile consumer");

    let mut app = App::headless(200, 80);
    let root = app.spawn_root().id();
    let provider_id =
        VmRuntime::instantiate_module(&mut app.world, &load_mrvm_mod(provider_v1.mrvm_bytes))
            .expect("load v1");
    {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        assert_eq!(
            rt.registry.resolve_module_compose(None, "badge_v1"),
            Ok(Some(provider_id))
        );
        assert_eq!(
            rt.registry.resolve_module_compose(None, "badge_v2"),
            Ok(None)
        );
    }

    VmRuntime::reload_module(
        &mut app.world,
        provider_id,
        &load_mrvm_mod(provider_v2.mrvm_bytes),
    )
    .expect("reload provider to v2");
    {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        assert_eq!(
            rt.registry.resolve_module_compose(None, "badge_v1"),
            Ok(None)
        );
        assert_eq!(
            rt.registry.resolve_module_compose(None, "badge_v2"),
            Ok(Some(provider_id))
        );
    }

    let consumer_id =
        VmRuntime::instantiate_module(&mut app.world, &load_mrvm_mod(consumer.mrvm_bytes))
            .expect("load consumer");
    VmRuntime::mount(&mut app.world, root, consumer_id, "host_slot", &[])
        .expect("consumer mounts newly exported badge_v2");
    app.step();

    let b2 = app
        .world
        .resource::<IdMap>()
        .and_then(|m| m.get("b2"))
        .expect("b2");
    assert_eq!(
        app.world
            .get::<Text>(b2)
            .map(|t| t.resolve(None).into_owned())
            .as_deref(),
        Some("V2")
    );
}

#[test]
fn cross_module_compose_call_forwards_runtime_arguments() {
    use mirvm::runtime::MirvmAppExt;

    let cc = mircc::Compiler::new();
    let provider = cc
        .compile_str(
            r#"
            #[compose(export)]
            pub fn tag_badge(code: i32, delta: i32) {
                ui! {
                    Text (id: "tag_lbl", capacity: 16, ${ format_args!("TAG#{}", code + delta) })
                }
            }
        "#,
        )
        .expect("compile provider with args");

    let consumer = cc
        .compile_str(
            r#"
            use module::tag_badge;

            #[compose(export)]
            pub fn consumer_root() {
                ui! {
                    Column () {
                        tag_badge (70, 7)
                    }
                }
            }
        "#,
        )
        .expect("compile consumer passing args");

    let mut app = App::headless(200, 80);
    let root = app.spawn_root().id();
    let _provider_id = app
        .load_module(&load_mrvm_mod(provider.mrvm_bytes))
        .expect("load provider")
        .id();
    let consumer_id = app
        .load_module(&load_mrvm_mod(consumer.mrvm_bytes))
        .expect("load consumer")
        .id();
    VmRuntime::mount(&mut app.world, root, consumer_id, "consumer_root", &[])
        .expect("mount consumer");
    app.step();

    let tag_e = app
        .world
        .resource::<IdMap>()
        .and_then(|m| m.get("tag_lbl"))
        .expect("tag_lbl");
    assert_eq!(
        app.world
            .get::<Text>(tag_e)
            .map(|t| t.resolve(None).into_owned())
            .as_deref(),
        Some("TAG#77")
    );
}

fn pack_mirx(mrvm: Vec<u8>) -> Vec<u8> {
    mirvm::ModulePackage::new(mrvm)
        .encode_mirx()
        .expect("package mirx")
}

fn load_mrvm_mod(mrvm: Vec<u8>) -> mirvm::Module {
    mirvm::Module::from_mirx(pack_mirx(mrvm)).expect("valid mirx module")
}

// --- Phase 5: Unified MirxModule Resource Architecture, Namespaces & In-Place Reload ---

#[test]
fn mirx_module_probe_and_non_ui_model_module_lifecycle() {
    use mirui::core::resource::ResourceManager;
    use mirvm::runtime::MirvmAppExt;
    use mirvm::{Module, ModuleLoader, ModuleResourcesPlugin};
    use std::cell::Cell;

    let cc = mircc::Compiler::new().with_module_name("engine_logic");
    let v1 = cc
        .compile_str(
            r#"
            #[model(export)]
            pub struct EngineState {
                #[observe]
                pub rpm: i32,
            }
            #[model]
            impl EngineState {
                pub fn new() -> Self { Self { rpm: 1000 } }
                pub fn boost(&mut self, delta: i32) { self.rpm += delta; }
            }
        "#,
        )
        .expect("compile pure-model v1");
    let v2 = cc
        .compile_str(
            r#"
            #[model(export)]
            pub struct EngineState {
                #[observe]
                pub rpm: i32,
                #[observe]
                pub gear: i32,
            }
            #[model]
            impl EngineState {
                pub fn new() -> Self { Self { rpm: 1000, gear: 3 } }
                pub fn boost(&mut self, delta: i32) { self.rpm += delta * 2; }
            }
        "#,
        )
        .expect("compile pure-model v2");

    // Probe without instantiating: confirms non-UI module is valid & introspectable!
    let v1_mirx = pack_mirx(v1.mrvm_bytes);
    let probed = Module::probe_mirx(&v1_mirx).expect("probe pure-model mirx");
    assert_eq!(probed.module_name.as_deref(), Some("engine_logic"));
    assert!(
        !probed.has_ui(),
        "pure model module must report has_ui=false"
    );
    assert!(probed.has_model("EngineState"));

    let rev = Rc::new(Cell::new(0u8));
    let rev_loader = Rc::clone(&rev);
    let b1: Rc<[u8]> = Rc::from(v1_mirx);
    let b2: Rc<[u8]> = Rc::from(pack_mirx(v2.mrvm_bytes));

    let mut app = App::headless(120, 80);
    app.add_plugin(ModuleResourcesPlugin::new().with_loader(move |modules| {
        let b1 = Rc::clone(&b1);
        let b2 = Rc::clone(&b2);
        let rev_loader = Rc::clone(&rev_loader);
        modules.add_probed_loader(ModuleLoader::new(move |token| {
            if token != "engine_logic" {
                return None;
            }
            match rev_loader.get() {
                0 => Some(Rc::clone(&b1)),
                _ => Some(Rc::clone(&b2)),
            }
        }));
    }));

    // Probe through ResourceManager<Module> before instantiation.
    let meta = app
        .world
        .resource::<ResourceManager<Module>>()
        .unwrap()
        .probe("engine_logic")
        .expect("probe via manager");
    assert!(!meta.has_ui());
    assert!(meta.has_model("EngineState"));

    let mod_id = app
        .module("engine_logic")
        .expect("instantiate non-UI module")
        .id();
    let slot_id = app
        .module_model_slot(mod_id, "EngineState")
        .expect("EngineState slot");
    assert_eq!(
        app.read_model_field(slot_id, "rpm"),
        Ok(mirvm::Val::i32(1000))
    );

    app.call_model_method(mod_id, slot_id, "boost", &[mirvm::Val::i32(500)])
        .expect("boost v1");
    assert_eq!(
        app.read_model_field(slot_id, "rpm"),
        Ok(mirvm::Val::i32(1500))
    );

    // Trigger hot reload through ResourceManager<Module>::reload(token).
    rev.set(1);
    app.reload_module_token("engine_logic")
        .expect("schedule reload");
    app.step();

    // Preserved `rpm = 1500` + migrated new default field `gear = 3`!
    assert_eq!(
        app.read_model_field(slot_id, "rpm"),
        Ok(mirvm::Val::i32(1500))
    );
    assert_eq!(
        app.read_model_field(slot_id, "gear"),
        Ok(mirvm::Val::i32(3))
    );
}

#[test]
fn module_resources_plugin_declarative_compose_and_failed_reload_preserves_state() {
    use mirvm::runtime::MirvmAppExt;
    use mirvm::{ModuleLoader, ModuleResourcesPlugin, mount};
    use std::cell::Cell;

    let cc = mircc::Compiler::new().with_module_name("pkg");
    let v1 = cc
        .compile_str(
            r#"
            #[model(export)]
            pub struct Counter { #[observe] pub n: i32 }
            #[model]
            impl Counter {
                pub fn new() -> Self { Self { n: 10 } }
                pub fn inc(&mut self) { self.n += 1; }
            }
            #[compose(export)]
            pub fn card(c: model!(Counter)) {
                ui! {
                    Text (id: "pkg_txt", capacity: 24, ${ format_args!("v1:{}", c.n()) })
                }
            }
        "#,
        )
        .expect("v1");
    let v2 = cc
        .compile_str(
            r#"
            #[model(export)]
            pub struct Counter { #[observe] pub n: i32 }
            #[model]
            impl Counter {
                pub fn new() -> Self { Self { n: 10 } }
                pub fn inc(&mut self) { self.n += 1; }
            }
            #[compose(export)]
            pub fn card(c: model!(Counter)) {
                ui! {
                    Text (id: "pkg_txt", capacity: 24, ${ format_args!("v2:{}", c.n()) })
                }
            }
        "#,
        )
        .expect("v2");

    let phase = Rc::new(Cell::new(0u8));
    let phase_loader = Rc::clone(&phase);
    let b1: Rc<[u8]> = Rc::from(pack_mirx(v1.mrvm_bytes));
    let bad: Rc<[u8]> = Rc::from(b"NOT_A_MIRX_PAYLOAD".as_slice());
    let b2: Rc<[u8]> = Rc::from(pack_mirx(v2.mrvm_bytes));

    let mut app = App::headless(200, 80);
    app.add_plugin(ModuleResourcesPlugin::new().with_loader(move |modules| {
        let b1 = Rc::clone(&b1);
        let bad = Rc::clone(&bad);
        let b2 = Rc::clone(&b2);
        let phase_loader = Rc::clone(&phase_loader);
        modules.add_probed_loader(ModuleLoader::new(move |token| {
            if token != "pkg" {
                return None;
            }
            match phase_loader.get() {
                0 => Some(Rc::clone(&b1)),
                1 => Some(Rc::clone(&bad)),
                _ => Some(Rc::clone(&b2)),
            }
        }));
    }));

    #[compose]
    fn host_shell() -> Entity {
        ui! {
            Column () {
                mount ("pkg::card")
            }
        }
    }

    let root = app.spawn_root().id();
    app.compose(root, host_shell());
    app.step();

    let read_txt = |app: &App<_, _>| {
        let e = app.world.resource::<IdMap>()?.get("pkg_txt")?;
        app.world
            .get::<Text>(e)
            .map(|t| t.resolve(None).into_owned())
    };
    assert_eq!(read_txt(&app).as_deref(), Some("v1:10"));

    let mod_id = app.module("pkg").expect("pkg module_id").id();
    let slot_id = app
        .module_model_slot(mod_id, "Counter")
        .expect("Counter slot");
    app.call_model_method(mod_id, slot_id, "inc", &[])
        .expect("inc");
    app.step();
    assert_eq!(read_txt(&app).as_deref(), Some("v1:11"));

    // Corrupt reload: ResourceManager keeps cached v1 and UI/state remain untouched!
    phase.set(1);
    app.reload_module_token("pkg").expect("schedule bad reload");
    app.step();
    assert_eq!(read_txt(&app).as_deref(), Some("v1:11"));

    // Valid v2 reload: ResourceManager::reload auto-clears failed state and publishes v2!
    phase.set(2);
    app.reload_module_token("pkg").expect("schedule v2 reload");
    app.step();
    assert_eq!(read_txt(&app).as_deref(), Some("v2:11"));
}

#[test]
fn dual_mirx_same_compose_name_namespace_isolation_ambiguity_and_unload_safety() {
    use mirvm::error::VmError;
    use mirvm::mount;
    use mirvm::runtime::MirvmAppExt;

    let alpha = mircc::Compiler::new()
        .with_module_name("alpha")
        .compile_str(
            r#"
            #[compose(export)]
            pub fn panel() {
                ui! {
                    Text (id: "alpha_txt", "FROM_ALPHA")
                }
            }
        "#,
        )
        .expect("compile alpha");

    let beta = mircc::Compiler::new()
        .with_module_name("beta")
        .compile_str(
            r#"
            #[compose(export)]
            pub fn panel() {
                ui! {
                    Text (id: "beta_txt", "FROM_BETA")
                }
            }
        "#,
        )
        .expect("compile beta");

    // Cross-module .mirx using standard Rust `use` to disambiguate `alpha::panel` vs `beta::panel`!
    let consumer_qualified = mircc::Compiler::new()
        .with_module_name("consumer")
        .compile_str(
            r#"
            use alpha::panel as alpha_panel;
            use beta::panel as beta_panel;

            #[compose(export)]
            pub fn combined() {
                ui! {
                    Column () {
                        alpha_panel ()
                        beta_panel ()
                    }
                }
            }
        "#,
        )
        .expect("compile qualified consumer");

    // A `panel` the host does not provide, which two modules export -> must fail with AmbiguousImport!
    let consumer_ambiguous = mircc::Compiler::new()
        .with_module_name("bad_consumer")
        .compile_str(
            r#"
            use app::panel;

            #[compose(export)]
            pub fn bad_combined() {
                ui! {
                    Column () {
                        panel ()
                    }
                }
            }
        "#,
        )
        .expect("compile ambiguous consumer");

    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();
    let alpha_id = app
        .load_module(&load_mrvm_mod(alpha.mrvm_bytes))
        .expect("load alpha")
        .id();
    let beta_id = app
        .load_module(&load_mrvm_mod(beta.mrvm_bytes))
        .expect("load beta")
        .id();

    // Namespace lookups succeed independently; bare lookup reports AmbiguousImport!
    assert_eq!(
        VmRuntime::resolve_compose_module(&app.world, Some("alpha"), "panel"),
        Ok(Some(alpha_id))
    );
    assert_eq!(
        VmRuntime::resolve_compose_module(&app.world, Some("beta"), "panel"),
        Ok(Some(beta_id))
    );
    assert_eq!(
        VmRuntime::resolve_compose_module(&app.world, None, "panel"),
        Err(VmError::AmbiguousImport)
    );

    // Qualified cross-module .mirx mounts both without collision!
    let consumer_id = app
        .load_module(&load_mrvm_mod(consumer_qualified.mrvm_bytes))
        .expect("load consumer")
        .id();
    VmRuntime::mount(&mut app.world, root, consumer_id, "combined", &[])
        .expect("mount qualified consumer");
    app.step();

    let text_of = |app: &App<_, _>, id: &str| {
        let e = app.world.resource::<IdMap>()?.get(id)?;
        app.world
            .get::<Text>(e)
            .map(|t| t.resolve(None).into_owned())
    };
    assert_eq!(text_of(&app, "alpha_txt").as_deref(), Some("FROM_ALPHA"));
    assert_eq!(text_of(&app, "beta_txt").as_deref(), Some("FROM_BETA"));

    // Bare ambiguous cross-module .mirx explicitly returns Err(VmError::AmbiguousImport).
    let bad_id = app
        .load_module(&load_mrvm_mod(consumer_ambiguous.mrvm_bytes))
        .expect("load bad consumer")
        .id();
    assert_eq!(
        VmRuntime::mount(&mut app.world, root, bad_id, "bad_combined", &[]),
        Err(VmError::AmbiguousImport)
    );

    // Unload consumer (releasing its old `alpha_txt` node) and beta;
    // alpha's export stays intact and bare lookup now uniquely resolves alpha!
    assert!(app.unload_module(consumer_id));
    assert!(app.unload_module(beta_id));
    assert_eq!(
        VmRuntime::resolve_compose_module(&app.world, Some("beta"), "panel"),
        Ok(None)
    );
    assert_eq!(
        VmRuntime::resolve_compose_module(&app.world, Some("alpha"), "panel"),
        Ok(Some(alpha_id))
    );
    assert_eq!(
        VmRuntime::resolve_compose_module(&app.world, None, "panel"),
        Ok(Some(alpha_id))
    );

    // Host declarative `mirvm::compose("alpha::panel")` works cleanly inside `ui!`.
    #[compose]
    fn host_mount_alpha() -> Entity {
        ui! {
            Column () {
                mount ("alpha::panel")
            }
        }
    }
    app.compose(root, host_mount_alpha());
    app.step();
    assert_eq!(text_of(&app, "alpha_txt").as_deref(), Some("FROM_ALPHA"));
}

#[test]
fn same_module_multi_instance_isolation_via_instance_target() {
    use mirvm::error::VmError;
    use mirvm::mount;
    use mirvm::runtime::MirvmAppExt;

    let compiled = mircc::Compiler::new()
        .with_module_name("dup_counter")
        .compile_str(
            r#"
            #[model(export)]
            pub struct Counter { #[observe] pub v: i32 }
            #[model]
            impl Counter {
                pub fn new() -> Self { Self { v: 1 } }
                pub fn add(&mut self, d: i32) { self.v += d; }
            }
            #[compose(export)]
            pub fn view(c: model!(Counter)) {
                ui! {
                    Text (capacity: 16, ${ format_args!("V={}", c.v()) })
                }
            }
        "#,
        )
        .expect("compile counter");
    let mirx_mod = load_mrvm_mod(compiled.mrvm_bytes);

    let mut app = App::headless(200, 80);
    let root = app.spawn_root().id();
    let m1 = app.load_module(&mirx_mod).expect("inst 1").id();
    let m2 = app.load_module(&mirx_mod).expect("inst 2").id();

    // Two live instances of the same namespace -> namespace lookup reports AmbiguousImport!
    assert_eq!(
        VmRuntime::resolve_compose_module(&app.world, Some("dup_counter"), "view"),
        Err(VmError::AmbiguousImport)
    );

    // Instance targets `(m1, "view")` & `(m2, "view")` mount cleanly with isolated state!
    let e1 = app.compose(root, mount((m1, "view")));
    let e2 = app.compose(root, mount((m2, "view")));
    let s1 = app.module_model_slot(m1, "Counter").expect("m1 Counter");
    let s2 = app.module_model_slot(m2, "Counter").expect("m2 Counter");
    app.call_model_method(m1, s1, "add", &[mirvm::Val::i32(41)])
        .expect("add m1");
    app.call_model_method(m2, s2, "add", &[mirvm::Val::i32(6)])
        .expect("add m2");
    app.step();

    assert_eq!(
        app.world
            .get::<Text>(e1)
            .map(|t| t.resolve(None).into_owned())
            .as_deref(),
        Some("V=42")
    );
    assert_eq!(
        app.world
            .get::<Text>(e2)
            .map(|t| t.resolve(None).into_owned())
            .as_deref(),
        Some("V=7")
    );
}

#[test]
fn mid_sibling_in_place_hot_reload_and_dead_parent_cleanup() {
    use mirui::ui::{Children, despawn_subtree};
    use mirvm::mount;
    use mirvm::runtime::MirvmAppExt;

    let cc = mircc::Compiler::new().with_module_name("mid_strip");
    let v1 = cc
        .compile_str(
            r#"
            #[compose(export)]
            pub fn strip() {
                ui! {
                    Text ("STRIP_V1")
                }
            }
        "#,
        )
        .expect("v1");
    let v2 = cc
        .compile_str(
            r#"
            #[compose(export)]
            pub fn strip() {
                ui! {
                    Text ("STRIP_V2")
                }
            }
        "#,
        )
        .expect("v2");

    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();
    let mod_id = app
        .load_module(&load_mrvm_mod(v1.mrvm_bytes))
        .expect("load v1")
        .id();

    #[compose]
    fn ordered_shell() -> Entity {
        ui! {
            Column (id: "ordered_col") {
                Text ("HEADER")
                mount ("mid_strip::strip")
                Text ("FOOTER")
            }
        }
    }
    app.compose(root, ordered_shell());

    // Mount a second copy into a transient container that we'll despawn before reload.
    #[compose]
    fn transient_box() -> Entity {
        ui! {
            Column (id: "transient_col") {
                mount ("mid_strip::strip")
            }
        }
    }
    let transient = app.compose(root, transient_box());
    app.step();

    assert_eq!(
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .active_mount_count(),
        2
    );

    let ordered_col = app
        .world
        .resource::<IdMap>()
        .and_then(|m| m.get("ordered_col"))
        .expect("ordered_col");
    let child_texts = |app: &App<_, _>| -> Vec<String> {
        app.world
            .get::<Children>(ordered_col)
            .unwrap()
            .0
            .iter()
            .map(|&e| {
                app.world
                    .get::<Text>(e)
                    .map(|t| t.resolve(None).into_owned())
                    .unwrap_or_default()
            })
            .collect()
    };
    assert_eq!(child_texts(&app), vec!["HEADER", "STRIP_V1", "FOOTER"]);

    // Despawn transient parent, then hot-reload:
    // 1. Mid-sibling must stay strictly between HEADER and FOOTER.
    // 2. Dead-parent mount must be pruned cleanly (active_mount_count == 1).
    despawn_subtree(&mut app.world, transient);
    app.reload_module(mod_id, &load_mrvm_mod(v2.mrvm_bytes))
        .expect("reload v2");
    app.step();

    assert_eq!(child_texts(&app), vec!["HEADER", "STRIP_V2", "FOOTER"]);
    assert_eq!(
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .active_mount_count(),
        1
    );
}

#[test]
fn bindgen_emits_compilable_typed_module_bindings() {
    let compiled = mircc::Compiler::new()
        .with_module_name("meter_pkg")
        .compile_str(
            r#"
            #[model(export)]
            pub struct Meter { #[observe] pub level: i32 }
            #[model]
            impl Meter {
                pub fn new() -> Self { Self { level: 5 } }
                pub fn bump(&mut self, delta: i32) { self.level += delta; }
            }
            #[compose(export)]
            pub fn gauge(scale: i32) {
                ui! {
                    Text (capacity: 16, ${ format_args!("S={}", scale) })
                }
            }
            #[system(export)]
            fn Pulse(meter: model!(Meter)) { meter.bump(1); }

            #[system]
            fn private_system() {}

            #[animate(component = Widen, export)]
            fn widen(value: motion!(), style: component!(mut Style)) {
                style.layout.width = Dimension::Px(value);
            }

            #[timer(every = 16, export)]
            fn tick() {}

            #[install(export)]
            fn setup(app: &mut Setup<'_>) {
                app.add_timer(tick::timer());
            }
        "#,
        )
        .expect("compile meter_pkg");

    let bind = &compiled.bind_rs;
    assert!(bind.contains("pub const MODULE_NAME: &str = \"meter_pkg\";"));
    assert!(bind.contains("pub fn gauge(scale: i32) -> impl FnOnce(&mut UiScope<'_>) -> Entity"));
    assert!(
        bind.contains("pub fn gauge(&self, scale: i32) -> impl FnOnce(&mut UiScope<'_>) -> Entity")
    );
    assert!(bind.contains("pub fn from_mirx<"));
    assert!(bind.contains("pub fn from_token<"));
    assert!(bind.contains("__mirvm_app.load_module(module)"));
    assert!(bind.contains("__mirvm_app.call_model_method("));
    assert!(bind.contains("pub fn handle(&self) -> &ModuleHandle"));
    assert!(bind.contains("pub fn module_id(&self) -> ModuleId"));
    assert!(bind.contains("pub fn pulse_system(&self)"));
    assert!(bind.contains("pub fn tick_timer(&self)"));
    assert!(bind.contains("pub fn widen_system(&self)"));
    assert!(bind.contains("pub fn install<B: Surface"));
    assert!(!bind.contains("private_system"));
    assert!(!bind.contains("_into_id"));

    let meta = load_mrvm_mod(compiled.mrvm_bytes).meta();
    assert!(meta.has_system("Pulse"));
    assert!(meta.has_system("Widen"));
    assert!(meta.has_timer("tick"));
    assert!(meta.has_install("setup"));
    assert!(!meta.has_system("private_system"));
    assert!(!meta.has_timer("Pulse"));
    assert!(!meta.has_install("gauge"));

    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    let fixture = repo
        .join(".task")
        .join(format!("mircc-bindgen-{}", std::process::id()));
    std::fs::create_dir_all(fixture.join("src")).unwrap();
    std::fs::write(
        fixture.join("Cargo.toml"),
        format!(
            r#"[package]
name = "mircc-bindgen-check"
version = "0.0.0"
edition = "2024"

[workspace]

[dependencies]
mirui = {{ path = {:?}, features = ["std"] }}
mirvm = {{ path = {:?}, features = ["std"] }}
"#,
            repo,
            repo.join("mirvm"),
        ),
    )
    .unwrap();
    std::fs::copy(repo.join("Cargo.lock"), fixture.join("Cargo.lock")).unwrap();
    std::fs::write(fixture.join("src/bindings.rs"), bind).unwrap();
    std::fs::write(
        fixture.join("src/lib.rs"),
        r#"
mod bindings;
use mirui::app::{App, RendererFactory};
use mirui::ecs::Entity;
use mirui::surface::Surface;
use mirvm::VmError;

pub fn exercise<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    root: Entity,
    hud: &bindings::Module,
) -> Result<(), VmError> {
    app.compose(root, hud.gauge(2));
    app.add_system(hud.pulse_system()?);
    app.add_system(hud.widen_system()?);
    app.add_timer(hud.tick_timer()?);
    hud.install(app)
}
"#,
    )
    .unwrap();
    let output =
        std::process::Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .args(["check", "--offline", "--manifest-path"])
            .arg(fixture.join("Cargo.toml"))
            .arg("--target-dir")
            .arg(repo.join(".task/mircc-bindgen-target"))
            .output()
            .expect("check generated bindings");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn declarative_mount_accepts_direct_native_rust_arguments_without_val() {
    use mirui::types::Fixed;
    use mirvm::mount;
    use mirvm::runtime::MirvmAppExt;

    let compiled = mircc::Compiler::new()
        .with_new_pipeline()
        .with_module_name("metrics")
        .compile_str(
            r#"
            #[compose(export)]
            pub fn metric_badge(code: i32, ratio: Fixed, active: bool) {
                ui! {
                    Text (
                        capacity: 32,
                        ${ format_args!("C={} R={:.1} ON={}", code, ratio, active) }
                    )
                }
            }
        "#,
        )
        .expect("compile metrics");

    let mut app = App::headless(200, 80);
    let root = app.spawn_root().id();
    let mod_id = app
        .load_module(&load_mrvm_mod(compiled.mrvm_bytes))
        .expect("load metrics")
        .id();

    // Pass native Rust values (`i32`, `Fixed`, `bool`) directly — ZERO `Val::*` constructors!
    #[compose]
    fn host_view(mod_id: mirvm::ModuleId) -> Entity {
        ui! {
            Column () {
                mount (("metrics::metric_badge", 7, Fixed::from_f32(1.5), true))
                mount ((mod_id, "metric_badge", 9, Fixed::from_f32(2.5), false))
            }
        }
    }
    let col = app.compose(root, host_view(mod_id));
    app.step();

    let children = &app.world.get::<mirui::ui::Children>(col).unwrap().0;
    assert_eq!(children.len(), 2);
    let t0 = app
        .world
        .get::<Text>(children[0])
        .unwrap()
        .resolve(None)
        .into_owned();
    let t1 = app
        .world
        .get::<Text>(children[1])
        .unwrap()
        .resolve(None)
        .into_owned();
    let native = |code: i32, ratio: f32, active: bool| {
        format!("C={} R={:.1} ON={}", code, Fixed::from_f32(ratio), active)
    };
    assert_eq!(t0, native(7, 1.5, true));
    assert_eq!(t1, native(9, 2.5, false));
    assert_eq!(t0, "C=7 R=1.5 ON=true");
}

#[test]
fn hot_reload_migrates_prepended_models_options_enums_const_strings_and_rolls_back_compose_traps() {
    use mirvm::{MirvmAppExt, Val};

    let compile = |src: &str| {
        let out = mircc::Compiler::new()
            .with_new_pipeline()
            .with_module_name("mig")
            .compile_str(src)
            .expect("compile");
        load_mrvm_mod(out.mrvm_bytes)
    };

    let v1 = r#"
        #[derive(Clone, Copy, PartialEq)]
        pub enum DriveMode { Eco, Sport, Boost }

        #[model(export)]
        pub struct Telemetry {
            #[observe] pub rpm: i32,
            #[observe] pub mode: DriveMode,
            #[observe] pub status: &'static str,
            #[observe] pub flag: i32,
            #[observe] pub opt_num: Option<i32>,
        }

        #[model]
        impl Telemetry {
            pub fn new() -> Self {
                Self {
                    rpm: 4800,
                    mode: DriveMode::Eco,
                    status: "Idle",
                    flag: 42,
                    opt_num: None,
                }
            }
            pub fn engage(&mut self) {
                self.rpm = 6200;
                self.mode = DriveMode::Sport;
                self.status = "Running";
            }
            pub fn is_sport(&self) -> bool {
                self.mode == DriveMode::Sport
            }
        }

        #[compose(export)]
        pub fn panel(state: model!(Telemetry)) -> Entity {
            ui! {
                Text (id: "banner", capacity: 32, ${ state.status() })
            }
        }
    "#;

    let mut app = App::headless(120, 40);
    app.with_default_widgets();
    let root = app.spawn_root().id();
    let hud = app.load_module(&compile(v1)).unwrap();
    let slot = app.module_model_slot(&hud, "Telemetry").unwrap();
    app.compose(root, hud.mount("panel"));
    app.call_model_method(&hud, slot, "engage", &[]).unwrap();
    app.step();

    let banner = |app: &App<_>| {
        let e = app.world.find_by_id("banner").unwrap();
        app.world.get::<Text>(e).unwrap().resolve(None).into_owned()
    };
    assert_eq!(banner(&app), "Running");
    assert_eq!(
        app.call_model_method(&hud, slot, "is_sport", &[]).unwrap(),
        Val::bool(true)
    );

    // V2:
    // - Prepend a new `#[model]` (`Config`) above `Telemetry` (must NOT steal `Telemetry`'s slot!)
    // - Prepend a new `enum` (`Extra`) above `DriveMode` (shifts `DriveMode` type_id 0 -> 1)
    // - Change `flag: i32` -> `flag: Option<bool>` and `opt_num: Option<i32>` -> `opt_num: i32`
    // - Keep `status: &'static str` (must preserve `"Running"`, NOT reset to `"Idle"`!)
    let v2 = r#"
        pub enum Extra { A, B }
        #[derive(Clone, Copy, PartialEq)]
        pub enum DriveMode { Eco, Sport, Boost }

        #[model(export)]
        pub struct Config {
            pub level: i32,
        }
        #[model]
        impl Config {
            pub fn new() -> Self { Self { level: 9 } }
        }

        #[model(export)]
        pub struct Telemetry {
            #[observe] pub rpm: i32,
            #[observe] pub mode: DriveMode,
            #[observe] pub status: &'static str,
            #[observe] pub flag: Option<bool>,
            #[observe] pub opt_num: i32,
        }

        #[model]
        impl Telemetry {
            pub fn new() -> Self {
                Self {
                    rpm: 4800,
                    mode: DriveMode::Eco,
                    status: "Idle",
                    flag: None,
                    opt_num: 7,
                }
            }
            pub fn is_sport(&self) -> bool {
                self.mode == DriveMode::Sport
            }
            pub fn check_migrated_options(&self) -> i32 {
                let a = if let Some(b) = self.flag {
                    if b { 100 } else { 50 }
                } else {
                    1
                };
                a + self.opt_num
            }
        }

        #[compose(export)]
        pub fn panel(state: model!(Telemetry)) -> Entity {
            ui! {
                Text (id: "banner", capacity: 32, ${ state.status() })
            }
        }
    "#;

    app.reload_module(&hud, &compile(v2)).unwrap();
    app.step();

    // `Telemetry` kept its original `ModelSlotId` & live rpm = 6200!
    assert_eq!(app.module_model_slot(&hud, "Telemetry"), Some(slot));
    assert_eq!(app.read_model_field(slot, "rpm").unwrap(), Val::i32(6200));
    // Live ConstStr `"Running"` survived hot reload!
    assert_eq!(banner(&app), "Running");
    // Enum `type_id` was remapped so `== DriveMode::Sport` stays `true`!
    assert_eq!(
        app.call_model_method(&hud, slot, "is_sport", &[]).unwrap(),
        Val::bool(true)
    );
    // Incompatible `Option<T>` migrations reset cleanly to defaults (`None` -> 1, `opt_num` -> 7 => 8) with ZERO trap!
    assert_eq!(
        app.call_model_method(&hud, slot, "check_migrated_options", &[])
            .unwrap(),
        Val::i32(8)
    );

    // V3: runtime compose trap (`1 / 0`) inside `panel()` MUST roll back atomically and keep V2 UI & state live!
    let v3_trap = v2.replace(
        "pub fn panel(state: model!(Telemetry)) -> Entity {",
        "pub fn panel(state: model!(Telemetry)) -> Entity {\n            let _boom = 1 / (state.rpm() - state.rpm());",
    );
    assert!(app.reload_module(&hud, &compile(&v3_trap)).is_err());
    app.step();
    assert_eq!(app.read_model_field(slot, "rpm").unwrap(), Val::i32(6200));
    assert_eq!(banner(&app), "Running");
}
