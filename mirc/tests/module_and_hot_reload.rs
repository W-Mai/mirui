use std::rc::Rc;
use std::time::Instant;

use mirui::prelude::*;
use mirui::ui::IdMap;
use mirui::ui::widgets::Text;
use mirvm::hot_reload::HotReloader;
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
    let pkg_b = mirc::compile_str(pkg_b_src, &Default::default()).expect("compile pkg B");

    // Package A: independent `.mirx` invoking BOTH `host_banner()` (host AOT) and `shared_badge()` (pkg B .mirx)
    let pkg_a_src = r#"
        #[compose(export)]
        pub fn main_view() {
            ui! {
                Column {
                    host_banner()
                    shared_badge()
                    Text (id: "local_a", "LOCAL_A")
                }
            }
        }
    "#;
    let pkg_a = mirc::compile_str(pkg_a_src, &Default::default()).expect("compile pkg A");

    let mut app = App::headless(240, 120);
    let root = app.spawn_root().id();
    VmRuntime::ensure_installed(&mut app.world);
    app.world
        .resource_mut::<VmRuntime>()
        .unwrap()
        .registry
        .register_host_compose(HostBannerBridge);

    // Load Package B first (registers `shared_badge` export), then Package A!
    let _mod_b = VmRuntime::load_mirx(&mut app.world, Rc::from(pkg_b.mirx_bytes)).expect("load B");
    let mod_a = VmRuntime::load_mirx(&mut app.world, Rc::from(pkg_a.mirx_bytes)).expect("load A");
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

    let out_v1 = mirc::compile_file(&src_path, &Default::default()).expect("compile v1");
    let bump_fn = out_v1.summary.models[0].methods[0].fn_idx;

    let mut app = App::headless(200, 80);
    let root = app.spawn_root().id();
    let module_id =
        VmRuntime::load_mirx(&mut app.world, Rc::from(out_v1.mirx_bytes)).expect("load v1");
    VmRuntime::mount(&mut app.world, root, module_id, "view", &[]).expect("mount v1");
    app.step();

    // Mutate state to 9
    for _ in 0..9 {
        VmRuntime::call(
            &mut app.world,
            module_id,
            mirvm::runtime::FnId(bump_fn),
            &[],
        )
        .expect("bump");
    }
    mirui::core::reactive::flush_signal_dirty(&mut app.world);

    let mut reloader = HotReloader::new();
    reloader.watch_source(module_id, &src_path, |p| {
        mirc::compile_file(p, &Default::default())
            .map(|o| o.mirx_bytes)
            .map_err(|e| e.to_string())
    });

    // No change yet -> 0 reloads
    let r0 = reloader.poll(&mut app.world);
    assert!(r0.reloaded.is_empty() && r0.errors.is_empty());

    // Edit file to v2 with a different length + prefix and measure reload latency
    let v2 = v1.replace("v1:{:02}", "v2-hot:{:02}");
    std::fs::write(&src_path, v2).expect("write v2");

    let t0 = Instant::now();
    let r1 = reloader.poll(&mut app.world);
    let elapsed = t0.elapsed();
    assert_eq!(r1.reloaded, vec![module_id]);
    assert!(r1.errors.is_empty());
    app.step();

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
    std::fs::write(&src_path, "pub fn bad() { unsafe {} }").expect("write invalid");
    let r2 = reloader.poll(&mut app.world);
    assert!(r2.reloaded.is_empty());
    assert_eq!(r2.errors.len(), 1);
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
    let provider_v1 = mirc::compile_str(
        r#"
            #[compose(export)]
            pub fn badge_v1() {
                ui! { Text (id: "b1", "V1") }
            }
        "#,
        &Default::default(),
    )
    .expect("compile provider v1");

    let provider_v2 = mirc::compile_str(
        r#"
            #[compose(export)]
            pub fn badge_v2() {
                ui! { Text (id: "b2", "V2") }
            }
        "#,
        &Default::default(),
    )
    .expect("compile provider v2");

    let consumer = mirc::compile_str(
        r#"
            #[compose(export)]
            pub fn host_slot() {
                ui! {
                    Column {
                        badge_v2()
                    }
                }
            }
        "#,
        &Default::default(),
    )
    .expect("compile consumer");

    let mut app = App::headless(200, 80);
    let root = app.spawn_root().id();
    let provider_id =
        VmRuntime::load_mirx(&mut app.world, Rc::from(provider_v1.mirx_bytes)).expect("load v1");
    {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        assert_eq!(
            rt.registry.find_module_compose("badge_v1"),
            Some(provider_id)
        );
        assert_eq!(rt.registry.find_module_compose("badge_v2"), None);
    }

    VmRuntime::reload_mirx(
        &mut app.world,
        provider_id,
        Rc::from(provider_v2.mirx_bytes),
    )
    .expect("reload provider to v2");
    {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        assert_eq!(rt.registry.find_module_compose("badge_v1"), None);
        assert_eq!(
            rt.registry.find_module_compose("badge_v2"),
            Some(provider_id)
        );
    }

    let consumer_id =
        VmRuntime::load_mirx(&mut app.world, Rc::from(consumer.mirx_bytes)).expect("load consumer");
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

    let provider = mirc::compile_str(
        r#"
            #[compose(export)]
            pub fn tag_badge(code: i32, delta: i32) {
                ui! {
                    Text (id: "tag_lbl", capacity: 16, ${ format_args!("TAG#{}", code + delta) })
                }
            }
        "#,
        &Default::default(),
    )
    .expect("compile provider with args");

    let consumer = mirc::compile_str(
        r#"
            #[compose(export)]
            pub fn consumer_root() {
                ui! {
                    Column {
                        tag_badge(70, 7)
                    }
                }
            }
        "#,
        &Default::default(),
    )
    .expect("compile consumer passing args");

    let mut app = App::headless(200, 80);
    let root = app.spawn_root().id();
    let _provider_id = app
        .load_mirx(Rc::from(provider.mirx_bytes))
        .expect("load provider");
    let consumer_id = app
        .load_mirx(Rc::from(consumer.mirx_bytes))
        .expect("load consumer");
    app.mount_mirx(root, consumer_id, "consumer_root", &[])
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
