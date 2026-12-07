//! End-to-end native-vs-VM parity tests for typed `#[view]` lowering into
//! MRVM Section 20 `ViewSchema` (without `replace_views`).

mod support;

use std::cell::Cell;

use mircc::Compiler;
use mirui::app::App;
use mirui::prelude::*;
use mirui::surface::framebuf::FramebufSurface;
use mirui::types::PhysicalRect;
use mirui::ui::{IdMap, ViewRegistry};
use mirvm::Module;
use mirvm::format::{ViewModelWatch, ViewSchema};
use mirvm::runtime::{MirvmAppExt, ModuleId, VmComponentInstance, VmComponentKeys, VmRuntime};
use mirvm::val::Val;
use support::Headless;
use support::conformance::pixels;

macro_rules! dual_module {
    ($mod_name:ident { $($source:tt)* }) => {
        #[allow(dead_code, unused_imports)]
        mod $mod_name {
            $($source)*

            pub const SOURCE: &str = stringify!($($source)*);
        }
    };
}

thread_local! {
    static FLUSHED: Cell<bool> = const { Cell::new(false) };
}

fn flush(_: &[u8], _: PhysicalRect) {
    FLUSHED.with(|flushed| flushed.set(true));
}

fn repaints(app: &mut Headless) -> bool {
    FLUSHED.with(|flushed| flushed.set(false));
    app.render_dirty().expect("render");
    FLUSHED.with(Cell::take)
}

fn registered(app: &Headless) -> usize {
    app.world
        .resource::<ViewRegistry>()
        .expect("registry")
        .len()
}

fn compile_typed(name: &str, src: &str) -> (Module, Vec<u8>) {
    let out = Compiler::new()
        .with_module_name(name)
        .with_new_pipeline()
        .compile_str(src)
        .unwrap_or_else(|error| panic!("compile `{name}` failed:\n{error}"));
    let module = Module::from_mrvm(out.mrvm_bytes.clone()).expect("verify module");
    (module, out.mrvm_bytes)
}

fn model_slot(app: &Headless, module_id: ModuleId, idx: usize) -> mirvm::model::ModelSlotId {
    app.world
        .resource::<VmRuntime>()
        .expect("vm runtime")
        .module_model_slots(module_id)
        .expect("module slots")[idx]
}

// ============================================================================
// 1. Basic #[view]: paint!(), component!(), entity!(), res!(Theme), dirty
//    isolation, layout invalidation, and #[install] with_widget(mark::view())
// ============================================================================

dual_module!(basic_mod {
    use mirui::ecs::Entity;
    use mirui::prelude::*;
    use mirui::render::command::DrawCommand;
    use mirui::types::{Color, Fixed, Rect};

    #[component]
    pub struct Mark {
        pub inset: i32,
        pub accent: Color,
    }

    #[component]
    pub struct Other {
        pub tag: i32,
    }

    #[view(component = Mark, priority = 70)]
    pub fn draw_mark(
        ctx: paint!(),
        mark: component!(),
        entity: entity!(),
        theme: res!(Theme),
    ) {
        let _ = entity;
        let area = ctx.rect();
        let transform = ctx.transform();
        ctx.draw(&DrawCommand::Fill {
            area,
            transform,
            quad: None,
            color: mark.accent,
            radius: Fixed::from_int(3),
            opa: 255,
        });
        let inset = Fixed::from_int(mark.inset);
        let inner = Rect::new(
            area.x + inset,
            area.y + inset,
            area.w - inset * Fixed::from_int(2),
            area.h - inset * Fixed::from_int(2),
        );
        ctx.draw(&DrawCommand::Fill {
            area: inner,
            transform,
            quad: None,
            color: theme.resolve(ColorToken::Primary),
            radius: Fixed::from_int(2),
            opa: 255,
        });
        ctx.draw(&DrawCommand::Border {
            area,
            transform,
            quad: None,
            color: Color::rgb(15, 25, 40),
            width: ctx.style().border_width,
            radius: Fixed::from_int(3),
            opa: 220,
        });
    }

    #[install(export)]
    pub fn setup(app: &mut Setup<'_>) {
        app.with_widget(draw_mark::view());
    }

    #[compose(export)]
    pub fn scene() -> Entity {
        ui! {
            View (width: 48, height: 48) {
                View (id: "mark", width: 36, height: 36, border_width: 2) [
                    Mark { inset: 6, accent: Color::rgb(210, 50, 60) },
                    Other { tag: 1 },
                ]
            }
        }
    }
});

#[test]
fn basic_view_paint_component_entity_res_theme_and_dirty_isolation() {
    let mut native: Headless = App::headless(48, 48);
    native.with_default_widgets();
    native.with_widget(basic_mod::draw_mark::view());
    let nroot = native.spawn_root().id();
    native.compose(nroot, basic_mod::scene());
    let native_initial = pixels(&mut native);

    let (module, _) = compile_typed("basic_view", basic_mod::SOURCE);
    {
        let mv = module.view().expect("module view");
        assert_eq!(mv.iter_views().count(), 1);
        let entry = mv.view_at(0).expect("view entry");
        assert_eq!(mv.get_str(entry.name_str_idx), Some("draw_mark"));
        assert_eq!(entry.priority, 70);
        assert_eq!(entry.invalidation, ViewSchema::VISUAL);
        assert_eq!(entry.query_deps().len(), 0);
        assert_eq!(entry.watches().len(), 0);
    }

    let mut vm: Headless = App::new(FramebufSurface::new(48, 48, flush));
    vm.with_default_widgets();
    let vroot = vm.spawn_root().id();
    let builtins = registered(&vm);
    let handle = vm.load_module(&module).expect("load module");
    let id = handle.id();
    assert_eq!(registered(&vm), builtins + 1);
    vm.install_module(&handle).expect("install module");
    VmRuntime::mount(&mut vm.world, vroot, id, "scene", &[]).expect("mount");
    assert_eq!(
        pixels(&mut vm),
        native_initial,
        "basic typed #[view] must match native pixel-for-pixel"
    );

    let entity = vm.world.resource::<IdMap>().unwrap().get("mark").unwrap();
    assert!(!repaints(&mut vm), "settled frame must not repaint");

    // Touching Other (component 1) must not mark the view dirty.
    let other_key = vm
        .world
        .resource::<VmComponentKeys>()
        .unwrap()
        .key(id, 1)
        .unwrap();
    vm.world
        .get_dynamic_mut::<VmComponentInstance>(entity, other_key)
        .unwrap()
        .fields
        .as_mut_slice()[0] = Val::i32(99);
    assert!(
        !repaints(&mut vm),
        "mutating an unrelated component must not repaint the view"
    );

    // Touching Mark (component 0) must repaint and match native after the same edit.
    let mark_key = vm
        .world
        .resource::<VmComponentKeys>()
        .unwrap()
        .key(id, 0)
        .unwrap();
    vm.world
        .get_dynamic_mut::<VmComponentInstance>(entity, mark_key)
        .unwrap()
        .fields
        .as_mut_slice()[0] = Val::i32(10);
    assert!(repaints(&mut vm), "mutating Mark must repaint the view");

    let nentity = native
        .world
        .resource::<IdMap>()
        .unwrap()
        .get("mark")
        .unwrap();
    native
        .world
        .get_mut::<basic_mod::Mark>(nentity)
        .unwrap()
        .inset = 10;
    let native_updated = pixels(&mut native);
    assert_ne!(native_updated, native_initial);
    assert_eq!(
        pixels(&mut vm),
        native_updated,
        "updated typed #[view] must match native pixel-for-pixel"
    );
}

#[test]
fn view_invalidation_layout_and_custom_name_encoded_in_section_20() {
    let src = r#"
        use mirui::prelude::*;
        use mirui::render::command::DrawCommand;
        use mirui::types::{Color, Fixed};

        const PRIO: u8 = 85;

        #[component]
        pub struct BoxMark {
            pub active: bool,
        }

        #[view(
            component = BoxMark,
            name = "custom_box_mark",
            priority = PRIO,
            invalidation = Layout
        )]
        pub fn paint_box(ctx: paint!(), mark: component!()) {
            if mark.active {
                ctx.draw(&DrawCommand::Fill {
                    area: ctx.rect(),
                    transform: ctx.transform(),
                    quad: None,
                    color: Color::rgb(40, 180, 90),
                    radius: Fixed::ZERO,
                    opa: 255,
                });
            }
        }
    "#;
    let (module, _) = compile_typed("layout_view", src);
    let mv = module.view().expect("module view");
    assert_eq!(mv.iter_views().count(), 1);
    let entry = mv.view_at(0).expect("view entry");
    assert_eq!(mv.get_str(entry.name_str_idx), Some("custom_box_mark"));
    assert_eq!(entry.priority, 85);
    assert_eq!(entry.invalidation, ViewSchema::LAYOUT);
}

// ============================================================================
// 2. #[view] reading another entity via query!(...) (module component + Style)
// ============================================================================

dual_module!(query_mod {
    use mirui::prelude::*;
    use mirui::render::command::DrawCommand;
    use mirui::types::{Color, Fixed, Rect};
    use mirui::ui::Style;

    #[model]
    pub struct Trigger {
        #[observe]
        pub step: i32,
    }

    #[model]
    impl Trigger {
        pub fn new() -> Self {
            Self { step: 0 }
        }

        pub fn advance(&mut self) {
            self.step += 1;
        }
    }

    #[component]
    pub struct Peer {
        pub bar: i32,
        pub tint: Color,
    }

    #[component]
    pub struct Reader;

    #[view(component = Reader, priority = 70)]
    pub fn draw_reader(
        ctx: paint!(),
        peers: query!(Peer),
        peer_styles: query!(Style; with Peer;),
    ) {
        let mut bar = 4;
        let mut tint = Color::rgb(80, 80, 80);
        for p in peers {
            bar = p.bar;
            tint = p.tint;
        }
        let mut bw = Fixed::from_int(1);
        for s in peer_styles {
            bw = s.border_width;
        }
        let area = ctx.rect();
        let transform = ctx.transform();
        ctx.draw(&DrawCommand::Fill {
            area: Rect::new(area.x, area.y, Fixed::from_int(bar), area.h),
            transform,
            quad: None,
            color: tint,
            radius: Fixed::ZERO,
            opa: 255,
        });
        ctx.draw(&DrawCommand::Border {
            area,
            transform,
            quad: None,
            color: Color::rgb(240, 220, 40),
            width: bw,
            radius: Fixed::ZERO,
            opa: 255,
        });
    }

    #[system]
    pub fn apply_step(
        trigger: model!(Trigger),
        peers: query!(mut Peer),
        peer_styles: query!(mut Style; with Peer;),
    ) {
        let step = trigger.step();
        if step == 1 {
            for p in peers {
                if p.bar != 22 {
                    p.bar = 22;
                    p.tint = Color::rgb(30, 170, 220);
                }
            }
        } else if step == 2 {
            for s in peer_styles {
                if s.border_width != Fixed::from_int(4) {
                    s.border_width = Fixed::from_int(4);
                }
            }
        }
    }

    #[install(export)]
    pub fn setup(app: &mut Setup<'_>, trigger: model!(Trigger)) {
        app.with_widget(draw_reader::view());
        app.add_system(apply_step::system(trigger));
    }

    #[compose(export)]
    pub fn scene() -> Entity {
        ui! {
            Row (width: 48, height: 32) {
                View (id: "peer", width: 12, height: 32, border_width: 1) [
                    Peer { bar: 10, tint: Color::rgb(200, 90, 40) },
                ]
                View (id: "reader", width: 32, height: 32) [
                    Reader,
                ]
            }
        }
    }
});

#[test]
fn query_view_reads_other_entity_module_component_and_style_parity() {
    let mut native: Headless = App::headless(48, 32);
    native.with_default_widgets();
    let ntrigger = native.add_model(query_mod::Trigger::new()).finish();
    native.with_widget(query_mod::draw_reader::view());
    native.add_system(query_mod::apply_step::system(ntrigger.clone()));
    let nroot = native.spawn_root().id();
    native.compose(nroot, query_mod::scene());
    native.step();
    let native_0 = pixels(&mut native);

    let (module, _) = compile_typed("query_view", query_mod::SOURCE);
    {
        let mv = module.view().expect("module view");
        assert_eq!(mv.iter_views().count(), 1);
        let entry = mv.view_at(0).expect("view entry");
        let deps: Vec<u16> = entry.query_deps().collect();
        assert_eq!(
            deps.len(),
            2,
            "query_deps must include both local Peer and native Style"
        );
        assert!(
            deps.iter()
                .any(|&d| d & mirui_schema::ecs::NATIVE_COMP_BIT != 0),
            "query_deps must record the native Style component dep: {deps:?}"
        );
    }

    let mut vm: Headless = App::new(FramebufSurface::new(48, 32, flush));
    vm.with_default_widgets();
    let vroot = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    let id = handle.id();
    let slot = model_slot(&vm, id, 0);
    vm.install_module(&handle).expect("install");
    VmRuntime::mount(&mut vm.world, vroot, id, "scene", &[]).expect("mount");
    vm.step();
    assert_eq!(
        pixels(&mut vm),
        native_0,
        "initial query #[view] must match native pixels"
    );
    assert!(!repaints(&mut vm), "settled after initial render");

    // Step 1: mutate the peer entity's local Peer component -> must trigger repaint!
    mirui::__macro_support::with_world_scope(&mut native.world, || ntrigger.advance());
    native.step();
    let native_1 = pixels(&mut native);
    assert_ne!(native_1, native_0);

    vm.call_model_method(id, slot, "advance", &[])
        .expect("advance 1");
    FLUSHED.with(|f| f.set(false));
    vm.step();
    assert!(
        FLUSHED.with(Cell::take),
        "mutating queried local Peer component must invalidate the view"
    );
    assert_eq!(
        pixels(&mut vm),
        native_1,
        "pixels after Peer change must match native"
    );
    FLUSHED.with(|f| f.set(false));
    vm.step();
    assert!(!FLUSHED.with(Cell::take), "settled after Peer change");

    // Step 2: mutate the peer entity's native Style component -> must trigger repaint!
    mirui::__macro_support::with_world_scope(&mut native.world, || ntrigger.advance());
    native.step();
    let native_2 = pixels(&mut native);
    assert_ne!(native_2, native_1);

    vm.call_model_method(id, slot, "advance", &[])
        .expect("advance 2");
    FLUSHED.with(|f| f.set(false));
    vm.step();
    assert!(
        FLUSHED.with(Cell::take),
        "mutating queried native Style component must invalidate the view"
    );
    assert_eq!(
        pixels(&mut vm),
        native_2,
        "pixels after Style change must match native"
    );
    FLUSHED.with(|f| f.set(false));
    vm.step();
    assert!(!FLUSHED.with(Cell::take), "settled after Style change");
}

// ============================================================================
// 3A. #[view] watching model!(component.field, watch(..)) and
//     model!(optional component.field, watch(..))
// ============================================================================

dual_module!(watch_mod {
    use mirui::prelude::*;
    use mirui::render::command::DrawCommand;
    use mirui::types::{Color, Fixed, Rect};

    #[model]
    pub struct Counter {
        #[observe]
        pub value: i32,
        #[observe]
        pub ignored: i32,
    }

    #[model]
    impl Counter {
        pub fn new() -> Self {
            Self {
                value: 6,
                ignored: 0,
            }
        }

        pub fn set_value(&mut self, v: i32) {
            self.value = v;
        }

        pub fn set_ignored(&mut self, v: i32) {
            self.ignored = v;
        }
    }

    #[component]
    pub struct RequiredMeter {
        pub counter: model!(Counter),
    }

    #[component]
    pub struct OptionalMeter {
        pub counter: model!(optional Counter),
    }

    #[view(component = RequiredMeter, priority = 70)]
    pub fn draw_required(
        ctx: paint!(),
        counter: model!(component.counter, watch(value)),
    ) {
        let area = ctx.rect();
        ctx.draw(&DrawCommand::Fill {
            area: Rect::new(
                area.x,
                area.y,
                Fixed::from_int(counter.value),
                area.h,
            ),
            transform: ctx.transform(),
            quad: None,
            color: Color::rgb(40, 190, 80),
            radius: Fixed::ZERO,
            opa: 255,
        });
    }

    #[view(component = OptionalMeter, priority = 70)]
    pub fn draw_optional(
        ctx: paint!(),
        counter: model!(optional component.counter, watch(value)),
    ) {
        let area = ctx.rect();
        let (w, color) = match counter {
            Some(c) => (c.value, Color::rgb(40, 110, 230)),
            None => (4, Color::rgb(160, 70, 180)),
        };
        ctx.draw(&DrawCommand::Fill {
            area: Rect::new(area.x, area.y, Fixed::from_int(w), area.h),
            transform: ctx.transform(),
            quad: None,
            color,
            radius: Fixed::ZERO,
            opa: 255,
        });
    }

    #[install(export)]
    pub fn setup(app: &mut Setup<'_>) {
        app.with_widget(draw_required::view());
        app.with_widget(draw_optional::view());
    }

    #[compose(export)]
    pub fn scene(counter: model!(Counter)) -> Entity {
        ui! {
            Row (width: 72, height: 24) {
                View (width: 24, height: 24) [
                    RequiredMeter { counter: counter.clone() },
                ]
                View (width: 24, height: 24) [
                    OptionalMeter { counter: Some(counter.clone()) },
                ]
                View (width: 24, height: 24) [
                    OptionalMeter { counter: None },
                ]
            }
        }
    }
});

#[test]
fn model_watch_required_and_optional_component_fields_match_native() {
    let mut native: Headless = App::headless(72, 24);
    native.with_default_widgets();
    native.with_widget(watch_mod::draw_required::view());
    native.with_widget(watch_mod::draw_optional::view());
    let ncounter = native.add_model(watch_mod::Counter::new()).finish();
    let nroot = native.spawn_root().id();
    native.compose(nroot, watch_mod::scene(ncounter.clone()));
    let native_0 = pixels(&mut native);

    let (module, _) = compile_typed("watch_view", watch_mod::SOURCE);
    {
        let mv = module.view().expect("module view");
        assert_eq!(mv.iter_views().count(), 2);
        let req = mv.view_at(0).expect("required view");
        let opt = mv.view_at(1).expect("optional view");
        let req_watches: Vec<_> = req.watches().collect();
        let opt_watches: Vec<_> = opt.watches().collect();
        assert_eq!(req_watches.len(), 1);
        assert_eq!(req_watches[0].flags, 0);
        assert_eq!(opt_watches.len(), 1);
        assert_eq!(opt_watches[0].flags, ViewModelWatch::OPTIONAL);
    }

    let mut vm: Headless = App::new(FramebufSurface::new(72, 24, flush));
    vm.with_default_widgets();
    let vroot = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    let id = handle.id();
    let slot = model_slot(&vm, id, 0);
    vm.install_module(&handle).expect("install");
    VmRuntime::mount(&mut vm.world, vroot, id, "scene", &[]).expect("mount");
    assert_eq!(
        pixels(&mut vm),
        native_0,
        "initial required+optional model watch views must match native"
    );
    assert!(!repaints(&mut vm), "settled after initial render");

    // Mutating an unwatched #[observe] field must NOT repaint!
    vm.call_model_method(id, slot, "set_ignored", &[Val::i32(42)])
        .expect("set_ignored");
    assert!(
        !repaints(&mut vm),
        "mutating unwatched field `ignored` must not repaint views watching `value`"
    );

    // Mutating watched `value` MUST repaint both RequiredMeter and OptionalMeter(Some)!
    mirui::__macro_support::with_world_scope(&mut native.world, || ncounter.set_value(18));
    let native_1 = pixels(&mut native);
    assert_ne!(native_1, native_0);

    vm.call_model_method(id, slot, "set_value", &[Val::i32(18)])
        .expect("set_value");
    assert!(
        repaints(&mut vm),
        "mutating watched field `value` must repaint"
    );
    assert_eq!(
        pixels(&mut vm),
        native_1,
        "updated required+optional model watch views must match native"
    );
}

// ============================================================================
// 3B. #[view] watching module-level model!(M, watch(..))
// ============================================================================

#[mirui::compose]
fn native_bar(w: i32) {
    ui! {
        View (width: 32, height: 16) {
            View (width: w, height: 16, bg_color: Color::rgb(230, 140, 30))
        }
    };
}

#[test]
fn module_model_watch_view_triggers_and_matches_native_pixels() {
    let vm_src = r#"
        use mirui::prelude::*;
        use mirui::render::command::DrawCommand;
        use mirui::types::{Color, Fixed, Rect};

        #[model]
        pub struct Counter {
            #[observe]
            pub value: i32,
            #[observe]
            pub ignored: i32,
        }

        #[model]
        impl Counter {
            pub fn new() -> Self {
                Self {
                    value: 8,
                    ignored: 0,
                }
            }

            pub fn set_value(&mut self, v: i32) {
                self.value = v;
            }

            pub fn set_ignored(&mut self, v: i32) {
                self.ignored = v;
            }
        }

        #[component]
        pub struct GlobalBar;

        #[view(component = GlobalBar, priority = 70)]
        pub fn draw_global(ctx: paint!(), counter: model!(Counter, watch(value))) {
            let area = ctx.rect();
            ctx.draw(&DrawCommand::Fill {
                area: Rect::new(
                    area.x,
                    area.y,
                    Fixed::from_int(counter.value),
                    area.h,
                ),
                transform: ctx.transform(),
                quad: None,
                color: Color::rgb(230, 140, 30),
                radius: Fixed::ZERO,
                opa: 255,
            });
        }

        #[compose(export)]
        pub fn scene() -> Entity {
            ui! {
                View (width: 32, height: 16) [ GlobalBar ]
            }
        }
    "#;

    let (module, _) = compile_typed("module_model_view", vm_src);
    {
        let mv = module.view().expect("module view");
        assert_eq!(mv.iter_views().count(), 1);
        let entry = mv.view_at(0).expect("view");
        let watches: Vec<_> = entry.watches().collect();
        assert_eq!(watches.len(), 1);
        assert_eq!(watches[0].flags, ViewModelWatch::MODULE_MODEL);
        assert_eq!(watches[0].source, watches[0].model);
    }

    let render_native = |value: i32| {
        let mut app: Headless = App::headless(32, 16);
        app.with_default_widgets();
        let root = app.spawn_root().id();
        app.compose(root, native_bar(value));
        pixels(&mut app)
    };

    let mut vm: Headless = App::new(FramebufSurface::new(32, 16, flush));
    vm.with_default_widgets();
    let vroot = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    let id = handle.id();
    let slot = model_slot(&vm, id, 0);
    VmRuntime::mount(&mut vm.world, vroot, id, "scene", &[]).expect("mount");
    assert_eq!(pixels(&mut vm), render_native(8));
    assert!(!repaints(&mut vm));

    vm.call_model_method(id, slot, "set_ignored", &[Val::i32(7)])
        .expect("set_ignored");
    assert!(
        !repaints(&mut vm),
        "unwatched field change must not repaint module-model view"
    );

    vm.call_model_method(id, slot, "set_value", &[Val::i32(20)])
        .expect("set_value");
    assert!(
        repaints(&mut vm),
        "watched field change must repaint module-model view"
    );
    assert_eq!(pixels(&mut vm), render_native(20));
}

// ============================================================================
// 3C. #[view] watching a #[model(change = ..., watch(..))] revision getter
// ============================================================================

dual_module!(revision_mod {
    use mirui::prelude::*;
    use mirui::render::command::DrawCommand;
    use mirui::types::{Color, Fixed, Rect};

    #[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
    pub struct Change(u8);

    impl Change {
        pub const NONE: Self = Self(0);
        pub const VISUAL: Self = Self(1);
        pub const SAVE: Self = Self(2);

        pub const fn is_empty(self) -> bool {
            self.0 == 0
        }

        pub const fn intersects(self, other: Self) -> bool {
            (self.0 & other.0) != 0
        }

        pub const fn contains(self, other: Self) -> bool {
            (self.0 & other.0) == other.0
        }
    }

    #[model(change = Change, watch(visual = Change::VISUAL, save = Change::SAVE))]
    pub struct Gauge {
        pub level: i32,
    }

    #[model]
    impl Gauge {
        pub fn new() -> Self {
            Self { level: 6 }
        }

        pub fn save_only(&mut self) -> Change {
            self.level += 4;
            Change::SAVE
        }

        pub fn visual_update(&mut self, next: i32) -> Change {
            self.level = next;
            Change::VISUAL
        }
    }

    #[component]
    pub struct GaugeView {
        pub gauge: model!(Gauge),
    }

    #[view(component = GaugeView, priority = 70)]
    pub fn draw_gauge(
        ctx: paint!(),
        gauge: model!(component.gauge, watch(visual_revision)),
    ) {
        let area = ctx.rect();
        ctx.draw(&DrawCommand::Fill {
            area: Rect::new(area.x, area.y, Fixed::from_int(gauge.level), area.h),
            transform: ctx.transform(),
            quad: None,
            color: Color::rgb(90, 210, 170),
            radius: Fixed::ZERO,
            opa: 255,
        });
    }

    #[install(export)]
    pub fn setup(app: &mut Setup<'_>) {
        app.with_widget(draw_gauge::view());
    }

    #[compose(export)]
    pub fn scene(gauge: model!(Gauge)) -> Entity {
        ui! {
            View (width: 32, height: 16) [
                GaugeView { gauge: gauge.clone() },
            ]
        }
    }
});

#[test]
fn model_watch_revision_view_matches_native_triggers_and_pixels() {
    let mut native: Headless = App::headless(32, 16);
    native.with_default_widgets();
    native.with_widget(revision_mod::draw_gauge::view());
    let ngauge = native.add_model(revision_mod::Gauge::new()).finish();
    let nroot = native.spawn_root().id();
    native.compose(nroot, revision_mod::scene(ngauge.clone()));
    let native_0 = pixels(&mut native);

    let (module, _) = compile_typed("revision_view", revision_mod::SOURCE);
    let mut vm: Headless = App::new(FramebufSurface::new(32, 16, flush));
    vm.with_default_widgets();
    let vroot = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    let id = handle.id();
    let slot = model_slot(&vm, id, 0);
    vm.install_module(&handle).expect("install");
    VmRuntime::mount(&mut vm.world, vroot, id, "scene", &[]).expect("mount");
    assert_eq!(pixels(&mut vm), native_0);
    assert!(!repaints(&mut vm));

    // `save_only` advances `save_revision`, NOT `visual_revision` -> must not repaint.
    vm.call_model_method(id, slot, "save_only", &[])
        .expect("save_only");
    assert!(
        !repaints(&mut vm),
        "save_only must not repaint a view watching visual_revision"
    );

    // `visual_update` advances `visual_revision` -> must repaint and match native.
    mirui::__macro_support::with_world_scope(&mut native.world, || {
        let _ = ngauge.visual_update(22);
    });
    let native_1 = pixels(&mut native);
    assert_ne!(native_1, native_0);

    vm.call_model_method(id, slot, "visual_update", &[Val::i32(22)])
        .expect("visual_update");
    assert!(
        repaints(&mut vm),
        "visual_update must repaint a view watching visual_revision"
    );
    assert_eq!(pixels(&mut vm), native_1);
}

// ============================================================================
// 4. Hot reload & unload of a compiled #[view] module
// ============================================================================

#[test]
fn hot_reload_and_unload_compiled_view_module() {
    let v1_src = r#"
        use mirui::prelude::*;
        use mirui::render::command::DrawCommand;
        use mirui::types::{Color, Fixed};

        #[component]
        pub struct Badge;

        #[view(component = Badge, priority = 70)]
        pub fn paint_badge(ctx: paint!()) {
            ctx.draw(&DrawCommand::Fill {
                area: ctx.rect(),
                transform: ctx.transform(),
                quad: None,
                color: Color::rgb(220, 40, 40),
                radius: Fixed::ZERO,
                opa: 255,
            });
        }

        #[compose(export)]
        pub fn scene() -> Entity {
            ui! { View (width: 24, height: 24) [ Badge ] }
        }
    "#;

    let v2_src = r#"
        use mirui::prelude::*;
        use mirui::render::command::DrawCommand;
        use mirui::types::{Color, Fixed};

        #[component]
        pub struct Badge;

        #[view(component = Badge, priority = 70)]
        pub fn paint_badge(ctx: paint!()) {
            ctx.draw(&DrawCommand::Fill {
                area: ctx.rect(),
                transform: ctx.transform(),
                quad: None,
                color: Color::rgb(40, 200, 90),
                radius: Fixed::ZERO,
                opa: 255,
            });
        }

        #[view(component = Badge, priority = 75)]
        pub fn paint_border(ctx: paint!()) {
            ctx.draw(&DrawCommand::Border {
                area: ctx.rect(),
                transform: ctx.transform(),
                quad: None,
                color: Color::rgb(255, 255, 255),
                width: Fixed::from_int(2),
                radius: Fixed::ZERO,
                opa: 255,
            });
        }

        #[compose(export)]
        pub fn scene() -> Entity {
            ui! { View (width: 24, height: 24) [ Badge ] }
        }
    "#;

    let (v1, _) = compile_typed("reload_v1", v1_src);
    let (v2, _) = compile_typed("reload_v2", v2_src);

    let mut vm: Headless = App::new(FramebufSurface::new(24, 24, flush));
    vm.with_default_widgets();
    let root = vm.spawn_root().id();
    let builtins = registered(&vm);

    let handle = vm.load_module(&v1).expect("load v1");
    let id: ModuleId = handle.id();
    assert_eq!(registered(&vm), builtins + 1);
    VmRuntime::mount(&mut vm.world, root, id, "scene", &[]).expect("mount v1");
    let px_v1 = pixels(&mut vm);

    // Reload to v2: paint implementation changes + second view registers.
    vm.reload_module(&handle, &v2).expect("reload v2");
    assert_eq!(registered(&vm), builtins + 2);
    let px_v2 = pixels(&mut vm);
    assert_ne!(
        px_v2, px_v1,
        "reloaded #[view] must repaint with new implementation"
    );

    // Unload: all module views are removed from ViewRegistry.
    assert!(vm.unload_module(handle), "unload must succeed");
    assert_eq!(registered(&vm), builtins);
}

// ============================================================================
// 5. Actionable compile-time diagnostics with help for unsupported #[view]
// ============================================================================

fn compile_err(src: &str) -> String {
    match Compiler::new().with_new_pipeline().compile_str(src) {
        Ok(_) => panic!("expected compile failure, but succeeded for:\n{src}"),
        Err(err) => err.to_string(),
    }
}

#[test]
fn unsupported_view_options_and_roles_report_actionable_diagnostics() {
    // attach hook
    let err = compile_err(
        r#"
        use mirui::prelude::*;
        #[component] pub struct Mark;
        #[view(component = Mark, attach = on_attach)]
        pub fn v(ctx: paint!()) { let _ = ctx; }
        "#,
    );
    assert!(err.contains("attach"), "expected `attach` error: {err}");
    assert!(err.contains("help"), "expected help hint: {err}");

    // input hook
    let err = compile_err(
        r#"
        use mirui::prelude::*;
        #[component] pub struct Mark;
        #[view(component = Mark, input = on_input)]
        pub fn v(ctx: paint!()) { let _ = ctx; }
        "#,
    );
    assert!(err.contains("input"), "expected `input` error: {err}");
    assert!(err.contains("help"), "expected help hint: {err}");

    // systems hook
    let err = compile_err(
        r#"
        use mirui::prelude::*;
        #[component] pub struct Mark;
        #[view(component = Mark, systems = [tick])]
        pub fn v(ctx: paint!()) { let _ = ctx; }
        "#,
    );
    assert!(err.contains("systems"), "expected `systems` error: {err}");
    assert!(err.contains("help"), "expected help hint: {err}");

    // native component target
    let err = compile_err(
        r#"
        use mirui::prelude::*;
        use mirui::ui::Style;
        #[view(component = Style)]
        pub fn v(ctx: paint!()) { let _ = ctx; }
        "#,
    );
    assert!(
        err.contains("native component") || err.contains("module `#[component]`"),
        "expected native component error: {err}"
    );
    assert!(err.contains("help"), "expected help hint: {err}");

    // mutable resource
    let err = compile_err(
        r#"
        use mirui::prelude::*;
        #[component] pub struct Mark;
        #[view(component = Mark)]
        pub fn v(ctx: paint!(), t: res!(mut Theme)) { let _ = (ctx, t); }
        "#,
    );
    assert!(
        err.contains("mutably borrow a resource"),
        "expected mutable resource error: {err}"
    );
    assert!(err.contains("help"), "expected help hint: {err}");

    // mutable query
    let err = compile_err(
        r#"
        use mirui::prelude::*;
        #[component] pub struct Mark;
        #[view(component = Mark)]
        pub fn v(ctx: paint!(), q: query!(mut Mark)) { let _ = (ctx, q); }
        "#,
    );
    assert!(
        err.contains("mutably borrow query"),
        "expected mutable query error: {err}"
    );
    assert!(err.contains("help"), "expected help hint: {err}");

    // optional module model
    let err = compile_err(
        r#"
        use mirui::prelude::*;
        #[model] pub struct Counter { #[observe] pub value: i32 }
        #[component] pub struct Mark;
        #[view(component = Mark)]
        pub fn v(ctx: paint!(), c: model!(optional Counter, watch(value))) { let _ = (ctx, c); }
        "#,
    );
    assert!(
        err.contains("cannot be `optional`"),
        "expected optional module model error: {err}"
    );
    assert!(err.contains("help"), "expected help hint: {err}");

    // unwatched / non-#[observe] field
    let err = compile_err(
        r#"
        use mirui::prelude::*;
        #[model] pub struct Counter { pub secret: i32 }
        #[component] pub struct Mark { pub counter: model!(Counter) }
        #[view(component = Mark)]
        pub fn v(ctx: paint!(), c: model!(component.counter, watch(secret))) { let _ = (ctx, c); }
        "#,
    );
    assert!(
        err.contains("#[observe]"),
        "expected #[observe] error: {err}"
    );
    assert!(err.contains("help"), "expected help hint: {err}");

    // duplicate view names
    let err = compile_err(
        r#"
        use mirui::prelude::*;
        #[component] pub struct Mark;
        #[view(component = Mark, name = "same")]
        pub fn v1(ctx: paint!()) { let _ = ctx; }
        #[view(component = Mark, name = "same")]
        pub fn v2(ctx: paint!()) { let _ = ctx; }
        "#,
    );
    assert!(
        err.contains("duplicate `#[view]` name"),
        "expected duplicate name error: {err}"
    );
    assert!(err.contains("help"), "expected help hint: {err}");

    // legacy compiler (without new_pipeline) still rejects #[view]
    let legacy_err = Compiler::new()
        .compile_str(
            r#"
            use mirui::prelude::*;
            #[component] pub struct Mark;
            #[view(component = Mark)]
            pub fn v(ctx: paint!()) { let _ = ctx; }
            "#,
        )
        .expect_err("legacy compiler must still reject #[view]")
        .to_string();
    assert!(
        legacy_err.contains("#[view]"),
        "expected legacy denylist error: {legacy_err}"
    );
}
