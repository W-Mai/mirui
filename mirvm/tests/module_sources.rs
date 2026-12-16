#![cfg(feature = "std")]

use mirui::app::{App, plugins::ResourcePlugin};
use mirui::core::cache::HasSize;
use mirui::core::resource::{
    AssetBuffer, AssetReader, ReadComplete, ReadPosition, ReadProgress, ResourceManager,
    SourceAccess, SourceConsistency, SourceInfo,
};
use mirui::surface::framebuf::FramebufSurface;
use mirui::types::PhysicalRect;
use mirvm::format::{FunctionFlags, Inst, ModuleBuilder, Op};
use mirvm::{
    Module, ModuleLoader, ModulePackage, ModuleResourcesPlugin, VerifyLimits, VmError, VmRuntime,
};
use std::future::{Ready, ready};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

type TestApp = App<FramebufSurface<fn(&[u8], PhysicalRect)>>;

fn package(name: &str) -> Vec<u8> {
    let mut builder = ModuleBuilder::new().with_module_name(name);
    builder.add_function(
        "value",
        FunctionFlags::NONE,
        0,
        0,
        1,
        vec![Inst::op(Op::PushUnit), Inst::op(Op::ReturnVal)],
    );
    ModulePackage::new(builder.encode()).encode_mirx().unwrap()
}

struct Source {
    data: Arc<Vec<u8>>,
    mapped: bool,
}

impl AssetReader for Source {
    type Read = Ready<ReadComplete>;

    fn info(&self) -> SourceInfo {
        SourceInfo {
            len: Some(self.data.len() as u64),
            access: SourceAccess::Random,
            consistency: SourceConsistency::Stable,
        }
    }

    fn mapped(&self) -> Option<&[u8]> {
        self.mapped.then_some(self.data.as_slice())
    }

    fn read(&self, position: ReadPosition, mut buffer: AssetBuffer) -> Self::Read {
        assert!(!self.mapped, "a mapping must not submit reads");
        let ReadPosition::At(offset) = position else {
            panic!("random access reader")
        };
        let data = &self.data[offset as usize..];
        let filled = data.len().min(buffer.len());
        buffer.as_mut_slice()[..filled].copy_from_slice(&data[..filled]);
        ready(ReadComplete {
            buffer,
            result: Ok(ReadProgress {
                filled,
                eof: filled == data.len(),
            }),
        })
    }
}

fn app(data: Arc<Vec<u8>>, opens: Arc<AtomicUsize>, mapped: bool, limit: usize) -> TestApp {
    let mut app: TestApp = App::headless(8, 8);
    app.add_plugin(
        ModuleResourcesPlugin::new()
            .with_source("objects", |t| Some(t.to_owned().into()))
            .with_max_source_bytes(limit),
    );
    app.add_plugin(ResourcePlugin::new().with_source("objects", move |_| {
        opens.fetch_add(1, Ordering::Relaxed);
        ready(Ok(Source {
            data: data.clone(),
            mapped,
        }))
    }));
    app.tick();
    app
}

#[test]
fn probe_then_load_uses_one_open_version_and_a_mapping_outlives_its_manager() {
    for mapped in [true, false] {
        let data = Arc::new(package("revision"));
        let opens = Arc::new(AtomicUsize::new(0));
        let weak = Arc::downgrade(&data);
        let addr = data.as_ptr();
        let len = data.len();
        let app = app(data, opens.clone(), mapped, len);
        let modules = app.world.resource::<ResourceManager<Module>>().unwrap();
        assert!(modules.probe("app").is_some());
        let module = modules.resolve("app");
        assert_eq!(module.module_name(), Some("revision"));
        assert_eq!(module.raw_bytes().as_ptr() == addr, mapped);
        assert_eq!(module.cache_size() < len, mapped);
        assert_eq!(opens.load(Ordering::Relaxed), 1);
        modules.remove_token("app");
        drop(app);
        assert_eq!(module.module_name(), Some("revision"));
        assert_eq!(weak.upgrade().is_some(), mapped);
        drop(module);
        assert!(weak.upgrade().is_none());
    }
}

#[test]
fn source_and_token_loaders_apply_the_same_limit_before_probe_and_load() {
    let data = Arc::new(package("too large"));
    let limit = data.len() - 1;
    for mapped in [true, false] {
        let app = app(data.clone(), Arc::default(), mapped, limit);
        let modules = app.world.resource::<ResourceManager<Module>>().unwrap();
        assert!(modules.probe("over").is_none());
        assert!(modules.resolve("load").is_empty());
    }
    let mut app: TestApp = App::headless(8, 8);
    app.add_plugin(
        ModuleResourcesPlugin::new()
            .with_byte_loader(|_| Some(Ok::<_, String>(package("too large"))))
            .with_max_source_bytes(limit),
    );
    let modules = app.world.resource::<ResourceManager<Module>>().unwrap();
    assert!(modules.probe("over").is_none());
    assert!(modules.resolve("load").is_empty());
}

#[test]
fn token_promotion_does_not_refetch_or_bypass_a_stricter_runtime() {
    let mut app: TestApp = App::headless(8, 8);
    let calls = Arc::new(AtomicUsize::new(0));
    let count = calls.clone();
    app.add_plugin(
        ModuleResourcesPlugin::new()
            .with_verify_limits(VerifyLimits {
                max_function_instructions: 1,
                ..Default::default()
            })
            .with_loader(move |modules| {
                modules.add_probed_loader(ModuleLoader::new(move |_| {
                    let n = count.fetch_add(1, Ordering::Relaxed);
                    Some(package(if n == 0 { "first" } else { "second" }))
                }));
            }),
    );
    let modules = app.world.resource::<ResourceManager<Module>>().unwrap();
    assert!(modules.probe("k").is_some());
    let loaded = modules.resolve("k");
    assert_eq!(loaded.module_name(), Some("first"));
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert!(matches!(
        VmRuntime::instantiate_module(&mut app.world, &loaded),
        Err(VmError::Verify(_))
    ));
}

#[test]
fn removing_a_probed_token_releases_the_mapping_and_reopens_on_next_request() {
    let data = Arc::new(package("first"));
    let opens = Arc::new(AtomicUsize::new(0));
    let app = app(data.clone(), opens.clone(), true, data.len());
    let modules = app.world.resource::<ResourceManager<Module>>().unwrap();
    let baseline = Arc::strong_count(&data);
    let meta = modules.probe("rev").unwrap();
    assert!(meta.cache_size() >= size_of_val(&meta) + "first".len());
    assert!(Arc::strong_count(&data) > baseline);
    modules.remove_token("rev");
    assert_eq!(Arc::strong_count(&data), baseline);
    assert!(!modules.resolve("rev").is_empty());
    assert_eq!(opens.load(Ordering::Relaxed), 2);
}

#[test]
fn installing_a_loader_preserves_the_host_policy_and_checks_custom_loads() {
    let mut app: TestApp = App::headless(8, 8);
    let policy = VerifyLimits {
        max_function_instructions: 1,
        ..Default::default()
    };
    app.world
        .insert_resource(VmRuntime::new().with_verify_limits(policy));
    app.add_plugin(
        ModuleResourcesPlugin::new().with_byte_loader(|_| Some(Ok::<_, String>(package("sample")))),
    );
    assert_eq!(app.world.resource::<VmRuntime>().unwrap().limits, policy);
    let modules = app.world.resource::<ResourceManager<Module>>().unwrap();
    assert!(modules.probe("sample").is_none());

    let mut app: TestApp = App::headless(8, 8);
    app.add_plugin(
        ModuleResourcesPlugin::new()
            .with_max_source_bytes(1)
            .with_loader(|manager| {
                manager.add_loader(ModuleLoader::new(|_| Some(package("custom"))));
            }),
    );
    assert!(ModuleResourcesPlugin::resolve_module_id(&mut app.world, "custom").is_none());
}
