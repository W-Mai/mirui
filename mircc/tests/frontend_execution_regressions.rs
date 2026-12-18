//! Targeted regression tests for frontend macro termination/budgets/sandbox,
//! whole-model assignment guards and atomicity, query `.copied()`/`.cloned()`
//! semantics and `Handle` field writes, and inline `mod` / scoped `macro_rules!`.

mod support;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::rc::Rc;

use mircc::{CompileError, Compiler};
use mirui::app::App;
use mirui::core::reactive::flush_signal_dirty;
use mirui::ecs::{Entity, MonoClock};
use mirui::prelude::{Color, ColorToken, Theme, ThemeInfo};
use mirui::types::Fixed;
use mirui::ui::{Children, ComputedRect, IdMap, despawn_subtree};
use mirvm::format::{Inst, Op};
use mirvm::runtime::{FnId, MirvmAppExt, VmLimits, VmRuntime};
use mirvm::val::Val;
use mirvm::{Module, ModulePackage, VmError};
use support::Headless;

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn load_mrvm(bytes: Vec<u8>) -> Rc<Module> {
    Rc::new(Module::from_mrvm(bytes).expect("decode MRVM"))
}

fn load_mirx(bytes: Vec<u8>) -> Module {
    let packaged: Rc<[u8]> = Rc::from(
        ModulePackage::new(bytes)
            .encode_mirx()
            .expect("package module"),
    );
    Module::from_mirx(packaged).expect("valid module")
}

// =========================================================================
// P0-1: Macro termination, shared budgets & expression-macro sandbox gate
// =========================================================================

#[test]
fn p0_1_zero_progress_macro_repetitions_fail_cleanly() {
    let vis_loop = r#"
        macro_rules! loop_vis {
            ($($v:vis)*) => {};
        }
        loop_vis!();
    "#;
    let err = Compiler::new()
        .compile_str(vis_loop)
        .expect_err("zero-progress vis* macro must fail cleanly");
    let msg = err.to_string();
    assert!(
        msg.contains("zero-progress"),
        "expected zero-progress diagnostic, got: {msg}"
    );

    let opt_rep = r#"
        macro_rules! opt_rep {
            ($( $($x:ident)? )*) => {};
        }
        opt_rep!(a b);
    "#;
    let err = Compiler::new()
        .compile_str(opt_rep)
        .expect_err("zero-progress optional-in-repetition macro must fail cleanly");
    let msg = err.to_string();
    assert!(
        msg.contains("zero-progress"),
        "expected zero-progress diagnostic, got: {msg}"
    );
}

#[test]
fn p0_1_recursive_expr_and_branching_item_macros_hit_budget() {
    let recursive_expr = r#"
        macro_rules! boom {
            () => { boom!() };
        }
        pub fn run() -> i32 {
            boom!()
        }
    "#;
    let err = Compiler::new()
        .compile_str(recursive_expr)
        .expect_err("recursive expression macro must hit recursion/budget limit");
    let msg = err.to_string();
    assert!(
        msg.contains("recursion limit") || msg.contains("budget"),
        "expected macro recursion/budget diagnostic, got: {msg}"
    );

    let non_tail_recursive_expr = r#"
        macro_rules! nest {
            () => { 1 + nest!() };
        }
        pub fn run() -> i32 {
            nest!()
        }
    "#;
    let err = Compiler::new()
        .compile_str(non_tail_recursive_expr)
        .expect_err("non-tail-recursive expression macro must hit recursion/budget limit");
    let msg = err.to_string();
    assert!(
        msg.contains("recursion limit") || msg.contains("budget"),
        "expected macro recursion/budget diagnostic, got: {msg}"
    );

    let branching_item = r#"
        macro_rules! fork {
            () => {
                fork!();
                fork!();
            };
        }
        fork!();
    "#;
    let err = Compiler::new()
        .compile_str(branching_item)
        .expect_err("branching item macro must hit shared budget limit");
    let msg = err.to_string();
    assert!(
        msg.contains("budget") || msg.contains("recursion limit"),
        "expected macro budget diagnostic, got: {msg}"
    );
}

#[test]
fn p0_1_expression_macro_sandbox_gate_denies_unsafe_and_async() {
    let smuggled_unsafe = r#"
        macro_rules! sneak {
            () => { unsafe { 1 } };
        }
        pub fn run() -> i32 {
            sneak!()
        }
    "#;
    let err = Compiler::new()
        .compile_str(smuggled_unsafe)
        .expect_err("expression macro smuggling unsafe must be denied");
    assert!(
        matches!(
            err,
            CompileError::Denylist {
                feature: "unsafe block",
                ..
            }
        ),
        "expected Denylist(unsafe block), got: {err}"
    );

    let smuggled_async = r#"
        macro_rules! sneak_async {
            () => { async { 1 } };
        }
        pub fn run() {
            let _ = sneak_async!();
        }
    "#;
    let err = Compiler::new()
        .compile_str(smuggled_async)
        .expect_err("expression macro smuggling async must be denied");
    assert!(
        matches!(
            err,
            CompileError::Denylist {
                feature: "async block",
                ..
            }
        ),
        "expected Denylist(async block), got: {err}"
    );
}

// =========================================================================
// P1-2: Whole-model assignment guard & atomicity
// =========================================================================

#[test]
fn p1_2_whole_model_assignment_rejects_owned_children_collections_and_watches() {
    let owned_child = r#"
        #[model]
        #[derive(Default)]
        pub struct Child {
            pub v: u32,
        }

        #[model]
        #[derive(Default)]
        pub struct Parent {
            pub count: u32,
            pub child: model!(owned Child),
        }

        #[model]
        impl Parent {
            pub fn new() -> Self { Self::default() }
            pub fn replace(&mut self, next: Parent) {
                *self = next;
            }
        }
    "#;
    let err = Compiler::new()
        .compile_str(owned_child)
        .expect_err("whole-model assign with owned child must be rejected");
    let msg = err.to_string();
    assert!(
        msg.contains("owned child") && msg.contains("child"),
        "expected actionable owned-child diagnostic, got: {msg}"
    );

    let owned_list = r#"
        #[model]
        #[derive(Default)]
        pub struct Row {
            pub x: u32,
        }

        #[model]
        #[derive(Default)]
        pub struct Board {
            pub title: u32,
            pub rows: ModelList<Row>,
        }

        #[model]
        impl Board {
            pub fn new() -> Self { Self::default() }
            pub fn replace(&mut self, next: Board) {
                *self = next;
            }
        }
    "#;
    let err = Compiler::new()
        .compile_str(owned_list)
        .expect_err("whole-model assign with ModelList must be rejected");
    let msg = err.to_string();
    assert!(
        msg.contains("owned child") || msg.contains("collection"),
        "expected actionable collection diagnostic, got: {msg}"
    );

    let owned_map = r#"
        #[model]
        #[derive(Default)]
        pub struct Entry {
            pub v: u32,
        }

        #[model]
        #[derive(Default)]
        pub struct Registry {
            pub items: ModelMap<u32, Entry>,
        }

        #[model]
        impl Registry {
            pub fn new() -> Self { Self::default() }
            pub fn replace(&mut self, next: Registry) {
                *self = next;
            }
        }
    "#;
    let err = Compiler::new()
        .compile_str(owned_map)
        .expect_err("whole-model assign with ModelMap must be rejected");
    let msg = err.to_string();
    assert!(
        msg.contains("owned child") || msg.contains("collection"),
        "expected actionable ModelMap diagnostic, got: {msg}"
    );

    let watched_model = r#"
        #[derive(Clone, Copy, PartialEq, Eq)]
        pub enum Change {
            Bump,
        }

        #[model(change = Change, watch(bumped = |c| matches!(c, Change::Bump)))]
        #[derive(Default)]
        pub struct Watched {
            pub count: u32,
        }

        #[model]
        impl Watched {
            pub fn new() -> Self { Self::default() }
            pub fn replace(&mut self, next: Watched) -> Change {
                *self = next;
                Change::Bump
            }
        }
    "#;
    let err = Compiler::new()
        .compile_str(watched_model)
        .expect_err("whole-model assign with watch(...) must be rejected");
    let msg = err.to_string();
    assert!(
        msg.contains("watch(...)"),
        "expected actionable watch diagnostic, got: {msg}"
    );
}

#[test]
fn p1_2_whole_model_assignment_is_atomic_on_later_field_trap() {
    let src = r#"
        #[derive(Clone, Default, PartialEq, Eq)]
        pub enum Note {
            #[default]
            Empty,
            Text(String),
        }

        #[model(export)]
        #[derive(Default)]
        pub struct Record {
            #[observe]
            pub count: u32,
            #[observe]
            pub note: Note,
            #[observe]
            pub label: String,
        }

        #[model]
        impl Record {
            pub fn new() -> Self {
                Self {
                    count: 7,
                    note: Note::Empty,
                    label: String::from("ok"),
                }
            }

            pub fn replace_with(&mut self, next_count: u32, note_text: String, next_label: String) {
                let prepared = Record {
                    count: next_count,
                    note: Note::Text(note_text),
                    label: next_label,
                };
                *self = prepared;
            }

            pub fn replace_scalar_and_long_label(&mut self, next_count: u32) {
                let prepared = Record {
                    count: next_count,
                    note: Note::Empty,
                    label: String::from("0123456789abcdef0123456789abcdef"),
                };
                *self = prepared;
            }

            pub fn count_val(&self) -> u32 {
                self.count
            }

            pub fn label_len(&self) -> u32 {
                self.label.len() as u32
            }
        }
    "#;

    let out = Compiler::new()
        .compile_str(src)
        .expect("compile Record model");

    // 1. Verify bytecode ordering in `Record::replace_with`: every boxing
    //    `Op::MakeEnumPayload` runs BEFORE any `Op::ModelStoreField`.
    let module = load_mrvm(out.mrvm_bytes);
    let view = module.view().expect("module view");
    let replace_fn_idx = out.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "replace_with")
        .expect("replace_with")
        .fn_idx;
    let header = view.get_function(replace_fn_idx).expect("fn header");
    let ops: Vec<Op> = view
        .function_code(header)
        .expect("fn code")
        .chunks_exact(4)
        .filter_map(|bytes| Inst::from_bytes(bytes.try_into().unwrap()))
        .map(|inst| inst.op)
        .collect();
    let last_box = ops
        .iter()
        .rposition(|&op| op == Op::MakeEnumPayload)
        .expect("MakeEnumPayload must be emitted for Note");
    let first_store = ops
        .iter()
        .position(|&op| op == Op::ModelStoreField)
        .expect("ModelStoreField must be emitted");
    assert!(
        last_box < first_store,
        "all boxing instructions must execute before any ModelStoreField: {ops:?}"
    );

    // 2. Verify runtime atomicity: under a tight string budget where `prepared.label`
    //    allocates (32 bytes + 2 existing = 34 <= 48) and then `ModelStoreField` on
    //    `label` traps on in-place budget check (34 - 2 + 32 = 64 > 48), `count`
    //    MUST remain 7 (not partially updated to 99!).
    let mut app = App::headless(64, 64);
    app.world
        .insert_resource(VmRuntime::new().with_vm_limits(VmLimits {
            string_bytes: 48,
            ..VmLimits::default()
        }));
    let mid = VmRuntime::instantiate_module(&mut app.world, &module).expect("instantiate");

    let count_idx = out.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "count_val")
        .unwrap()
        .fn_idx;
    let label_len_idx = out.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "label_len")
        .unwrap()
        .fn_idx;
    let long_idx = out.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "replace_scalar_and_long_label")
        .unwrap()
        .fn_idx;

    assert_eq!(
        VmRuntime::call(&mut app.world, mid, FnId(count_idx), &[]).unwrap(),
        Val::u32(7)
    );
    assert_eq!(
        VmRuntime::call(&mut app.world, mid, FnId(label_len_idx), &[]).unwrap(),
        Val::u32(2)
    );

    let err = VmRuntime::call(&mut app.world, mid, FnId(long_idx), &[Val::u32(99)])
        .expect_err("tight string budget must trap during whole-model assignment");
    assert!(
        matches!(err, VmError::ResourceLimitExceeded | VmError::Trap(_)),
        "expected budget trap, got: {err:?}"
    );

    // Earlier scalar field `count` and `label` must BOTH be completely untouched!
    assert_eq!(
        VmRuntime::call(&mut app.world, mid, FnId(count_idx), &[]).unwrap(),
        Val::u32(7),
        "earlier scalar field `count` was partially mutated before trap!"
    );
    assert_eq!(
        VmRuntime::call(&mut app.world, mid, FnId(label_len_idx), &[]).unwrap(),
        Val::u32(2),
        "`label` must remain untouched after trap"
    );

    // Relax budget and confirm the exact same whole-model assignment commits all fields.
    app.world
        .resource_mut::<VmRuntime>()
        .unwrap()
        .set_vm_limits(VmLimits::default());
    VmRuntime::call(&mut app.world, mid, FnId(long_idx), &[Val::u32(99)])
        .expect("whole-model assign succeeds with normal budget");
    assert_eq!(
        VmRuntime::call(&mut app.world, mid, FnId(count_idx), &[]).unwrap(),
        Val::u32(99)
    );
    assert_eq!(
        VmRuntime::call(&mut app.world, mid, FnId(label_len_idx), &[]).unwrap(),
        Val::u32(32)
    );
}

// =========================================================================
// P1-4: Local query `.copied()` / `.cloned()` & `Handle` field writes
// =========================================================================

#[test]
fn p1_4_query_copied_rejects_non_copy_local_component() {
    let src = r#"
        #[component]
        #[derive(Clone)]
        pub struct LabelTag {
            pub label: String,
        }

        #[event]
        fn on_tap(event: event!(Tap), tags: query!(LabelTag)) {
            let _ = tags.get(event.target).copied();
        }
    "#;
    let err = Compiler::new()
        .compile_str(src)
        .expect_err("query.get(e).copied() on non-Copy component must fail");
    let msg = err.to_string();
    assert!(
        msg.contains("Copy") && msg.contains("cloned"),
        "expected Copy bound diagnostic suggesting .cloned(), got: {msg}"
    );
}

const AMBER_PRIMARY: Color = Color::rgb(242, 184, 64);
const OCEAN_PRIMARY: Color = Color::rgb(64, 196, 220);

fn install_themes(app: &mut Headless) {
    app.register_theme(
        Theme::dark()
            .with_info(ThemeInfo::new("amber", "Amber", ""))
            .with(ColorToken::Primary, AMBER_PRIMARY),
    );
    app.register_theme(
        Theme::light()
            .with_info(ThemeInfo::new("ocean", "Ocean", ""))
            .with(ColorToken::Primary, OCEAN_PRIMARY),
    );
}

fn active_primary(app: &Headless) -> Color {
    app.world
        .resource::<Theme>()
        .expect("Theme")
        .resolve(ColorToken::Primary)
}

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
        (
            now_ms,
            InputEvent::PointerDown {
                button: mirui::surface::PointerButton::Primary,
                kind,
                id: 0,
                x,
                y,
            },
        ),
        (
            now_ms + 50,
            InputEvent::PointerUp {
                button: mirui::surface::PointerButton::Primary,
                kind,
                id: 0,
                x,
                y,
            },
        ),
    ] {
        app.world
            .resource_mut::<MonoClock>()
            .unwrap()
            .set_ns(u64::from(at) * 1_000_000);
        mirui::input::event::dispatch_input(&mut app.world, Some(root), &event, at, 120, 120);
        mirui::__macro_support::flush_entity_events(&mut app.world).expect("flush events");
    }
    app.step();
}

#[test]
fn p1_4_query_cloned_produces_independent_owned_clone_for_string_and_theme_id() {
    let src = r#"
        use mirui::prelude::{ColorToken, ThemeId};

        #[model(export)]
        #[derive(Default)]
        pub struct Probe {
            #[observe]
            pub cloned_label: String,
            #[observe]
            pub stored_label: String,
            #[observe]
            pub theme_name: String,
        }

        #[model]
        impl Probe {
            pub fn new() -> Self { Self::default() }
            pub fn record(&mut self, cloned: String, stored: String, theme: String) {
                self.cloned_label = cloned;
                self.stored_label = stored;
                self.theme_name = theme;
            }
            pub fn cloned_len(&self) -> u32 { self.cloned_label.len() as u32 }
            pub fn stored_len(&self) -> u32 { self.stored_label.len() as u32 }
            pub fn theme_len(&self) -> u32 { self.theme_name.len() as u32 }
        }

        #[component]
        #[derive(Clone)]
        pub struct RichTag {
            pub label: String,
            pub fallback: Option<ThemeId>,
        }

        #[event]
        fn clone_and_mutate(
            event: event!(Tap),
            probe: model!(Probe),
            tags: query!(RichTag),
            commands: commands!(),
        ) {
            if let Some(mut copy) = tags.get(event.target).cloned() {
                copy.label.push_str("_mut");
                let theme_str = match &copy.fallback {
                    Some(t) => {
                        commands.set_theme(t);
                        String::from(t.as_str())
                    }
                    None => String::new(),
                };
                // Original component on entity must remain completely untouched.
                let mut orig_label = String::new();
                if let Some(orig) = tags.get(event.target) {
                    orig_label = orig.label.clone();
                }
                probe.record(copy.label, orig_label, theme_str);
            }
        }

        #[compose(export)]
        pub fn panel(probe: model!(Probe)) {
            ui! {
                Column (width: 120, height: 120) {
                    View (id: "btn", width: 120, height: 40, bg_color: ColorToken::Primary) [
                        RichTag {
                            label: String::from("base"),
                            fallback: Some(ThemeId::new("ocean")),
                        },
                    ] on Tap(clone_and_mutate::callback(probe.clone()))
                }
            }
        }
    "#;

    let out = Compiler::new().compile_str(src).expect("compile cloned");
    let cloned_len_idx = out.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "cloned_len")
        .unwrap()
        .fn_idx;
    let stored_len_idx = out.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "stored_len")
        .unwrap()
        .fn_idx;
    let theme_len_idx = out.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "theme_len")
        .unwrap()
        .fn_idx;

    let module = load_mirx(out.mrvm_bytes);
    let mut app = App::headless(120, 120);
    app.with_default_systems();
    app.add_resource(MonoClock::manual(0));
    install_themes(&mut app);
    let root = app.spawn_root().id();
    let mid = app.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut app.world, root, mid, "panel", &[]).unwrap();
    app.step();

    // Exactly 1 live native handle for the mounted `Option<ThemeId>`.
    assert_eq!(
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .native_handle_counts()
            .0,
        1
    );

    // Tap twice: mutating the cloned `String` must NEVER mutate the stored component
    // `String`, and temporary cloned `ThemeId` handles must be freed after each tap!
    let (x, y) = center_of(&app, "btn");
    tap(&mut app, root, 1000, x, y);
    assert_eq!(active_primary(&app), OCEAN_PRIMARY);
    assert_eq!(
        VmRuntime::call(&mut app.world, mid, FnId(cloned_len_idx), &[]).unwrap(),
        Val::u32(8), // "base_mut"
    );
    assert_eq!(
        VmRuntime::call(&mut app.world, mid, FnId(stored_len_idx), &[]).unwrap(),
        Val::u32(4), // "base" (NOT aliased!)
    );
    assert_eq!(
        VmRuntime::call(&mut app.world, mid, FnId(theme_len_idx), &[]).unwrap(),
        Val::u32(5), // "ocean"
    );
    assert_eq!(
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .native_handle_counts()
            .0,
        1,
        "cloned ThemeId temporary must be released when event frame returns"
    );

    // Tap a second time to verify component's ThemeId and String are still intact & uncorrupted.
    tap(&mut app, root, 2000, x, y);
    assert_eq!(
        VmRuntime::call(&mut app.world, mid, FnId(stored_len_idx), &[]).unwrap(),
        Val::u32(4),
    );
    assert_eq!(
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .native_handle_counts()
            .0,
        1
    );

    // Despawn + unload must reclaim all handles cleanly.
    let child = app.world.get::<Children>(root).unwrap().0[0];
    despawn_subtree(&mut app.world, child);
    assert!(VmRuntime::unload(&mut app.world, mid));
    assert_eq!(
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .native_handle_counts()
            .0,
        0
    );
}

#[test]
fn p1_4_direct_and_reactive_handle_field_writes_preserve_lifecycle() {
    let src = r#"
        use mirui::prelude::{ColorToken, ThemeId};

        #[model(export)]
        #[derive(Default)]
        pub struct Switch {
            #[observe]
            pub use_ocean: bool,
        }

        #[model]
        impl Switch {
            pub fn new() -> Self { Self::default() }
            pub fn toggle(&mut self) {
                self.use_ocean = !self.use_ocean;
            }
        }

        #[component]
        pub struct ThemeChoice(pub ThemeId);

        #[component]
        pub struct FallbackTheme {
            pub fallback: Option<ThemeId>,
        }

        #[component]
        pub struct ReactiveThemeBadge {
            #[property]
            pub theme: ThemeId,
        }

        impl Default for ReactiveThemeBadge {
            fn default() -> Self {
                Self {
                    theme: ThemeId::new("amber"),
                }
            }
        }

        #[view(component = ReactiveThemeBadge, name = "ReactiveThemeBadge", priority = 60)]
        pub fn render_badge(_comp: component!(), _paint: paint!()) {}

        #[event]
        fn mutate_direct(
            event: event!(Tap),
            choices: query!(mut ThemeChoice),
            fallbacks: query!(mut FallbackTheme),
            commands: commands!(),
        ) {
            if let Some(fb) = fallbacks.get(event.target) {
                if let Some(ref current) = fb.fallback {
                    commands.set_theme(current);
                    fb.fallback = None;
                    return;
                }
                fb.fallback = Some(ThemeId::new("ocean"));
            }
            if let Some(c) = choices.get(event.target) {
                c.0 = ThemeId::new("amber");
                commands.set_theme(&c.0);
            }
        }

        #[event]
        fn apply_reactive(
            event: event!(Tap),
            badges: query!(ReactiveThemeBadge),
            commands: commands!(),
        ) {
            if let Some(b) = badges.get(event.target) {
                commands.set_theme(&b.theme);
            }
        }

        #[compose(export)]
        pub fn panel(sw: model!(Switch)) {
            ui! {
                Column (width: 120, height: 120, gap: 4) {
                    View (id: "direct_btn", width: 120, height: 40, bg_color: ColorToken::Primary) [
                        ThemeChoice(ThemeId::new("ocean")),
                        FallbackTheme { fallback: Some(ThemeId::new("ocean")) },
                    ] on Tap(mutate_direct::callback())
                    ReactiveThemeBadge (
                        id: "reactive_btn",
                        theme: ${ if sw.use_ocean() { ThemeId::new("ocean") } else { ThemeId::new("amber") } },
                        width: 120,
                        height: 40,
                        bg_color: ColorToken::Secondary
                    ) on Tap(apply_reactive::callback())
                }
            }
        }
    "#;

    let out = Compiler::new()
        .compile_str(src)
        .expect("compile Handle field writes");
    let toggle_idx = out.summary.models[0]
        .methods
        .iter()
        .find(|m| m.name == "toggle")
        .unwrap()
        .fn_idx;

    let module = load_mirx(out.mrvm_bytes);
    let mut app = App::headless(120, 120);
    app.with_default_systems();
    app.add_resource(MonoClock::manual(0));
    install_themes(&mut app);
    let root = app.spawn_root().id();
    let mid = app.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut app.world, root, mid, "panel", &[]).unwrap();
    app.step();

    // 3 handles initially: direct_btn ThemeChoice + direct_btn FallbackTheme(Some) + reactive_btn ThemeChoice
    assert_eq!(
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .native_handle_counts()
            .0,
        3
    );

    // 1. Tap direct_btn: applies ocean, overwrites `fb.fallback = None` (frees 1 handle -> 2 live).
    let (dx, dy) = center_of(&app, "direct_btn");
    tap(&mut app, root, 1000, dx, dy);
    assert_eq!(active_primary(&app), OCEAN_PRIMARY);
    assert_eq!(
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .native_handle_counts()
            .0,
        2,
        "clearing Option<ThemeId> to None via LocalCompStoreField must free the old handle"
    );

    // 2. Tap direct_btn again: sets `fb.fallback = Some("ocean")` and overwrites `c.0 = ThemeId::new("amber")`.
    tap(&mut app, root, 2000, dx, dy);
    assert_eq!(active_primary(&app), AMBER_PRIMARY);
    assert_eq!(
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .native_handle_counts()
            .0,
        3,
        "overwriting ThemeChoice(ThemeId) via LocalCompStoreField must reclaim old handle without leaking"
    );

    // 3. Toggle Switch model -> reactive component write updates reactive_btn's ThemeChoice to "ocean".
    VmRuntime::call(&mut app.world, mid, FnId(toggle_idx), &[]).unwrap();
    flush_signal_dirty(&mut app.world);
    app.step();
    assert_eq!(
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .native_handle_counts()
            .0,
        3,
        "reactive LocalCompStoreField write must reclaim previous ThemeId handle"
    );
    let (rx, ry) = center_of(&app, "reactive_btn");
    tap(&mut app, root, 3000, rx, ry);
    assert_eq!(active_primary(&app), OCEAN_PRIMARY);

    // 4. Hot-reload preserves all 3 handles and behavior.
    VmRuntime::reload_module(&mut app.world, mid, &module).unwrap();
    app.step();
    assert_eq!(
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .native_handle_counts()
            .0,
        3
    );

    // 5. Despawn + unload reclaims every handle.
    let child = app.world.get::<Children>(root).unwrap().0[0];
    despawn_subtree(&mut app.world, child);
    assert!(VmRuntime::unload(&mut app.world, mid));
    assert_eq!(
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .native_handle_counts()
            .0,
        0
    );
}

// =========================================================================
// P1-5: Inline `mod` logical directory & scoped `macro_rules!` resolution
// =========================================================================

#[test]
fn p1_5_inline_mod_resolves_logical_subdir_virtual_and_fs() {
    let root = r#"
        mod outer {
            mod inner;
            pub fn val() -> i32 {
                inner::val()
            }
        }

        pub fn run() -> i32 {
            outer::val()
        }
    "#;

    // 1. VirtualLoader: `outer/inner.rs` MUST win over a sibling `inner.rs`.
    let mut subs = BTreeMap::new();
    subs.insert(
        "outer/inner.rs".to_string(),
        "pub fn val() -> i32 { 42 }".to_string(),
    );
    subs.insert(
        "inner.rs".to_string(),
        "pub fn val() -> i32 { -1 }".to_string(),
    );

    let out = Compiler::new()
        .compile_sources(root, &subs)
        .expect("compile virtual inline mod with logical subdir");
    let module = load_mrvm(out.mrvm_bytes);
    let mut app = App::headless(64, 64);
    let mid = VmRuntime::instantiate_module(&mut app.world, &module).expect("instantiate");
    assert_eq!(
        VmRuntime::call_named(&mut app.world, mid, "run", &[]).unwrap(),
        Val::i32(42)
    );

    // 2. FsLoader (`compile_file`): `outer/inner.rs` MUST be loaded (NOT sibling `inner.rs`).
    let dir = TempDir(std::env::temp_dir().join(format!(
        "mircc_inline_mod_dir_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("time")
            .as_nanos()
    )));
    std::fs::create_dir_all(dir.0.join("outer")).expect("mkdir outer");
    let lib_path = dir.0.join("lib.rs");
    let outer_inner = dir.0.join("outer/inner.rs");
    let decoy_inner = dir.0.join("inner.rs");
    std::fs::write(&lib_path, root).expect("write lib.rs");
    std::fs::write(&outer_inner, "pub fn val() -> i32 { 77 }").expect("write outer/inner.rs");
    std::fs::write(&decoy_inner, "pub fn val() -> i32 { -99 }").expect("write decoy inner.rs");

    let fs_out = Compiler::new()
        .compile_file(&lib_path)
        .expect("compile_file inline mod logical subdir");
    assert_eq!(
        fs_out.summary.source_files,
        vec![
            lib_path.display().to_string(),
            outer_inner.display().to_string(),
        ]
    );
    let fs_module = load_mrvm(fs_out.mrvm_bytes);
    let fs_mid = VmRuntime::instantiate_module(&mut app.world, &fs_module).expect("instantiate");
    assert_eq!(
        VmRuntime::call_named(&mut app.world, fs_mid, "run", &[]).unwrap(),
        Val::i32(77)
    );
}

#[test]
fn p1_5_scoped_macro_rules_isolates_siblings_and_supports_export_and_macro_use() {
    let src = r#"
        #[macro_use]
        mod helpers {
            macro_rules! plus_one {
                ($x:expr) => { $x + 1 };
            }
        }

        mod a {
            macro_rules! tag {
                () => { 1 };
            }
            macro_rules! def_val {
                () => {
                    pub const ITEM: i32 = 10;
                };
            }
            def_val!();
            pub fn val() -> i32 {
                tag!()
            }
        }

        mod b {
            macro_rules! tag {
                () => { 2 };
            }
            macro_rules! def_val {
                () => {
                    pub const ITEM: i32 = 20;
                };
            }
            def_val!();
            pub fn val() -> i32 {
                tag!()
            }
        }

        mod c {
            #[macro_export]
            macro_rules! exported_scale {
                ($x:expr) => { $x * 3 };
            }
        }

        pub fn a_val() -> i32 { a::val() }
        pub fn b_val() -> i32 { b::val() }
        pub fn items_sum() -> i32 { a::ITEM + b::ITEM }
        pub fn combined() -> i32 { plus_one!(exported_scale!(5)) }
    "#;

    let out = Compiler::new()
        .compile_str(src)
        .expect("compile scoped macro_rules! module");
    let module = load_mrvm(out.mrvm_bytes);
    let mut app = App::headless(64, 64);
    let mid = VmRuntime::instantiate_module(&mut app.world, &module).expect("instantiate");

    assert_eq!(
        VmRuntime::call_named(&mut app.world, mid, "a_val", &[]).unwrap(),
        Val::i32(1)
    );
    assert_eq!(
        VmRuntime::call_named(&mut app.world, mid, "b_val", &[]).unwrap(),
        Val::i32(2)
    );
    assert_eq!(
        VmRuntime::call_named(&mut app.world, mid, "items_sum", &[]).unwrap(),
        Val::i32(30)
    );
    assert_eq!(
        VmRuntime::call_named(&mut app.world, mid, "combined", &[]).unwrap(),
        Val::i32(16)
    );
}
