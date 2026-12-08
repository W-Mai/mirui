//! Native-vs-VM parity and diagnostic tests for Objective 4 frontend gaps:
//! - `M0220`: const/static framework calls (`TweenConfig::new(..., &ease::OUT_CUBIC)`,
//!   `SNAPPY.as_spring().unwrap()`, `static P: Path = path!(...)`, immutable static
//!   reads in `static`), while rejecting `static` reads in `const` and non-pure /
//!   `World`-touching calls.
//! - `Option::as_deref` / `as_deref_mut` and `Result::as_mut` / `as_deref` / `as_deref_mut`.
//! - Integer `ilog2` / `ilog10` / `ilog` / `checked_ilog*` (runtime and `const`).
//! - Framework functions used as first-class values (`let rgb = Color::rgb;`).
//! - `model.read` / `model.update` and singleton model forwarding (`outer.read(|o| o.inner.clone())`).
//! - `walk` over slices, range sub-slices (`.iter().enumerate() with entry by entry.0`),
//!   and large pure local arrays inside `#[compose]` exceeding `MAX_FORWARDED`.
//! - Opaque struct update (`ScrollConfig { content_height: ..., ..Default::default() }`).

mod support;

use std::path::Path as FilePath;
use std::rc::Rc;

use mircc::Compiler;
use mircc::frontend::{self, Input};
use mirui::app::App;
use mirui::ecs::{Entity, MonoClock};
use mirui::types::Fixed;
use mirui::ui::{ComputedRect, IdMap};
use mirvm::format::ModuleBuilder;
use mirvm::runtime::{FnId, MirvmAppExt, VmRuntime};
use mirvm::{Module, Val};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(compute_mod {
    use std::borrow::Cow;
    use mirui::anim::{SNAPPY, SpringConfig, TweenConfig, ease};
    use mirui::input::event::scroll::ScrollConfig;
    use mirui::prelude::{Color, Fixed, Path};

    const TWEEN: TweenConfig = TweenConfig::new(400, &ease::OUT_CUBIC);
    const SPRING: SpringConfig = SNAPPY.as_spring().unwrap();
    const ILOG_CONST: u32 = 16u32.ilog2() + 1000usize.ilog10() + 27i32.ilog(3);

    static BASE: i32 = 17;
    static DERIVED: i32 = BASE + 25;
    static ICON: Path = path!(M 0 0 L 12 12 Z);

    fn apply_rgb(f: fn(u8, u8, u8) -> Color, r: u8, g: u8, b: u8) -> Color {
        f(r, g, b)
    }

    pub fn check_consts_and_statics() -> i32 {
        let dur = TWEEN.duration_ms as i32;
        let spring_dur = SPRING.duration_ms as i32;
        let ilog_rt = 64u32.ilog2()
            + 9999usize.ilog10()
            + 81i32.ilog(3)
            + 0u32.checked_ilog2().unwrap_or(10)
            + 0i32.checked_ilog10().unwrap_or(20)
            + (-5i32).checked_ilog(2).unwrap_or(30)
            + 16u32.checked_ilog(1).unwrap_or(40);
        let path_ok = (ICON.command_capacity() as i32) + if ICON.is_borrowed() { 10 } else { 0 };
        dur + spring_dur + (ILOG_CONST as i32) + (ilog_rt as i32) + DERIVED + path_ok
    }

    pub fn check_option_result_deref() -> i32 {
        let opt_s: Option<String> = Some(String::from("hello"));
        let len_s = opt_s.as_deref().map(|s| s.len() as i32).unwrap_or(-1);
        let empty_s: Option<String> = None;
        let none_s = empty_s.as_deref().map(|s| s.len() as i32).unwrap_or(-1);

        let mut opt_v: Option<Vec<i32>> = Some(vec![10, 20, 30]);
        let sum_before: i32 = opt_v
            .as_deref()
            .map(|xs| xs[0] + xs[1] + xs[2])
            .unwrap_or(0);
        if let Some(xs) = opt_v.as_deref_mut() {
            xs[1] = 25;
        }
        let sum_after: i32 = opt_v
            .as_deref()
            .map(|xs| xs[0] + xs[1] + xs[2])
            .unwrap_or(0);

        let opt_cow: Option<Cow<'static, [i32]>> = Some(Cow::Borrowed(&[2, 4, 6]));
        let cow_sum: i32 = opt_cow.as_deref().map(|xs| xs[0] + xs[2]).unwrap_or(0);

        let mut res_v: Result<Vec<i32>, i32> = Ok(vec![3, 5]);
        if let Ok(xs) = res_v.as_deref_mut() {
            xs[0] = 7;
        }
        if let Ok(v) = res_v.as_mut() {
            v.push(9);
        }
        let res_sum: i32 = res_v
            .as_deref()
            .map(|xs| xs[0] + xs[1] + xs[2])
            .unwrap_or(-100);
        let err_v: Result<String, i32> = Err(42);
        let err_val = match err_v.as_deref() {
            Ok(_) => 0,
            Err(e) => *e,
        };

        let ok_flag = if opt_s.as_deref().is_some() { 1 } else { 0 };
        len_s + none_s + sum_before + sum_after + cow_sum + res_sum + err_val + ok_flag
    }

    pub fn check_fn_value_and_struct_update() -> i32 {
        let rgb = Color::rgb;
        let c1 = rgb(30, 40, 50);
        let c2 = apply_rgb(Color::rgb, 30, 40, 50);
        let same = if c1 == c2 { 100 } else { 0 };
        let cfg = ScrollConfig {
            content_height: Fixed::from_int(420),
            ..Default::default()
        };
        same + cfg.content_height.to_int() + if cfg.elastic { 1 } else { 0 }
    }
});

#[test]
fn consts_derefs_fn_values_and_struct_update_match_native() {
    let path = FilePath::new(env!("CARGO_MANIFEST_DIR")).join("tests/gaps_compute_input.rs");
    let apis = frontend::catalog_apis(&[]);
    let program = frontend::program(
        &Input::Text {
            path: &path,
            text: compute_mod::SOURCE,
        },
        &apis,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    let compiled = frontend::codegen(&program, &apis).unwrap_or_else(|e| panic!("{e}"));

    let cases: &[(&str, i32)] = &[
        (
            "check_consts_and_statics",
            compute_mod::check_consts_and_statics(),
        ),
        (
            "check_option_result_deref",
            compute_mod::check_option_result_deref(),
        ),
        (
            "check_fn_value_and_struct_update",
            compute_mod::check_fn_value_and_struct_update(),
        ),
    ];
    let fn_indices: Vec<u16> = cases
        .iter()
        .map(|(name, _)| {
            compiled
                .functions
                .iter()
                .position(|f| f.name == *name || f.name.ends_with(&format!("::{name}")))
                .unwrap_or_else(|| panic!("missing function `{name}`")) as u16
        })
        .collect();
    let mut builder = ModuleBuilder::new().with_module_name("gaps_compute");
    compiled.emit_into(&mut builder, 0).unwrap();
    let bytes = builder.encode();

    let mut app: Headless = App::headless(16, 16);
    app.world.insert_resource(VmRuntime::new());
    let mod_id = VmRuntime::load_mrvm(&mut app.world, Rc::from(bytes)).unwrap();

    for ((name, expected), fn_idx) in cases.iter().zip(fn_indices) {
        let mut out = [Val::UNIT];
        VmRuntime::call_slots(&mut app.world, mod_id, FnId(fn_idx), &[], &mut out)
            .unwrap_or_else(|e| panic!("vm call `{name}` failed: {e:?}"));
        let got = out[0].as_i32().expect("i32 return");
        assert_eq!(got, *expected, "native vs VM mismatch in `{name}`");
    }
}

#[test]
fn const_rejects_static_reads_and_non_pure_framework_calls() {
    use mirui::api::{
        ApiDescription, Caps, FnDesc, ModuleDesc, NativeAbi, NativeApi, Receiver, Thunk, TyRef,
    };

    fn dummy_world_fn<A: NativeAbi>(
        cx: &mut A::Cx<'_>,
        _args: &[A::Slot],
        _out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        let _ = A::world(cx)?;
        Ok(())
    }

    struct WorldExt;
    impl NativeApi for WorldExt {
        fn description() -> &'static ApiDescription {
            static FNS: &[FnDesc] = &[FnDesc {
                name: "read_world_count",
                receiver: Receiver::None,
                params: &[],
                ret: TyRef::I32,
                caps: Caps::READ_WORLD,
                is_const: true,
                erased: &[],
            }];
            static MODS: &[ModuleDesc] = &[ModuleDesc {
                path: "",
                consts: &[],
                fns: FNS,
            }];
            static DESC: ApiDescription = ApiDescription {
                namespace: "world_ext",
                mount: "",
                version: 1,
                fingerprint: 0,
                types: &[],
                impls: &[],
                modules: MODS,
                aliases: &[],
                type_aliases: &[],
                resources: &[],
                commands: &[],
                events: &[],
                widgets: &[],
                common_props: &[],
                components: &[],
                models: &[],
                composes: &[],
                traits: &[],
            };
            &DESC
        }

        fn thunks<A: NativeAbi>() -> Vec<Thunk<A>> {
            vec![dummy_world_fn::<A> as Thunk<A>]
        }
    }

    let apis = frontend::catalog_apis(&[WorldExt::description()]);

    let bad_static_in_const = r#"
        static S: i32 = 10;
        const BAD: i32 = S + 1;
        pub fn read() -> i32 { BAD }
    "#;
    let p1 = FilePath::new("bad_static_in_const.rs");
    let err = frontend::program(
        &Input::Text {
            path: p1,
            text: bad_static_in_const,
        },
        &apis,
    )
    .expect_err("const reading static must be rejected");
    let msg = err.to_string();
    assert!(
        msg.contains("M0220") && msg.contains("statics cannot be read in constants"),
        "expected M0220 static-in-const diagnostic, got:\n{msg}"
    );

    // Even a `const fn` with non-pure (`Caps::READ_WORLD`) caps must be
    // rejected in both `const` and `static` with a clear `needs the running app`
    // diagnostic and never silently inlined.
    let bad_world_in_const = r#"
        use world_ext::read_world_count;
        const BAD_VAL: i32 = read_world_count();
        pub fn read() -> i32 { BAD_VAL }
    "#;
    let p2 = FilePath::new("bad_world_in_const.rs");
    let err = frontend::program(
        &Input::Text {
            path: p2,
            text: bad_world_in_const,
        },
        &apis,
    )
    .expect_err("world-touching call in const must be rejected");
    let msg = err.to_string();
    assert!(
        msg.contains("M0220") && msg.contains("needs the running app"),
        "expected M0220 needs-running-app diagnostic for world-touching const call, got:\n{msg}"
    );

    let bad_world_in_static = r#"
        use world_ext::read_world_count;
        static BAD_VAL: i32 = read_world_count();
        pub fn read() -> i32 { BAD_VAL }
    "#;
    let p3 = FilePath::new("bad_world_in_static.rs");
    let err = frontend::program(
        &Input::Text {
            path: p3,
            text: bad_world_in_static,
        },
        &apis,
    )
    .expect_err("world-touching call in static must be rejected");
    let msg = err.to_string();
    assert!(
        msg.contains("M0220") && msg.contains("needs the running app"),
        "expected M0220 needs-running-app diagnostic for world-touching static call, got:\n{msg}"
    );

    // A non-const framework method is still rejected in `const`.
    let bad_non_const = r#"
        use mirui::prelude::ThemeId;
        const BAD_ID: ThemeId = ThemeId::from_owned("dark");
        pub fn read() -> ThemeId { BAD_ID }
    "#;
    let p4 = FilePath::new("bad_non_const.rs");
    let err = frontend::program(
        &Input::Text {
            path: p4,
            text: bad_non_const,
        },
        &apis,
    )
    .expect_err("non-const framework call in const must be rejected");
    let msg = err.to_string();
    assert!(
        msg.contains("M0219") && msg.contains("cannot call non-const"),
        "expected M0219 non-const diagnostic, got:\n{msg}"
    );
}

crate::dual_module!(ui_mod {
    use mirui::core::model::ModelHandle;
    use mirui::prelude::ColorToken;

    const LABELS: [&str; 5] = ["alpha", "beta", "gamma", "delta", "epsilon"];

    #[model(export)]
    pub struct Inner {
        #[observe]
        pub count: i32,
    }

    #[model]
    impl Inner {
        pub fn new() -> Self {
            Self { count: 0 }
        }

        pub fn bump(&mut self, delta: i32) {
            self.count += delta;
        }
    }

    #[model(export)]
    pub struct Outer {
        pub inner: model!(owned Inner),
        #[observe]
        pub score: i32,
    }

    #[model]
    impl Outer {
        pub fn new() -> Self {
            Self {
                inner: Inner::new().into(),
                score: 0,
            }
        }
    }

    #[compose]
    fn child_badge(inner: model!(Inner), label: &'static str) -> Entity {
        ui! {
            Text (text: ${ format_args!("{}:{}", label, inner.count()) }, capacity: 24)
        }
    }

    #[compose]
    fn score_line(outer: model!(Outer)) -> Entity {
        ui! {
            Text (
                id: "score_text",
                text: ${ format_args!("score={}/{}", outer.score(), outer.read(|o| o.score)) },
                capacity: 24
            )
        }
    }

    #[compose(export)]
    pub fn panel(outer: model!(Outer)) -> Entity {
        // 10 entries (> MAX_FORWARDED = 8 slots) to verify pure compose-prologue recomputation.
        let palette = [
            ColorToken::Primary,
            ColorToken::Secondary,
            ColorToken::Tertiary,
            ColorToken::Primary,
            ColorToken::Secondary,
            ColorToken::Tertiary,
            ColorToken::Primary,
            ColorToken::Secondary,
            ColorToken::Tertiary,
            ColorToken::Primary,
        ];
        ui! {
            Column (id: "root_col", width: 200, height: 300) {
                score_line (outer.clone())
                Column (id: "slice_rows") {
                    walk ${ LABELS[..3].iter().enumerate() } with entry by entry.0 {
                        child_badge (outer.inner().clone(), *entry.1)
                    }
                }
                Row (id: "palette_rows") {
                    walk palette.iter() with tok {
                        View (width: 10, height: 10, bg_color: *tok)
                    }
                }
                Button (id: "bump_btn", text: "Bump", width: 80, height: 30) on Tap {
                    outer.update(|o| {
                        o.score += 7;
                    });
                    outer.inner().bump(2);
                }
            }
        }
    }
});

fn center_of(app: &Headless, id: &str) -> (Fixed, Fixed) {
    let entity = app.world.resource::<IdMap>().unwrap().get(id).unwrap();
    let rect = app.world.get::<ComputedRect>(entity).unwrap().0;
    assert!(rect.w > Fixed::ZERO && rect.h > Fixed::ZERO, "{rect:?}");
    (rect.x + rect.w / 2, rect.y + rect.h / 2)
}

fn tap(app: &mut Headless, root: Entity, now_ms: u32, x: Fixed, y: Fixed) {
    use mirui::input::event::input::{InputEvent, PointerKind};
    let kind = PointerKind::Mouse;
    for (at, event) in [
        (now_ms, InputEvent::PointerDown { kind, id: 0, x, y }),
        (now_ms + 50, InputEvent::PointerUp { kind, id: 0, x, y }),
    ] {
        app.world
            .resource_mut::<MonoClock>()
            .unwrap()
            .set_ns(u64::from(at) * 1_000_000);
        mirui::input::event::dispatch_input(&mut app.world, Some(root), &event, at, 200, 300);
        mirui::__macro_support::flush_entity_events(&mut app.world).expect("flush events");
    }
    app.step();
    app.step();
}

#[test]
fn model_read_update_and_slice_walks_match_native() {
    let module: Module =
        compile_with(&Compiler::new(), ui_mod::SOURCE).unwrap_or_else(|e| panic!("{e}"));

    let mut native: Headless = App::headless(200, 300);
    native.with_default_widgets().with_default_systems();
    native.add_resource(MonoClock::manual(0));
    let native_root = native.spawn_root().id();
    let outer = native.add_model(ui_mod::Outer::new()).finish();
    native.compose(native_root, ui_mod::panel(outer.clone()));
    native.step();
    native.step();

    let mut vm: Headless = App::headless(200, 300);
    vm.with_default_widgets().with_default_systems();
    vm.add_resource(MonoClock::manual(0));
    let vm_root = vm.spawn_root().id();
    let mod_id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut vm.world, vm_root, mod_id, "panel", &[]).unwrap();
    vm.step();
    vm.step();

    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root),
        "initial mounted tree must match native"
    );

    let (bx, by) = center_of(&native, "bump_btn");
    assert_eq!((bx, by), center_of(&vm, "bump_btn"));
    tap(&mut native, native_root, 1000, bx, by);
    tap(&mut vm, vm_root, 1000, bx, by);

    assert_eq!(
        dump_tree(&native.world, native_root),
        dump_tree(&vm.world, vm_root),
        "post-tap tree after model.update + model.read must match native"
    );
    let dump = dump_tree(&vm.world, vm_root);
    assert!(
        dump.contains("score=7/7"),
        "expected updated score:\n{dump}"
    );
    assert!(dump.contains("alpha:2"), "expected updated child:\n{dump}");
    assert!(
        dump.contains("gamma:2"),
        "expected third slice item:\n{dump}"
    );
    assert!(
        !dump.contains("delta:"),
        "slice [..3] must stop before delta"
    );
}
