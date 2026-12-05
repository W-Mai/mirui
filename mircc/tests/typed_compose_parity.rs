//! `#[compose]` trees the typed pipeline compiles build the same widgets
//! as the native expansion: each widget spawned through its described
//! callable and each static property applied through the prop's.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::types::Fixed;
use mirui::types::transform::Transform;
use mirui::ui::Children;
use mirui::ui::widgets::WidgetTransform;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::{Module, Val};
use support::Headless;
use support::conformance::{Dual, compile_with, dump_tree, pixels};

crate::dual_module!(module {
    use mirui::types::transform::Transform;

    #[model]
    pub struct Meter {
        #[observe]
        pub n: i32,
        #[observe]
        pub hits: i32,
    }

    #[model]
    impl Meter {
        pub fn new() -> Self {
            Self { n: 1, hits: 0 }
        }

        pub fn record(&mut self, k: i32) {
            self.hits += k;
        }

        pub fn bump(&mut self) {
            self.n += 2;
        }

        pub fn add(&mut self, by: i32) {
            self.n += by;
        }
    }

    #[event]
    fn hit(m: model!(Meter), by: i32) {
        m.add(by);
    }

    #[compose(export)]
    pub fn panel() -> Entity {
        ui! {
            Column {
                View (transform: Transform::translate(Fixed::from_int(3), Fixed::from_int(4))) {
                    Row
                }
                Scroll (transform: Transform::scale(Fixed::ONE, Fixed::from_int(2))) {
                    Stack
                    Spacer
                }
            }
        }
    }

    #[compose(export)]
    pub fn shifted(dx: i32, wide: bool) -> Entity {
        ui! {
            Row (transform: Transform::translate(Fixed::from_int(dx), Fixed::ZERO)) {
                View (transform: Transform::scale(Fixed::from_int(if wide { 2 } else { 1 }), Fixed::ONE))
            }
        }
    }

    #[compose(export)]
    pub fn tracking(m: model!(Meter), dx: i32) -> Entity {
        ui! {
            Column (transform: Transform::translate(Fixed::from_int(dx), Fixed::ZERO)) {
                View (transform: $ Transform::translate(Fixed::from_int(m.n() + dx), Fixed::ZERO))
                Row (transform: $ { let k = m.n(); Transform::scale(Fixed::from_int(k), Fixed::ONE) }) {
                    Stack (width: $ m.n() * 4)
                }
            }
        }
    }

    #[compose(export)]
    pub fn choosing(m: model!(Meter), wide: bool) -> Entity {
        ui! {
            Column {
                if wide {
                    Row (transform: Transform::translate(Fixed::from_int(7), Fixed::ZERO))
                    Stack
                } else {
                    View
                }
                if $ m.n() > 4 {
                    View (transform: $ Transform::translate(Fixed::from_int(m.n()), Fixed::ZERO))
                } else {
                    Row {
                        Spacer
                    }
                    Stack
                }
                if $ m.n() > 6 {
                    Spacer
                }
            }
        }
    }

    #[compose(export)]
    pub fn matching(m: model!(Meter), k: i32, wide: bool) -> Entity {
        ui! {
            Column {
                match (wide, k) {
                    (true, 0) => {
                        Row (transform: Transform::translate(Fixed::from_int(3), Fixed::ZERO))
                    }
                    (false, 1 | 2) => {
                        Stack
                        View
                    }
                    (_, 3..=9) => {}
                    _ => {
                        Spacer
                    }
                }
                match $ m.n() % 4 {
                    1 => {
                        View (transform: $ Transform::translate(Fixed::from_int(m.n()), Fixed::ZERO))
                    }
                    2 | 3 => {
                        Row {
                            Spacer
                        }
                    }
                    _ => {
                        Stack
                    }
                }
            }
        }
    }

    #[compose(export)]
    pub fn binding(k: i32, wide: bool) -> Entity {
        ui! {
            Column {
                match (wide, k) {
                    (true, n @ 0..=3) => {
                        Row (transform: Transform::translate(Fixed::from_int(n), Fixed::ZERO))
                    }
                    (w, 4) => {
                        if w {
                            Stack
                        } else {
                            View
                        }
                    }
                    (_, n) => {
                        Row (padding: (n, 1)) {
                            Spacer (width: n + 1)
                        }
                    }
                }
            }
        }
    }

    #[compose(export)]
    pub fn pressing_bound(m: model!(Meter), by: i32) {
        ui! {
            match (by, by > 1) {
                (0, _) => {
                    Row
                }
                (n @ 1..=9, true) => {
                    Column (transform: $ Transform::translate(Fixed::from_int(m.n() + n), Fixed::ZERO))
                        on Pressed(hit::callback(m.clone(), n * 2))
                }
                (n, _) => {
                    Column on Pressed(hit::callback(m.clone(), n))
                }
            }
        }
    }

    #[compose(export)]
    pub fn propped(m: model!(Meter), size: prop!(i32), on: prop!(bool)) -> Entity {
        ui! {
            Column {
                View (transform: $ Transform::translate(Fixed::from_int(size.get() + m.n()), Fixed::ZERO))
                Row (visible: $ on)
                Stack (visible: ${ on })
                if $ on {
                    Spacer
                } else {
                    View
                }
                if ${ on } {
                    Row
                }
                match $ size {
                    0 => {
                        Row
                    }
                    _ => {
                        Stack (transform: $ Transform::translate(Fixed::from_int(size.get()), Fixed::ZERO))
                    }
                }
            }
        }
    }

    #[compose(export)]
    pub fn pressing_bound_inline(m: model!(Meter), by: i32) {
        ui! {
            match (by, by > 1) {
                (0, _) => {
                    Row
                }
                (n, true) => {
                    Column (transform: $ Transform::translate(Fixed::from_int(m.n()), Fixed::ZERO))
                        on Pressed(|e| if e.x >= Fixed::ZERO { m.add(n * 3) })
                }
                (n, _) => {
                    Column on Pressed { m.add(n); }
                }
            }
        }
    }

    #[compose(export)]
    pub fn pressing_rebound(m: model!(Meter), by: i32) -> Entity {
        ui! {
            Column (width: 80, height: 40) {
                match $ m.n() {
                    n @ 0..=4 => {
                        View (width: 80, height: 40, transform: $ Transform::translate(Fixed::from_int(m.n() + n), Fixed::ZERO))
                            on Tap(|_e| m.record(n * by))
                    }
                    _ => {
                        View (width: 80, height: 40) on Tap(|_e| m.record(1))
                    }
                }
            }
        }
    }

    /// Six values kept by an inline handler: five parameters and the
    /// binding of its arm, rebuilt with each `n`.
    #[compose(export)]
    pub fn tapping_many(m: model!(Meter), a: i32, b: i32, c: i32, d: i32, e: i32) -> Entity {
        ui! {
            Column (width: 80, height: 40) {
                match $ m.n() {
                    n => {
                        View (width: 80, height: 40)
                            on Tap(|_e| m.record(a + b * 10 + c * 100 + d * 1000 + e * 10000 + n * 100000))
                    }
                }
            }
        }
    }

    /// Six installation arguments of a named handler.
    #[compose(export)]
    pub fn tapping_named(m: model!(Meter), a: i32, b: i32, c: i32, d: i32, e: i32) -> Entity {
        ui! {
            Column (width: 80, height: 40) {
                View (width: 80, height: 40) on Tap(six::callback(m.clone(), a, b, c, d, e))
            }
        }
    }

    #[event]
    fn six(m: model!(Meter), a: i32, b: i32, c: i32, d: i32, e: i32) {
        m.record(a * 2 + b * 20 + c * 200 + d * 2000 + e * 20000 + m.n() * 200000);
    }

    /// Consumes the tap only when `by` is over 2; otherwise it bubbles on.
    #[event]
    fn inner(m: model!(Meter), by: i32) -> bool {
        m.add(by);
        by > 2
    }

    #[event]
    fn outer(m: model!(Meter)) {
        m.add(100);
    }

    #[event]
    fn twice(m: model!(Meter)) {
        m.add(1000);
    }

    #[event]
    fn held(m: model!(Meter)) {
        m.add(10000);
    }

    #[event]
    fn dragged(m: model!(Meter), by: i32) {
        m.add(by * 100000);
    }

    #[event]
    pub struct Ping {
        pub count: i32,
        pub big: bool,
    }

    #[event]
    fn fire(me: entity!(), c: commands!()) {
        c.emit(me, Ping { count: 3, big: true });
        c.emit(me, Ping { count: 4, big: false });
    }

    #[event]
    fn got(m: model!(Meter), e: event!(Ping)) {
        if e.big {
            m.add(e.count);
        } else {
            m.add(e.count * 10);
        }
    }

    #[compose(export)]
    pub fn pinging(m: model!(Meter), by: i32) -> Entity {
        ui! {
            Column {
                Spacer
                    on Tap(fire::callback())
                    on Ping::EVENT(got::callback(m.clone()))
                    on Ping::EVENT(|p| m.add(p.count * 100 + by))
                    on Ping::EVENT { m.add(event.count * 1000); }
            }
        }
    }

    #[compose(export)]
    pub fn tapping_inline(m: model!(Meter), by: i32) -> Entity {
        ui! {
            Column {
                Spacer
                    on Tap(|_| { m.add(by); by > 2 })
                    on Tap(2, |_| m.add(1000))
                    on LongPress { m.add(10000); }
                    on DragStart(|_| m.add(100000))
                    on DragEnd(|_| m.add(10 * 100000))
            } on Tap { m.add(100); }
        }
    }

    #[compose(export)]
    pub fn tapping(m: model!(Meter), by: i32) -> Entity {
        ui! {
            Column {
                Spacer
                    on Tap(inner::callback(m.clone(), by))
                    on Tap(2, twice::callback(m.clone()))
                    on LongPress(held::callback(m.clone()))
                    on DragStart(dragged::callback(m.clone(), 1))
                    on DragEnd(dragged::callback(m.clone(), 10))
            } on Tap(outer::callback(m.clone()))
        }
    }

    /// A tap changes the `$ match` scrutinee; the arm it rebuilds carries
    /// its own tap handler.
    #[compose(export)]
    pub fn switching(m: model!(Meter), by: i32) -> Entity {
        ui! {
            Column {
                match $ m.n() % 3 {
                    1 => {
                        Spacer on Tap(hit::callback(m.clone(), by))
                    }
                    n => {
                        Spacer on Tap(hit::callback(m.clone(), n * 10))
                    }
                }
            }
        }
    }

    #[compose(export)]
    pub fn styled(w: i32) -> Entity {
        ui! {
            Column (width: 100, height: w, bg_color: Color::rgb(10, 20, 30), border_radius: 4, gap: 3, container: true) {
                View (frame: (20, 30), border: (ColorToken::Outline, 2), left: 5, top: 6, padding: 3)
                View (frame: w, border_color: Color::rgb(4, 5, 6), grow: 2, shrink: 0, padding: (2, w))
                Row (padding: Padding::hv_px(4, 1))
                Scroll (direction: FlexDirection::Row, clip_children: false, min_width: 8) {
                    Row (bg_color: ColorToken::Primary)
                }
                Stack (text_color: Color::rgb(7, 8, 9), justify: JustifyContent::Center, align: AlignItems::FlexEnd)
                Spacer (min_height: 4)
                Scroll (height: 12) {
                    Spacer
                }
            }
        }
    }

    #[compose(export)]
    pub fn pressing_inline(m: model!(Meter), by: i32) -> Entity {
        ui! {
            Column (transform: $ Transform::translate(Fixed::from_int(m.n()), Fixed::ZERO))
                on Pressed(|e| if e.x >= Fixed::ZERO { m.add(by * 3) })
        }
    }

    #[compose(export)]
    pub fn pressing_block(m: model!(Meter), by: i32) -> Entity {
        ui! {
            Column (transform: $ Transform::translate(Fixed::from_int(m.n()), Fixed::ZERO))
                on Pressed { m.bump(); m.add(by) }
        }
    }

    #[compose(export)]
    pub fn pressing(m: model!(Meter), by: i32) -> Entity {
        ui! {
            Column (transform: $ Transform::translate(Fixed::from_int(m.n()), Fixed::ZERO))
                on Pressed(hit::callback(m.clone(), by + 1))
        }
    }
});

fn typed() -> Compiler {
    Compiler::new().with_new_pipeline()
}

/// The transform props put on every widget under `root`, depth first.
fn transforms(world: &World, root: Entity) -> Vec<Option<Transform>> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(entity) = stack.pop() {
        out.push(world.get::<WidgetTransform>(entity).map(|t| t.0));
        if let Some(children) = world.get::<Children>(entity) {
            stack.extend(children.0.iter().rev());
        }
    }
    out
}

/// What the build of each widget under `root` sets, depth first: its
/// style, and the components construction inserts.
fn built(world: &World, root: Entity) -> Vec<String> {
    use mirui::input::event::scroll::{ScrollConfig, ScrollOffset};
    use mirui::ui::{IgnoreHitTest, LayoutContainer, Style};
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(entity) = stack.pop() {
        out.push(format!(
            "{:?} hit-transparent={} container={} scroll={}",
            world.get::<Style>(entity),
            world.has::<IgnoreHitTest>(entity),
            world.has::<LayoutContainer>(entity),
            world.has::<ScrollOffset>(entity) && world.has::<ScrollConfig>(entity),
        ));
        if let Some(children) = world.get::<Children>(entity) {
            stack.extend(children.0.iter().rev());
        }
    }
    out
}

fn has_function(module: &Module, name: &str) -> bool {
    module.view().unwrap().find_function(name).is_some()
}

#[test]
fn a_static_tree_matches_native() {
    let module = compile_with(&typed(), module::SOURCE).unwrap();
    // The typed pipeline built the blueprint.
    assert!(has_function(&module, "panel#spawn"));
    let mut dual =
        Dual::with_compiler(&typed(), module::SOURCE, "panel", (120, 90), |app, root| {
            app.compose(root, module::panel());
        });
    dual.same("mounted");
    let expected = transforms(&dual.native.world, dual.native_root);
    let moved = Transform::translate(Fixed::from_int(3), Fixed::from_int(4));
    assert!(expected.contains(&Some(moved)), "{expected:?}");
    assert_eq!(expected, transforms(&dual.vm.world, dual.vm_root));
}

#[test]
fn forwarded_parameters_match_native() {
    let module = compile_with(&typed(), module::SOURCE).unwrap();
    assert!(has_function(&module, "shifted#prop"));
    for (dx, wide) in [(5, true), (-2, false)] {
        let mut native: Headless = App::headless(80, 40);
        native.with_default_widgets();
        let native_root = native.spawn_root().id();
        native.compose(native_root, module::shifted(dx, wide));
        native.step();

        let mut vm: Headless = App::headless(80, 40);
        vm.with_default_widgets();
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        let args = [Val::i32(dx), Val::bool(wide)];
        VmRuntime::mount(&mut vm.world, vm_root, id, "shifted", &args).unwrap();
        vm.step();

        assert_eq!(
            dump_tree(&native.world, native_root),
            dump_tree(&vm.world, vm_root),
            "{dx} {wide}"
        );
        assert_eq!(
            transforms(&native.world, native_root),
            transforms(&vm.world, vm_root),
            "{dx} {wide}"
        );
    }
}

#[test]
fn static_styles_and_construction_match_native() {
    let module = compile_with(&typed(), module::SOURCE).unwrap();
    assert!(has_function(&module, "styled#spawn"));
    for w in [40, 7] {
        let mut native: Headless = App::headless(160, 120);
        native.with_default_widgets();
        let native_root = native.spawn_root().id();
        native.compose(native_root, module::styled(w));
        native.step();

        let mut vm: Headless = App::headless(160, 120);
        vm.with_default_widgets();
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut vm.world, vm_root, id, "styled", &[Val::i32(w)]).unwrap();
        vm.step();

        let expected = built(&native.world, native_root);
        assert!(
            expected.iter().any(|b| b.contains("hit-transparent=true")),
            "{expected:#?}"
        );
        assert!(expected.iter().any(|b| b.contains("container=true")));
        assert!(expected.iter().any(|b| b.contains("scroll=true")));
        assert_eq!(expected, built(&vm.world, vm_root), "{w}");
        assert_eq!(
            dump_tree(&native.world, native_root),
            dump_tree(&vm.world, vm_root),
            "{w}"
        );
        assert_eq!(pixels(&mut native), pixels(&mut vm), "{w}");
    }
}

#[test]
fn bound_values_follow_the_model_like_native() {
    let module = compile_with(&typed(), module::SOURCE).unwrap();
    assert!(has_function(&module, "tracking#bind"));
    let dx = 3;
    let mut native: Headless = App::headless(80, 40);
    native.with_default_widgets().with_default_systems();
    let native_root = native.spawn_root().id();
    let meter = native.add_model(module::Meter::new()).finish();
    native.compose(native_root, module::tracking(meter.clone(), dx));

    let mut vm: Headless = App::headless(80, 40);
    vm.with_default_widgets().with_default_systems();
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut vm.world, vm_root, id, "tracking", &[Val::i32(dx)]).unwrap();
    let slot = vm.module_model_slot(id, "Meter").unwrap();

    for round in 0..4 {
        if round > 0 {
            mirui::__macro_support::with_world_scope(&mut native.world, || meter.bump());
            vm.call_model_method(id, slot, "bump", &[]).unwrap();
        }
        for _ in 0..2 {
            native.step();
            vm.step();
        }
        assert_eq!(
            dump_tree(&native.world, native_root),
            dump_tree(&vm.world, vm_root),
            "round {round}"
        );
        let expected = transforms(&native.world, native_root);
        assert_eq!(expected, transforms(&vm.world, vm_root), "round {round}");
        let n = 1 + 2 * round;
        let moved = Transform::translate(Fixed::from_int(n + dx), Fixed::ZERO);
        assert!(
            expected.contains(&Some(moved)),
            "round {round}: {expected:?}"
        );
    }
}

#[test]
fn branches_follow_the_model_like_native() {
    let module = compile_with(&typed(), module::SOURCE).unwrap();
    assert!(has_function(&module, "choosing#select"));
    for wide in [true, false] {
        let mut native: Headless = App::headless(80, 40);
        native.with_default_widgets().with_default_systems();
        let native_root = native.spawn_root().id();
        let meter = native.add_model(module::Meter::new()).finish();
        native.compose(native_root, module::choosing(meter.clone(), wide));

        let mut vm: Headless = App::headless(80, 40);
        vm.with_default_widgets().with_default_systems();
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut vm.world, vm_root, id, "choosing", &[Val::bool(wide)]).unwrap();
        let slot = vm.module_model_slot(id, "Meter").unwrap();

        // n = 1, 3, 5, 7: the else arm twice, then the first; the last `if`
        // shows its arm only at 7.
        let mut shown = Vec::new();
        for round in 0..4 {
            if round > 0 {
                mirui::__macro_support::with_world_scope(&mut native.world, || meter.bump());
                vm.call_model_method(id, slot, "bump", &[]).unwrap();
            }
            for _ in 0..2 {
                native.step();
                vm.step();
            }
            let expected = dump_tree(&native.world, native_root);
            assert_eq!(
                expected,
                dump_tree(&vm.world, vm_root),
                "{wide} round {round}"
            );
            assert_eq!(
                transforms(&native.world, native_root),
                transforms(&vm.world, vm_root),
                "{wide} round {round}"
            );
            let expected = visible(&native.world, native_root);
            assert_eq!(
                expected,
                visible(&vm.world, vm_root),
                "{wide} round {round}"
            );
            shown.push(expected);
        }
        assert_eq!(shown[0], shown[1]);
        assert_ne!(shown[1], shown[2]);
        assert_ne!(shown[2], shown[3]);
    }
}

#[test]
fn matches_follow_the_model_like_native() {
    let module = compile_with(&typed(), module::SOURCE).unwrap();
    assert!(has_function(&module, "matching#select"));
    for (k, wide) in [(0, true), (0, false), (2, false), (5, true), (11, false)] {
        let mut native: Headless = App::headless(80, 40);
        native.with_default_widgets().with_default_systems();
        let native_root = native.spawn_root().id();
        let meter = native.add_model(module::Meter::new()).finish();
        native.compose(native_root, module::matching(meter.clone(), k, wide));

        let mut vm: Headless = App::headless(80, 40);
        vm.with_default_widgets().with_default_systems();
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        let args = [Val::i32(k), Val::bool(wide)];
        VmRuntime::mount(&mut vm.world, vm_root, id, "matching", &args).unwrap();
        let slot = vm.module_model_slot(id, "Meter").unwrap();

        // n = 1, 3, 5, 7, 9: the `$ match` takes arms 0, 1, 0, 1, 0.
        let mut shown = Vec::new();
        for round in 0..5 {
            if round > 0 {
                mirui::__macro_support::with_world_scope(&mut native.world, || meter.bump());
                vm.call_model_method(id, slot, "bump", &[]).unwrap();
            }
            for _ in 0..2 {
                native.step();
                vm.step();
            }
            let at = format!("{k} {wide} round {round}");
            let expected = dump_tree(&native.world, native_root);
            assert_eq!(expected, dump_tree(&vm.world, vm_root), "{at}");
            assert_eq!(
                transforms(&native.world, native_root),
                transforms(&vm.world, vm_root),
                "{at}"
            );
            let expected = visible(&native.world, native_root);
            assert_eq!(expected, visible(&vm.world, vm_root), "{at}");
            shown.push(expected);
        }
        assert_ne!(shown[0], shown[1]);
        assert_ne!(shown[1], shown[2]);
    }
}

#[test]
fn bound_patterns_build_like_native() {
    let module = compile_with(&typed(), module::SOURCE).unwrap();
    assert!(has_function(&module, "binding#select"));
    for (k, wide) in [(2, true), (2, false), (4, true), (4, false), (7, true)] {
        let mut native: Headless = App::headless(80, 40);
        native.with_default_widgets().with_default_systems();
        let native_root = native.spawn_root().id();
        native.compose(native_root, module::binding(k, wide));

        let mut vm: Headless = App::headless(80, 40);
        vm.with_default_widgets().with_default_systems();
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        let args = [Val::i32(k), Val::bool(wide)];
        VmRuntime::mount(&mut vm.world, vm_root, id, "binding", &args).unwrap();
        native.step();
        vm.step();
        let at = format!("{k} {wide}");
        assert_eq!(
            dump_tree(&native.world, native_root),
            dump_tree(&vm.world, vm_root),
            "{at}"
        );
        assert_eq!(
            transforms(&native.world, native_root),
            transforms(&vm.world, vm_root),
            "{at}"
        );
    }
    assert!(has_function(&module, "pressing_bound#select"));
    presses_match_native("pressing_bound", module::pressing_bound, 4);
}

#[test]
fn prop_parameters_read_like_native() {
    let module = compile_with(&typed(), module::SOURCE).unwrap();
    assert!(has_function(&module, "propped#select"));
    for (size, on) in [(0, true), (3, false)] {
        let mut native: Headless = App::headless(80, 40);
        native.with_default_widgets().with_default_systems();
        let native_root = native.spawn_root().id();
        let meter = native.add_model(module::Meter::new()).finish();
        native.compose(native_root, module::propped(meter.clone(), size, on));

        let mut vm: Headless = App::headless(80, 40);
        vm.with_default_widgets().with_default_systems();
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        let args = [Val::i32(size), Val::bool(on)];
        VmRuntime::mount(&mut vm.world, vm_root, id, "propped", &args).unwrap();
        let slot = vm.module_model_slot(id, "Meter").unwrap();
        for round in 0..2 {
            if round > 0 {
                mirui::__macro_support::with_world_scope(&mut native.world, || meter.bump());
                vm.call_model_method(id, slot, "bump", &[]).unwrap();
            }
            for _ in 0..2 {
                native.step();
                vm.step();
            }
            let at = format!("{size} {on} round {round}");
            assert_eq!(
                dump_tree(&native.world, native_root),
                dump_tree(&vm.world, vm_root),
                "{at}"
            );
            assert_eq!(
                transforms(&native.world, native_root),
                transforms(&vm.world, vm_root),
                "{at}"
            );
            assert_eq!(
                visible(&native.world, native_root),
                visible(&vm.world, vm_root),
                "{at}"
            );
        }
    }
}

#[test]
fn inline_handlers_keep_match_bindings_like_native() {
    presses_match_native("pressing_bound_inline", module::pressing_bound_inline, 6);

    // The `$ match` rebuilds its arm on every change of `n`, so the
    // captured binding follows it: n = 1, 3, 5, 7 record 2, 6, 1, 1.
    let module = compile_with(&typed(), module::SOURCE).unwrap();
    assert!(has_function(&module, "pressing_rebound#select"));
    let by = 2;
    let mut native: Headless = App::headless(80, 40);
    native.with_default_widgets().with_default_systems();
    native.add_resource(mirui::ecs::MonoClock::manual(0));
    let native_root = native.spawn_root().id();
    let meter = native.add_model(module::Meter::new()).finish();
    native.compose(native_root, module::pressing_rebound(meter.clone(), by));
    native.step();

    let mut vm: Headless = App::headless(80, 40);
    vm.with_default_widgets().with_default_systems();
    vm.add_resource(mirui::ecs::MonoClock::manual(0));
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(
        &mut vm.world,
        vm_root,
        id,
        "pressing_rebound",
        &[Val::i32(by)],
    )
    .unwrap();
    vm.step();

    let mut seen = Vec::new();
    let slot = vm.module_model_slot(id, "Meter").unwrap();
    for round in 1..=4 {
        if round > 1 {
            mirui::__macro_support::with_world_scope(&mut native.world, || meter.bump());
            vm.call_model_method(id, slot, "bump", &[]).unwrap();
            native.step();
            vm.step();
        }
        let (x, y) = inner_centre(&native, native_root);
        assert_eq!((x, y), inner_centre(&vm, vm_root));
        let at = round * 1000;
        let tap = [
            (at, PointerStep::Down, x, y),
            (at + 50, PointerStep::Up, x, y),
        ];
        pointer(&mut native, native_root, &tap);
        pointer(&mut vm, vm_root, &tap);
        let hits = mirui::__macro_support::with_world_scope(&mut native.world, || meter.hits());
        let vm_hits = VmRuntime::read_model_field_named(&vm.world, slot, "hits").unwrap();
        assert_eq!(vm_hits.data as i32, hits, "round {round}");
        seen.push(hits);
        assert_eq!(
            dump_tree(&native.world, native_root),
            dump_tree(&vm.world, vm_root),
            "round {round}"
        );
        assert_eq!(
            transforms(&native.world, native_root),
            transforms(&vm.world, vm_root),
            "round {round}"
        );
    }
    assert_eq!(seen, [2, 8, 9, 10]);
}

#[test]
fn six_captures_reach_their_handler_like_native() {
    taps_record_like_native("tapping_many", module::tapping_many);
    taps_record_like_native("tapping_named", module::tapping_named);
}

/// Mounts `name` with five values, taps it between changes of the meter
/// from outside, and compares what the handler records.
fn taps_record_like_native<F, R>(
    name: &str,
    compose: impl FnOnce(
        <module::Meter as mirui::core::model::Model>::Handle,
        i32,
        i32,
        i32,
        i32,
        i32,
    ) -> F,
) where
    F: FnOnce(&mut mirui::ui::UiScope<'_>) -> R,
{
    let module = compile_with(&typed(), module::SOURCE).unwrap();
    assert!(has_function(&module, &format!("{name}#capture")), "{name}");
    let values = [1, 2, 3, 4, 5];
    let mut native: Headless = App::headless(80, 40);
    native.with_default_widgets().with_default_systems();
    native.add_resource(mirui::ecs::MonoClock::manual(0));
    let native_root = native.spawn_root().id();
    let meter = native.add_model(module::Meter::new()).finish();
    let [a, b, c, d, e] = values;
    native.compose(native_root, compose(meter.clone(), a, b, c, d, e));
    native.step();

    let mut vm: Headless = App::headless(80, 40);
    vm.with_default_widgets().with_default_systems();
    vm.add_resource(mirui::ecs::MonoClock::manual(0));
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    let args = values.map(Val::i32);
    VmRuntime::mount(&mut vm.world, vm_root, id, name, &args).unwrap();
    vm.step();

    let slot = vm.module_model_slot(id, "Meter").unwrap();
    let mut seen = Vec::new();
    for round in 1..=3 {
        if round > 1 {
            mirui::__macro_support::with_world_scope(&mut native.world, || meter.bump());
            vm.call_model_method(id, slot, "bump", &[]).unwrap();
            native.step();
            vm.step();
        }
        let (x, y) = inner_centre(&native, native_root);
        assert_eq!((x, y), inner_centre(&vm, vm_root));
        let at = round * 1000;
        let tap = [
            (at, PointerStep::Down, x, y),
            (at + 50, PointerStep::Up, x, y),
        ];
        pointer(&mut native, native_root, &tap);
        pointer(&mut vm, vm_root, &tap);
        let hits = mirui::__macro_support::with_world_scope(&mut native.world, || meter.hits());
        let vm_hits = VmRuntime::read_model_field_named(&vm.world, slot, "hits").unwrap();
        assert_eq!(vm_hits.data as i32, hits, "{name} round {round}");
        seen.push(hits);
    }
    assert!(seen.windows(2).all(|w| w[0] < w[1]), "{name}: {seen:?}");
}

/// Whether each widget under `root` is drawn, depth first.
fn visible(world: &World, root: Entity) -> Vec<bool> {
    let mut out = Vec::new();
    let mut stack = vec![root];
    while let Some(entity) = stack.pop() {
        out.push(!mirui::ui::branch::is_hidden_in_tree(world, entity));
        if let Some(children) = world.get::<Children>(entity) {
            stack.extend(children.0.iter().rev());
        }
    }
    out
}

/// Only a gesture listener makes a widget a hit target; the first widget
/// under `root` listens to press notifications only, so mark it.
fn hit_target(app: &mut Headless, root: Entity) {
    let target = app.world.get::<Children>(root).unwrap().0[0];
    app.world.insert(target, mirui::ui::HitTarget);
}

/// Press and release the first widget under `root` at its centre.
fn press(app: &mut Headless, root: Entity, now_ms: u32) {
    use mirui::input::event::input::{InputEvent, PointerKind};
    let target = app.world.get::<Children>(root).unwrap().0[0];
    let rect = app.world.get::<mirui::ui::ComputedRect>(target).unwrap().0;
    let (x, y) = (rect.x + rect.w / 2, rect.y + rect.h / 2);
    let (w, h) = (80, 40);
    for event in [
        InputEvent::PointerDown {
            kind: PointerKind::Mouse,
            id: 0,
            x,
            y,
        },
        InputEvent::PointerUp {
            kind: PointerKind::Mouse,
            id: 0,
            x,
            y,
        },
    ] {
        mirui::input::event::dispatch_input(&mut app.world, Some(root), &event, now_ms, w, h);
        mirui::__macro_support::flush_entity_events(&mut app.world).expect("flush events");
    }
    app.step();
}

/// Press the first widget of `name`, mounted with a meter and `by`, three
/// times under both backends: the meter gains `step` per press and the
/// trees stay equal.
fn presses_match_native<F, R>(
    name: &str,
    compose: impl FnOnce(<module::Meter as mirui::core::model::Model>::Handle, i32) -> F,
    step: i32,
) where
    F: FnOnce(&mut mirui::ui::UiScope<'_>) -> R,
{
    let module = compile_with(&typed(), module::SOURCE).unwrap();
    assert!(has_function(&module, &format!("{name}#on")));
    let by = 2;
    let mut native: Headless = App::headless(80, 40);
    native.with_default_widgets().with_default_systems();
    let native_root = native.spawn_root().id();
    let meter = native.add_model(module::Meter::new()).finish();
    native.compose(native_root, compose(meter.clone(), by));
    hit_target(&mut native, native_root);
    native.step();

    let mut vm: Headless = App::headless(80, 40);
    vm.with_default_widgets().with_default_systems();
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut vm.world, vm_root, id, name, &[Val::i32(by)]).unwrap();
    hit_target(&mut vm, vm_root);
    vm.step();

    for round in 1..=3 {
        press(&mut native, native_root, round * 500);
        press(&mut vm, vm_root, round * 500);
        let n = mirui::__macro_support::with_world_scope(&mut native.world, || meter.n());
        assert_eq!(n, 1 + step * round as i32, "{name} round {round}");
        assert_eq!(
            dump_tree(&native.world, native_root),
            dump_tree(&vm.world, vm_root),
            "{name} round {round}"
        );
        assert_eq!(
            transforms(&native.world, native_root),
            transforms(&vm.world, vm_root),
            "{name} round {round}"
        );
    }
}

/// The first widget under the compose root of `root`, and its centre.
fn inner_centre(app: &Headless, root: Entity) -> (Fixed, Fixed) {
    let column = app.world.get::<Children>(root).unwrap().0[0];
    let target = app.world.get::<Children>(column).unwrap().0[0];
    let rect = app.world.get::<mirui::ui::ComputedRect>(target).unwrap().0;
    assert!(
        rect.w > Fixed::from_int(40) && rect.h > Fixed::from_int(20),
        "{rect:?}"
    );
    (rect.x + rect.w / 2, rect.y + rect.h / 2)
}

/// Dispatch pointer events at the given times, as a host does.
fn pointer(app: &mut Headless, root: Entity, events: &[(u32, PointerStep, Fixed, Fixed)]) {
    use mirui::input::event::input::{InputEvent, PointerKind};
    for &(now_ms, step, x, y) in events {
        let kind = PointerKind::Mouse;
        let event = match step {
            PointerStep::Down => InputEvent::PointerDown { kind, id: 0, x, y },
            PointerStep::Move => InputEvent::PointerMove { kind, id: 0, x, y },
            PointerStep::Up => InputEvent::PointerUp { kind, id: 0, x, y },
        };
        app.world
            .resource_mut::<mirui::ecs::MonoClock>()
            .unwrap()
            .set_ns(u64::from(now_ms) * 1_000_000);
        mirui::input::event::dispatch_input(&mut app.world, Some(root), &event, now_ms, 80, 40);
        mirui::__macro_support::flush_entity_events(&mut app.world).expect("flush events");
    }
    app.step();
}

#[derive(Clone, Copy)]
enum PointerStep {
    Down,
    Move,
    Up,
}

/// Gesture handlers installed through `EventBind` consume, bubble and match
/// their options as the native `on` bindings do: `inner` lets a tap go on
/// to the next listener and the column unless `by > 2`, `Tap(2)` fires on
/// the second tap only, and long press and drags reach their handlers.
#[test]
fn gesture_handlers_bubble_and_match_options_like_native() {
    gestures_match_native("tapping", module::tapping);
}

/// `on Ping::EVENT` installs named and inline handlers of an event the
/// module declares, each reading the payload of every emitted event.
#[test]
fn module_event_handlers_run_like_native() {
    let module = compile_with(&typed(), module::SOURCE).unwrap();
    assert!(has_function(&module, "pinging#on"));
    let by = 2;
    let mut native: Headless = App::headless(80, 40);
    native.with_default_widgets().with_default_systems();
    native.add_resource(mirui::ecs::MonoClock::manual(0));
    let native_root = native.spawn_root().id();
    let meter = native.add_model(module::Meter::new()).finish();
    native.compose(native_root, module::pinging(meter.clone(), by));
    native.step();

    let mut vm: Headless = App::headless(80, 40);
    vm.with_default_widgets().with_default_systems();
    vm.add_resource(mirui::ecs::MonoClock::manual(0));
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut vm.world, vm_root, id, "pinging", &[Val::i32(by)]).unwrap();
    let slot = vm.module_model_slot(id, "Meter").unwrap();
    vm.step();

    let (x, y) = inner_centre(&native, native_root);
    for round in 1..=2u32 {
        let at = round * 1000;
        let tap = [
            (at, PointerStep::Down, x, y),
            (at + 50, PointerStep::Up, x, y),
        ];
        pointer(&mut native, native_root, &tap);
        pointer(&mut vm, vm_root, &tap);
        let n = mirui::__macro_support::with_world_scope(&mut native.world, || meter.n());
        assert_eq!(n, 1 + (7743 + 2 * by) * round as i32, "round {round}");
        assert_eq!(
            vm.read_model_field(slot, "n"),
            Ok(Val::i32(n)),
            "round {round}"
        );
    }
}

/// Inline closures decide a bubbling event and take options as named
/// handlers do.
#[test]
fn inline_gesture_handlers_bubble_and_match_options_like_native() {
    gestures_match_native("tapping_inline", module::tapping_inline);
}

fn gestures_match_native<F, R>(
    name: &str,
    compose: impl Fn(<module::Meter as mirui::core::model::Model>::Handle, i32) -> F,
) where
    F: FnOnce(&mut mirui::ui::UiScope<'_>) -> R,
{
    let module = compile_with(&typed(), module::SOURCE).unwrap();
    assert!(has_function(&module, &format!("{name}#on")));
    for by in [2, 5] {
        let mut native: Headless = App::headless(80, 40);
        native.with_default_widgets().with_default_systems();
        native.add_resource(mirui::ecs::MonoClock::manual(0));
        let native_root = native.spawn_root().id();
        let meter = native.add_model(module::Meter::new()).finish();
        native.compose(native_root, compose(meter.clone(), by));
        native.step();

        let mut vm: Headless = App::headless(80, 40);
        vm.with_default_widgets().with_default_systems();
        vm.add_resource(mirui::ecs::MonoClock::manual(0));
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).unwrap().id();
        VmRuntime::mount(&mut vm.world, vm_root, id, name, &[Val::i32(by)]).unwrap();
        let slot = vm.module_model_slot(id, "Meter").unwrap();
        vm.step();

        let (x, y) = inner_centre(&native, native_root);
        assert_eq!((x, y), inner_centre(&vm, vm_root));
        let far = x + Fixed::from_int(20);
        let rounds: [&[(u32, PointerStep, Fixed, Fixed)]; 4] = [
            // One tap, then a second one inside the multi-tap window.
            &[
                (1000, PointerStep::Down, x, y),
                (1050, PointerStep::Up, x, y),
            ],
            &[
                (1150, PointerStep::Down, x, y),
                (1200, PointerStep::Up, x, y),
            ],
            // Held past the long-press threshold.
            &[
                (5000, PointerStep::Down, x, y),
                (5700, PointerStep::Move, x, y),
            ],
            // A drag past the slop.
            &[
                (5800, PointerStep::Up, x, y),
                (9000, PointerStep::Down, x, y),
                (9050, PointerStep::Move, far, y),
                (9100, PointerStep::Up, far, y),
            ],
        ];
        let mut seen = Vec::new();
        for (round, events) in rounds.into_iter().enumerate() {
            pointer(&mut native, native_root, events);
            pointer(&mut vm, vm_root, events);
            let n = mirui::__macro_support::with_world_scope(&mut native.world, || meter.n());
            assert_eq!(
                vm.read_model_field(slot, "n"),
                Ok(Val::i32(n)),
                "{name} by {by} round {round}"
            );
            seen.push(n);
        }
        // Each round changed the meter, and bubbling depends on `by`.
        assert!(seen.windows(2).all(|w| w[0] != w[1]), "{seen:?}");
        let bubbled = if by > 2 { 0 } else { 100 };
        assert_eq!(seen[0], 1 + by + bubbled, "{name} by {by}");
        // The second tap reaches `Tap(2)` only when `inner` lets it on;
        // `Tap(2)` then consumes it before the column.
        let second = if by > 2 { by } else { by + 1000 };
        assert_eq!(seen[1] - seen[0], second, "{name} by {by}: {seen:?}");
        assert_eq!(seen[2] - seen[1], 10000, "by {by}");
        assert_eq!(seen[3] - seen[2], 1100000, "by {by}");
    }
}

/// A tap handler that switches a `$ match` arm runs inside dispatch; the
/// rebuilt arm installs its handler after dispatch, as natively, so the
/// next tap reaches it.
#[test]
fn a_tap_that_switches_a_match_arm_reaches_the_new_arm_like_native() {
    let module = compile_with(&typed(), module::SOURCE).unwrap();
    let by = 1;
    let mut native: Headless = App::headless(80, 40);
    native.with_default_widgets().with_default_systems();
    native.add_resource(mirui::ecs::MonoClock::manual(0));
    let native_root = native.spawn_root().id();
    let meter = native.add_model(module::Meter::new()).finish();
    native.compose(native_root, module::switching(meter.clone(), by));
    native.step();

    let mut vm: Headless = App::headless(80, 40);
    vm.with_default_widgets().with_default_systems();
    vm.add_resource(mirui::ecs::MonoClock::manual(0));
    let vm_root = vm.spawn_root().id();
    let id = vm.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut vm.world, vm_root, id, "switching", &[Val::i32(by)]).unwrap();
    let slot = vm.module_model_slot(id, "Meter").unwrap();
    vm.step();

    let mut seen = Vec::new();
    for round in 0..5u32 {
        let (x, y) = inner_centre(&native, native_root);
        assert_eq!((x, y), inner_centre(&vm, vm_root), "round {round}");
        let at = 1000 * (round + 1);
        let tap = [
            (at, PointerStep::Down, x, y),
            (at + 50, PointerStep::Up, x, y),
        ];
        pointer(&mut native, native_root, &tap);
        pointer(&mut vm, vm_root, &tap);
        let n = mirui::__macro_support::with_world_scope(&mut native.world, || meter.n());
        assert_eq!(
            vm.read_model_field(slot, "n"),
            Ok(Val::i32(n)),
            "round {round}"
        );
        assert_eq!(
            dump_tree(&native.world, native_root),
            dump_tree(&vm.world, vm_root),
            "round {round}"
        );
        seen.push(n);
    }
    // 1 -> +1 -> 2 (arm `n`) -> +20 -> 22 (arm 1) -> +1 -> 23 -> +20 -> 43.
    assert_eq!(seen, [2, 22, 23, 43, 44]);
}

#[test]
fn bound_handlers_run_like_native() {
    presses_match_native("pressing", module::pressing, 3);
}

#[test]
fn inline_handlers_run_like_native() {
    presses_match_native("pressing_inline", module::pressing_inline, 6);
    presses_match_native("pressing_block", module::pressing_block, 4);
}
