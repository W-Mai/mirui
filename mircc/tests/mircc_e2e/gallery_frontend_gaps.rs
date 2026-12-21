//! End-to-end tests for gallery `#[compose]` body forms and frontend gaps:
//! - local `const` items, `let` bindings, and `if`/`match` `ui!` tails in `#[compose]`,
//! - `model.clone()` on `#[derive(Clone, Copy)]` models and inherent methods on `*Handle` aliases,
//! - path-qualified `mirui::model!(owned ModelList<...>)`,
//! - tuple `style: (A, B)` and `style: (A, B, C)` presets with native precedence,
//! - inline `on Tap { ... BubbleControl::Allow / Prevent }` (including early `return`),
//! - module-qualified `#[event]` handler paths (`super::handlers::on_tap::callback(..)`),
//! - `&mut self.field` write-back on local `#[component]` query rows (`clear`, `resize`, `core::mem::swap`),
//! - `[T; N]::map`, integer inference on `.min`/`.max`/`.clamp`, and slice `.windows`/`.chunks`.

use crate::support;
use std::rc::Rc;

use mircc::Compiler;
use mirui::app::App;
use mirui::prelude::Dimension;
use mirui::ui::Style;
use mirvm::ModulePackage;
use mirvm::runtime::{MirvmAppExt, VmRuntime};

#[test]
fn compose_prelude_const_expr_stmt_and_if_match_ui_tails() {
    let source = r#"
        use mirui::prelude::*;
        use mirui::ui::widgets::Text;

        #[model]
        #[derive(Default)]
        pub struct State {
            #[observe]
            pub mounted: i32,
            #[observe]
            pub mode: i32,
        }

        #[model]
        impl State {
            pub fn note_mount(&mut self) {
                self.mounted += 1;
            }
            pub fn set_mode(&mut self, m: i32) {
                self.mode = m;
            }
        }

        #[compose]
        fn branch_if(flag: bool) -> Entity {
            const BADGE_STYLE: StylePreset = style!(font_size: 16);
            if flag {
                mirui::ui! { Text (id: "if_out", style: BADGE_STYLE, "yes") }
            } else {
                mirui::ui! { Text (id: "if_out", style: BADGE_STYLE, "no") }
            }
        }

        #[compose]
        fn branch_match(code: i32) -> Entity {
            match code {
                0 => ui! { Text (id: "match_out", "zero") },
                1 => ui! { Text (id: "match_out", "one") },
                _ => ui! { Text (id: "match_out", "other") },
            }
        }

        #[compose(export)]
        pub fn panel(state: model!(State)) {
            const HEADER_STYLE: StylePreset<Text> = style!(
                font_size: 18,
                paragraph: mirui::ui::widgets::ParagraphStyle::label()
            );
            let flag = state.mode() == 0;
            ui! {
                Column (padding: 8, gap: 4) {
                    Text (id: "hdr", style: HEADER_STYLE, ${ format!("mode={}", state.mode()) })
                    branch_if (flag)
                    branch_match (1)
                }
            }
        }
    "#;

    let app = support::mount(source);
    assert_eq!(support::text(&app.world, "hdr"), "mode=0");
    assert_eq!(support::text(&app.world, "if_out"), "yes");
    assert_eq!(support::text(&app.world, "match_out"), "one");
}

#[test]
fn derive_clone_copy_model_handle_clone_and_handle_impl_methods() {
    let source = r#"
        use mirui::prelude::*;
        use mirui::ui::widgets::{Button, Text};

        #[mirui::model]
        #[derive(Clone, Copy, Default)]
        pub struct Counter {
            #[observe]
            pub value: i32,
        }

        #[mirui::model]
        impl Counter {
            pub fn bump(&mut self) {
                self.value += 1;
            }
        }

        impl CounterHandle {
            pub fn doubled(&self) -> i32 {
                self.value() * 2
            }
        }

        #[compose]
        fn child(c: model!(Counter)) -> Entity {
            ui! {
                Button (id: "inc", "Inc") on Tap { c.bump(); }
            }
        }

        #[compose(export)]
        pub fn panel(state: model!(Counter)) {
            let alias = state.clone();
            ui! {
                Column (gap: 4) {
                    Text (id: "out", ${ format!("{}:{}", state.value(), alias.doubled()) })
                    child (state.clone())
                }
            }
        }
    "#;

    let mut app = support::mount(source);
    assert_eq!(support::text(&app.world, "out"), "0:0");
    support::tap(&mut app, "inc");
    assert_eq!(support::text(&app.world, "out"), "1:2");
    support::tap(&mut app, "inc");
    assert_eq!(support::text(&app.world, "out"), "2:4");
}

#[test]
fn qualified_model_macro_and_tuple_style_precedence() {
    let source = r#"
        use mirui::core::model::ModelList;
        use mirui::prelude::*;
        use mirui::ui::widgets::Text;

        #[mirui::model]
        #[derive(Default)]
        pub struct Row {
            #[observe]
            pub label: String,
        }

        #[mirui::model]
        pub struct ListState {
            pub rows: mirui::model!(owned ModelList<Row>),
        }

        #[mirui::model]
        impl ListState {
            pub fn new() -> Self {
                let mut rows = ModelList::bounded(4);
                let _ = rows.try_push(Row { label: "alpha".into() });
                let _ = rows.try_push(Row { label: "beta".into() });
                Self { rows: rows.into() }
            }
        }

        const BASE: StylePreset = style!(width: 100, height: 40, padding: 6);
        const OVERRIDE: StylePreset = style!(width: 220, height: 60);
        const FINAL_H: StylePreset = style!(height: 80);

        #[compose(export)]
        pub fn panel(state: mirui::model!(ListState)) {
            ui! {
                Column (gap: 4) {
                    View (id: "box2", style: (BASE, OVERRIDE))
                    View (id: "box3", style: (BASE, OVERRIDE, FINAL_H), width: 150)
                    Text (id: "count", ${ format!("{}", state.rows().len()) })
                }
            }
        }
    "#;

    let app = support::mount(source);
    assert_eq!(support::text(&app.world, "count"), "2");

    // (BASE, OVERRIDE): OVERRIDE wins on width/height, BASE supplies padding.
    let box2 = app
        .world
        .get::<Style>(support::entity(&app.world, "box2"))
        .expect("box2 style");
    assert_eq!(box2.layout.width, Dimension::px(220));
    assert_eq!(box2.layout.height, Dimension::px(60));

    // (BASE, OVERRIDE, FINAL_H) + explicit width: 150:
    // explicit wins width (150), FINAL_H wins height (80).
    let box3 = app
        .world
        .get::<Style>(support::entity(&app.world, "box3"))
        .expect("box3 style");
    assert_eq!(box3.layout.width, Dimension::px(150));
    assert_eq!(box3.layout.height, Dimension::px(80));
}

#[test]
fn inline_bubble_control_and_qualified_event_handler_path() {
    let source = r#"
        use mirui::input::event::BubbleControl;
        use mirui::prelude::*;
        use mirui::ui::widgets::{Button, Text};

        #[model]
        #[derive(Default)]
        pub struct BubbleState {
            #[observe]
            pub allow: bool,
            #[observe]
            pub child_taps: i32,
            #[observe]
            pub parent_taps: i32,
            #[observe]
            pub qual_taps: i32,
        }

        #[model]
        impl BubbleState {
            pub fn toggle(&mut self) {
                self.allow = !self.allow;
            }
            pub fn hit_child(&mut self) {
                self.child_taps += 1;
            }
            pub fn hit_parent(&mut self) {
                self.parent_taps += 1;
            }
            pub fn hit_qual(&mut self) {
                self.qual_taps += 1;
            }
        }

        mod handlers {
            use super::BubbleState;
            use mirui::prelude::*;

            #[event]
            pub fn on_qual_tap(state: model!(BubbleState)) {
                state.hit_qual();
            }
        }

        mod ui_mod {
            use super::{BubbleControl, BubbleState};
            use mirui::prelude::*;
            use mirui::ui::widgets::{Button, Text};

            #[compose]
            pub fn inner(state: model!(BubbleState)) -> Entity {
                ui! {
                    Column (id: "parent", padding: 4) on Tap {
                        state.hit_parent();
                    } {
                        Button (id: "child", "Child") on Tap {
                            state.hit_child();
                            if state.allow() {
                                return BubbleControl::Allow;
                            }
                            BubbleControl::Prevent
                        }
                        Button (id: "toggle", "Toggle") on Tap {
                            state.toggle();
                        }
                        Button (id: "qual", "Qual") on Tap (super::handlers::on_qual_tap::callback(state))
                        Text (
                            id: "stats",
                            ${ format!("c={} p={} q={}", state.child_taps(), state.parent_taps(), state.qual_taps()) }
                        )
                    }
                }
            }
        }

        #[compose(export)]
        pub fn panel(state: model!(BubbleState)) {
            use ui_mod::inner;
            ui! {
                inner (state)
            }
        }
    "#;

    let mut app = support::mount(source);
    assert_eq!(support::text(&app.world, "stats"), "c=0 p=0 q=0");

    // Default allow == false -> BubbleControl::Prevent -> parent does NOT fire.
    support::tap(&mut app, "child");
    assert_eq!(support::text(&app.world, "stats"), "c=1 p=0 q=0");

    // Toggle allow -> true -> early `return BubbleControl::Allow` -> parent DOES fire.
    support::tap(&mut app, "toggle");
    support::tap(&mut app, "child");
    assert_eq!(support::text(&app.world, "stats"), "c=2 p=1 q=0");

    // Qualified event handler path `super::handlers::on_qual_tap::callback(state)`.
    support::tap(&mut app, "qual");
    assert_eq!(support::text(&app.world, "stats"), "c=2 p=1 q=1");
}

#[test]
fn component_row_mut_field_writeback_and_rust_core_helpers() {
    let source = r#"
        use mirui::prelude::*;
        use mirui::ui::widgets::Text;

        #[component]
        pub struct Board {
            pub cell: Vec<bool>,
            pub scratch: Vec<bool>,
            pub checksum: i32,
        }

        impl Board {
            fn new() -> Self {
                Self {
                    cell: vec![true, false, true, false],
                    scratch: Vec::new(),
                    checksum: 0,
                }
            }

            fn step(&mut self) {
                self.scratch.clear();
                self.scratch.resize(self.cell.len(), false);
                for (i, pair) in self.cell.windows(2).enumerate() {
                    self.scratch[i] = pair[0] != pair[1];
                }
                core::mem::swap(&mut self.cell, &mut self.scratch);

                // Also exercise `[T; N]::map`, integer var `.max`/`.clamp`, and `.chunks(2)`.
                let base = [1, 2, 3, 4];
                let mapped = base.map(|v| v * 2);
                let mut best = 1;
                best = best.max(self.cell.len());
                let clamped = 10.clamp(0usize, best);
                let mut chunk_sum = 0i32;
                for c in mapped.chunks(2) {
                    chunk_sum += c[0] + c[1];
                }
                let live = self.cell.iter().filter(|&&b| b).count() as i32;
                self.checksum = live * 1000 + (clamped as i32) * 100 + chunk_sum;
            }
        }

        #[model]
        #[derive(Default)]
        pub struct Out {
            #[observe]
            pub last: i32,
        }

        #[model]
        impl Out {
            pub fn record(&mut self, v: i32) {
                self.last = v;
            }
        }

        #[compose(export)]
        pub fn panel(out: model!(Out)) {
            ui! {
                Column {
                    View (id: "host") [Board::new()]
                    Text (id: "last", ${ format!("{}", out.last()) })
                }
            }
        }

        #[system(export)]
        pub fn tick(boards: query!(mut Board), out: model!(Out)) {
            for board in boards {
                board.step();
                out.record(board.checksum);
            }
        }
    "#;

    let out = Compiler::new().compile_str(source).expect("compile module");
    let bytes: Rc<[u8]> = Rc::from(
        ModulePackage::new(out.mrvm_bytes)
            .encode_mirx()
            .expect("package module"),
    );
    let module = mirvm::Module::from_mirx(bytes).expect("valid module");
    let mut app = App::headless(120, 80);
    let root = app.spawn_root().id();
    let handle = app.load_module(&module).expect("load module");
    let id = handle.id();
    VmRuntime::mount(&mut app.world, root, id, "panel", &[]).expect("mount");
    app.add_system(handle.system("tick").expect("tick system"));

    // Initial cell = [T, F, T, F].
    // windows(2) => [(T,F), (F,T), (T,F)] => all 3 differ => scratch = [T, T, T, F]
    // After swap: cell = [T, T, T, F] (live = 3).
    // best = 1.max(4usize) = 4; clamped = 10.clamp(0, 4) = 4.
    // mapped = [2, 4, 6, 8]; chunks(2) sum = 20.
    // checksum = 3 * 1000 + 4 * 100 + 20 = 3420.
    app.step();
    assert_eq!(support::text(&app.world, "last"), "3420");

    // Second step: cell = [T, T, T, F].
    // windows(2) => [(T,T)=F, (T,T)=F, (T,F)=T] => scratch = [F, F, T, F] (live = 1).
    // checksum = 1 * 1000 + 4 * 100 + 20 = 1420.
    app.step();
    assert_eq!(support::text(&app.world, "last"), "1420");
}
