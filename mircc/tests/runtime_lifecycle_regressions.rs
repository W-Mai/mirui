//! Targeted regression tests for VM runtime memory lifecycle, hot-reload
//! reachability, local component / command batch ownership, and 0-child
//! described native `#[compose(export)]` prop cleanup.

mod support;

use std::cell::RefCell;

use mircc::Compiler;
use mirui::app::App;
use mirui::ui::Children;
use mirvm::runtime::{MirvmAppExt, VmLimits, VmRuntime};
use mirvm::{Module, Val};
use support::Headless;

// ---------------------------------------------------------------------------
// 1. P0-2 + P1-1: Erased Signal<Vec<i32>> / Signal<String> churn & reload
// ---------------------------------------------------------------------------

#[test]
fn erased_signal_vec_and_string_churn_zero_leak_under_tight_budget() {
    const SRC: &str = r#"
        extern crate alloc;
        use alloc::string::String;
        use alloc::vec::Vec;
        use mirui::core::reactive::Signal;

        #[derive(Clone)]
        pub struct Packet {
            pub tag: String,
            pub nums: Vec<i32>,
        }

        fn churn_one(i: i32) -> i32 {
            let mut sum = 0i32;
            let mut v: Vec<i32> = Vec::new();
            let mut k = 0i32;
            while k < 16 {
                v.push(i + k);
                k += 1;
            }
            let sv = Signal::new(v);
            sum = sum.wrapping_add(sv.get()[0]);

            let ss = Signal::new(String::from("erased_signal_payload_string"));
            sum = sum.wrapping_add(ss.get().len() as i32);

            let mut pv: Vec<i32> = Vec::new();
            pv.push(i);
            pv.push(i + 1);
            let sp = Signal::new(Packet {
                tag: String::from("packet_str"),
                nums: pv,
            });
            sp.set(Packet {
                tag: String::from("replaced_str"),
                nums: Vec::new(),
            });
            sum.wrapping_add(sp.get().tag.len() as i32)
        }

        pub fn churn_signals(iters: i32) -> i32 {
            let mut sum = 0i32;
            let mut i = 0i32;
            while i < iters {
                sum = sum.wrapping_add(churn_one(i));
                i += 1;
            }
            sum
        }
    "#;

    let out = Compiler::new()
        .with_module_name("sig_churn")
        .compile_str(SRC)
        .unwrap_or_else(|e| panic!("compile failed: {e}"));
    let module = Module::from_mrvm(out.mrvm_bytes).expect("verify module");

    let mut app: Headless = App::headless(32, 32);
    // Tight budgets: without payload release on erased Signal drop, ~4 iterations
    // would exhaust both `heap_bytes` (16 * 8 = 128 B/vec) and `string_bytes`.
    let limits = VmLimits {
        fuel_per_callback: 2_000_000,
        heap_bytes: 2048,
        string_bytes: 512,
        ..Default::default()
    };
    app.world
        .insert_resource(VmRuntime::new().with_vm_limits(limits));
    let id = app.load_module(&module).expect("load").id();

    let res = VmRuntime::call_named(&mut app.world, id, "churn_signals", &[Val::i32(100)])
        .expect("100 iterations of Signal<Vec<i32>> + Signal<String> churn must fit tight budget");
    assert_ne!(res, Val::i32(0));

    let rt = app.world.resource::<VmRuntime>().unwrap();
    assert_eq!(rt.native_handle_counts().0, 0, "all erased signals dropped");
    assert_eq!(
        rt.string_slots_used(id),
        0,
        "all strings owned by erased signals must be reclaimed"
    );
    assert_eq!(
        rt.heap_live_count(id),
        0,
        "all live vec objects owned by erased signals must be reclaimed"
    );
}

#[test]
fn retained_erased_signal_strings_survive_hot_reload_and_rollback() {
    const V1: &str = r#"
        extern crate alloc;
        use alloc::string::String;
        use mirui::core::reactive::Signal;
        use mirui::prelude::*;

        #[derive(Clone)]
        pub struct Record {
            pub code: i32,
            pub label: String,
        }

        #[model]
        pub struct Holder {
            pub text_sig: Signal<String>,
            pub rec_sig: Signal<Record>,
            #[observe]
            pub out: String,
        }

        #[model]
        impl Holder {
            pub fn new() -> Self {
                Self {
                    text_sig: Signal::new(String::from("survives_reload_str")),
                    rec_sig: Signal::new(Record {
                        code: 77,
                        label: String::from("record_inner_str"),
                    }),
                    out: String::new(),
                }
            }

            pub fn snapshot(&mut self) -> i32 {
                let s = self.text_sig.get();
                let r = self.rec_sig.get();
                let mut combined = String::new();
                combined.push_str(&s);
                combined.push('|');
                combined.push_str(&r.label);
                self.out = combined;
                r.code
            }
        }

        #[compose(export)]
        pub fn panel() -> Entity {
            ui! { View () }
        }
    "#;

    // V2 adds a field and keeps Holder's retained erased Signals.
    const V2: &str = r#"
        extern crate alloc;
        use alloc::string::String;
        use mirui::core::reactive::Signal;
        use mirui::prelude::*;

        #[derive(Clone)]
        pub struct Record {
            pub code: i32,
            pub label: String,
        }

        #[model]
        pub struct Holder {
            pub text_sig: Signal<String>,
            pub rec_sig: Signal<Record>,
            #[observe]
            pub out: String,
            pub rev: i32,
        }

        #[model]
        impl Holder {
            pub fn new() -> Self {
                Self {
                    text_sig: Signal::new(String::from("unused_v2")),
                    rec_sig: Signal::new(Record {
                        code: 0,
                        label: String::from("unused_rec"),
                    }),
                    out: String::new(),
                    rev: 2,
                }
            }

            pub fn snapshot(&mut self) -> i32 {
                let s = self.text_sig.get();
                let r = self.rec_sig.get();
                let mut combined = String::new();
                combined.push_str(&s);
                combined.push('|');
                combined.push_str(&r.label);
                self.out = combined;
                r.code + self.rev
            }
        }

        #[compose(export)]
        pub fn panel() -> Entity {
            ui! { View () }
        }
    "#;

    // V3 drops `text_sig` and traps inside `panel()` during remount, forcing atomic rollback to V2!
    const V3_FAIL: &str = r#"
        extern crate alloc;
        use alloc::string::String;
        use mirui::core::reactive::Signal;
        use mirui::prelude::*;

        #[derive(Clone)]
        pub struct Record {
            pub code: i32,
            pub label: String,
        }

        #[model]
        pub struct Holder {
            pub rec_sig: Signal<Record>,
            #[observe]
            pub out: String,
            pub rev: i32,
        }

        #[model]
        impl Holder {
            pub fn new() -> Self {
                Self {
                    rec_sig: Signal::new(Record {
                        code: 0,
                        label: String::from("unused"),
                    }),
                    out: String::new(),
                    rev: 3,
                }
            }
        }

        fn force_trap() -> i32 {
            let a = [1i32, 2];
            let idx = 5usize;
            a[idx]
        }

        #[compose(export)]
        pub fn panel() -> Entity {
            let _ = force_trap();
            ui! { View () }
        }
    "#;

    let m1 = Module::from_mrvm(
        Compiler::new()
            .with_module_name("sig_reload")
            .compile_str(V1)
            .expect("compile v1")
            .mrvm_bytes,
    )
    .unwrap();
    let m2 = Module::from_mrvm(
        Compiler::new()
            .with_module_name("sig_reload")
            .compile_str(V2)
            .expect("compile v2")
            .mrvm_bytes,
    )
    .unwrap();
    let m3 = Module::from_mrvm(
        Compiler::new()
            .with_module_name("sig_reload")
            .compile_str(V3_FAIL)
            .expect("compile v3")
            .mrvm_bytes,
    )
    .unwrap();

    let mut app: Headless = App::headless(32, 32);
    app.with_default_widgets();
    let root = app.spawn_root().id();
    let id = app.load_module(&m1).expect("load v1").id();
    VmRuntime::mount(&mut app.world, root, id, "panel", &[]).expect("mount v1");
    app.step();

    // Verify before reload
    let code = VmRuntime::call_named(&mut app.world, id, "Holder::snapshot", &[]).unwrap();
    assert_eq!(code, Val::i32(77));

    // 1. Hot-reload v1 -> v2: retained Signal<String> and Signal<Record> strings must stay valid!
    VmRuntime::reload_module(&mut app.world, id, &m2).expect("reload v1 -> v2");
    app.step();
    let code = VmRuntime::call_named(&mut app.world, id, "Holder::snapshot", &[]).unwrap();
    assert_eq!(code, Val::i32(79));
    let slot = app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .module_model_slots(id)
        .unwrap()[0];
    let out_val = app.read_model_field(slot, "out").unwrap();
    let out_str = app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .read_string_slot(out_val.as_string_slot().unwrap())
        .unwrap();
    assert_eq!(out_str, "survives_reload_str|record_inner_str");

    // 2. Failed hot-reload v2 -> v3_fail (which drops `text_sig` and traps in remount):
    //    must roll back atomically keeping BOTH `text_sig` and `rec_sig` string slots intact!
    assert!(VmRuntime::reload_module(&mut app.world, id, &m3).is_err());
    let code = VmRuntime::call_named(&mut app.world, id, "Holder::snapshot", &[]).unwrap();
    assert_eq!(code, Val::i32(79));
    let out_val = app.read_model_field(slot, "out").unwrap();
    let out_str = app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .read_string_slot(out_val.as_string_slot().unwrap())
        .unwrap();
    assert_eq!(out_str, "survives_reload_str|record_inner_str");
}

// ---------------------------------------------------------------------------
// 2. P0-3: Local #[component] Vec/String ownership on replace/remove/despawn/trap
// ---------------------------------------------------------------------------

#[test]
fn local_component_vec_and_string_replace_remove_despawn_and_trapped_batch_reclaim() {
    const SRC: &str = r#"
        extern crate alloc;
        use alloc::string::String;
        use alloc::vec::Vec;
        use mirui::prelude::*;

        #[component]
        pub struct Payload {
            pub tag: String,
            pub nums: Vec<i32>,
        }

        #[compose(export)]
        pub fn host_node() -> Entity {
            ui! { View () }
        }

        fn make_payload(seed: i32) -> Payload {
            let mut v: Vec<i32> = Vec::new();
            let mut i = 0i32;
            while i < 16 {
                v.push(seed + i);
                i += 1;
            }
            Payload {
                tag: String::from("local_component_payload"),
                nums: v,
            }
        }

        #[system(export)]
        pub fn replace_on_target(q: query!(Entity; with Style;), commands: commands!()) {
            for e in q {
                commands.insert(e, make_payload(1));
            }
        }

        #[system(export)]
        pub fn mutate_in_place(q: query!(mut Payload)) {
            for p in q {
                let mut v: Vec<i32> = Vec::new();
                v.push(42);
                v.push(43);
                p.tag = String::from("mutated_in_place_payload");
                p.nums = v;
            }
        }

        #[system(export)]
        pub fn remove_from_target(q: query!(Entity; with Payload;), commands: commands!()) {
            for e in q {
                commands.remove::<Payload>(e);
            }
        }

        #[system(export)]
        pub fn despawn_with_payload(q: query!(Entity; with Payload;), commands: commands!()) {
            for e in q {
                commands.despawn(e);
            }
        }

        #[system(export)]
        pub fn stage_then_trap(q: query!(Entity; with Style;), commands: commands!()) {
            for e in q {
                commands.insert(e, make_payload(99));
                let arr = [1i32, 2];
                let oob = 9usize;
                let _ = arr[oob];
            }
        }
    "#;

    let out = Compiler::new()
        .with_module_name("local_comp_own")
        .compile_str(SRC)
        .unwrap_or_else(|e| panic!("compile failed: {e}"));
    let module = Module::from_mrvm(out.mrvm_bytes).expect("verify");

    let mut app: Headless = App::headless(32, 32);
    app.with_default_widgets();
    // Tight budgets: 40 cycles of 16-slot Vecs (128+ B each) + 24-byte strings
    // would blow `heap_bytes` (2048 B) and `string_bytes` (512 B) if ANY path leaked!
    let limits = VmLimits {
        fuel_per_callback: 1_000_000,
        heap_bytes: 2048,
        string_bytes: 512,
        ..Default::default()
    };
    app.world
        .insert_resource(VmRuntime::new().with_vm_limits(limits));
    let root = app.spawn_root().id();
    let handle = app.load_module(&module).expect("load");
    let mod_id = handle.id();

    let mount_id = VmRuntime::mount(&mut app.world, root, mod_id, "host_node", &[]).expect("mount");
    app.step();

    for _ in 0..40 {
        // 1. Insert / overwrite component row via staged command
        VmRuntime::call_named(&mut app.world, mod_id, "replace_on_target", &[])
            .expect("replace_on_target");
        // 2. Replace again (overwriting existing row via staged InsertLocal)
        VmRuntime::call_named(&mut app.world, mod_id, "replace_on_target", &[])
            .expect("second replace_on_target");
        // 3. Mutate fields in place (LocalCompStoreField overwrites old Vec + String)
        VmRuntime::call_named(&mut app.world, mod_id, "mutate_in_place", &[])
            .expect("mutate_in_place");
        // 4. Stage an InsertLocal command with fresh Vec + String and trap so batch is discarded
        assert!(
            VmRuntime::call_named(&mut app.world, mod_id, "stage_then_trap", &[]).is_err(),
            "stage_then_trap must trap"
        );
        // 5. Remove the local component via staged RemoveLocal
        VmRuntime::call_named(&mut app.world, mod_id, "remove_from_target", &[])
            .expect("remove_from_target");
    }

    {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        assert_eq!(
            rt.string_slots_used(mod_id),
            0,
            "0 leaked strings after replace/mutate/trap/remove"
        );
        assert_eq!(
            rt.heap_live_count(mod_id),
            0,
            "0 live heap vecs after replace/mutate/trap/remove"
        );
    }

    // 6. Verify entity despawn (via commands.despawn AND via unmount) releases local component payloads!
    VmRuntime::unmount(&mut app.world, mount_id);
    for _ in 0..20 {
        let _mid = VmRuntime::mount(&mut app.world, root, mod_id, "host_node", &[]).expect("mount");
        VmRuntime::call_named(&mut app.world, mod_id, "replace_on_target", &[])
            .expect("attach payload before despawn");
        VmRuntime::call_named(&mut app.world, mod_id, "despawn_with_payload", &[])
            .expect("despawn_with_payload");
    }

    {
        let rt = app.world.resource::<VmRuntime>().unwrap();
        assert_eq!(
            rt.string_slots_used(mod_id),
            0,
            "0 leaked strings after entity despawn"
        );
        assert_eq!(
            rt.heap_live_count(mod_id),
            0,
            "0 live heap vecs after entity despawn"
        );
    }
}

// ---------------------------------------------------------------------------
// 3. P0-4: 0-child () described native #[compose(export)] prop cleanup
// ---------------------------------------------------------------------------

mod ext_zero_child {
    use super::RefCell;
    use mirui::prelude::*;

    thread_local! {
        pub static LAST_PROP: RefCell<Option<Prop<i32>>> = const { RefCell::new(None) };
    }

    #[compose(export)]
    pub fn zero_child_observer(value: prop!(i32)) {
        // Deliberately spawns ZERO UI children under `parent`, while capturing
        // the forwarded `Prop<i32>` backed by `ForwardedComposeProps`.
        LAST_PROP.with(|slot| *slot.borrow_mut() = Some(value));
    }

    mirui::native_manifest! {
        pub ExtZeroChild;
        namespace = "ext_zero_child";
        composes: [zero_child_observer];
    }
}

#[test]
fn zero_child_native_compose_props_do_not_accumulate_on_surviving_parent() {
    const SRC_V1: &str = r#"
        use ext_zero_child::zero_child_observer;
        use mirui::prelude::*;

        #[model]
        pub struct Counter {
            #[observe]
            pub n: i32,
        }

        #[model]
        impl Counter {
            pub fn new() -> Self {
                Self { n: 10 }
            }

            pub fn set_n(&mut self, v: i32) {
                self.n = v;
            }
        }

        #[compose(export)]
        pub fn host(counter: model!(Counter)) {
            ui! {
                zero_child_observer(${ counter.n() })
            }
        }
    "#;

    const SRC_V2: &str = r#"
        use ext_zero_child::zero_child_observer;
        use mirui::prelude::*;

        #[model]
        pub struct Counter {
            #[observe]
            pub n: i32,
        }

        #[model]
        impl Counter {
            pub fn new() -> Self {
                Self { n: 10 }
            }

            pub fn set_n(&mut self, v: i32) {
                self.n = v;
            }
        }

        #[compose(export)]
        pub fn host(counter: model!(Counter)) {
            ui! {
                zero_child_observer(${ counter.n() + 1 })
            }
        }
    "#;

    use mirui::api::NativeApi;
    let compile_src = |src: &str| {
        let out = Compiler::new()
            .with_api(ext_zero_child::ExtZeroChild::description())
            .with_module_name("zero_child_test")
            .compile_str(src)
            .unwrap_or_else(|e| panic!("compile failed: {e}"));
        Module::from_mrvm(out.mrvm_bytes).expect("verify")
    };
    let mod_v1 = compile_src(SRC_V1);
    let mod_v2 = compile_src(SRC_V2);

    let mut app: Headless = App::headless(32, 32);
    app.with_default_widgets();
    app.world.insert_resource(
        VmRuntime::new()
            .with_native_api::<ext_zero_child::ExtZeroChild>()
            .unwrap(),
    );

    let parent = app.spawn_root().id();
    let id = app.load_module(&mod_v1).expect("load").id();

    let read_last_prop = || {
        ext_zero_child::LAST_PROP.with(|slot| slot.borrow().as_ref().expect("prop captured").get())
    };

    // 1. Repeat mount + step + unmount 50 times on the same surviving `parent`.
    for i in 0..50i32 {
        VmRuntime::call_named(&mut app.world, id, "Counter::set_n", &[Val::i32(100 + i)]).unwrap();
        let mid = VmRuntime::mount(&mut app.world, parent, id, "host", &[]).expect("mount");
        app.step();
        assert_eq!(read_last_prop(), 100 + i);
        assert_eq!(
            app.world.get::<Children>(parent).map_or(0, |c| c.0.len()),
            0,
            "0-child native compose must not add fake Children to parent"
        );
        assert_eq!(
            mirui::api::__private::forwarded_compose_prop_count(&app.world, parent),
            0,
            "surviving parent must NOT accumulate ForwardedComposeProps"
        );
        assert!(VmRuntime::unmount(&mut app.world, mid));
        assert_eq!(
            mirui::api::__private::compose_anchor_count(&app.world, parent),
            0,
            "parent ComposeAnchors must be cleaned up after unmount"
        );
    }

    // Mutating the model after unmount must NOT drive any stale prop binding!
    VmRuntime::call_named(&mut app.world, id, "Counter::set_n", &[Val::i32(999)]).unwrap();
    app.step();
    assert_eq!(
        read_last_prop(),
        149,
        "unmounted 0-child compose must leave 0 live prop-update effects on surviving parent"
    );

    // 2. Mount once and hot-reload 50 times alternating v1 <-> v2.
    let mid = VmRuntime::mount(&mut app.world, parent, id, "host", &[]).expect("mount");
    app.step();
    for i in 0..50usize {
        let next = if i % 2 == 0 { &mod_v2 } else { &mod_v1 };
        VmRuntime::reload_module(&mut app.world, id, next).expect("reload");
        app.step();
        assert_eq!(
            mirui::api::__private::forwarded_compose_prop_count(&app.world, parent),
            0,
            "parent must retain 0 ForwardedComposeProps across hot-reload #{i}"
        );
        let anchor_count = mirui::api::__private::compose_anchor_count(&app.world, parent);
        assert_eq!(
            anchor_count, 1,
            "exactly 1 live anchor must exist after hot-reload #{i}"
        );
    }

    // Updating the model drives the single active reloaded binding cleanly!
    VmRuntime::call_named(&mut app.world, id, "Counter::set_n", &[Val::i32(777)]).unwrap();
    app.step();
    assert_eq!(read_last_prop(), 777);

    assert!(VmRuntime::unmount(&mut app.world, mid));
    assert_eq!(
        mirui::api::__private::compose_anchor_count(&app.world, parent),
        0
    );
    ext_zero_child::LAST_PROP.with(|slot| *slot.borrow_mut() = None);
}
