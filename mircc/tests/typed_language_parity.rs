//! End-to-end native-vs-VM parity tests for:
//! 1. Described `ModelCodec` trait + module `impl ModelCodec` (`encode` / `prepare` / `apply`),
//! 2. Type-erased generic `Signal<T>` for arbitrary module structs, arrays, and `Vec<T>`,
//! 3. Module-local `#[component]` + `#[view]` custom widgets instantiated directly in `ui!`,
//! 4. Cross-module role imports (`#[animate]`, `ui!(compose ...)`, `#[view]`), described enum
//!    variant imports, and qualified described unit-struct components,
//! 5. Staged `commands.set::<prop::P>` (with entity ownership verification) and named
//!    `on CreatePage(handler::callback(...))`,
//! 6. Multi-`ui!` compose bodies, `prop!(String)` `&str` coercion, `[T]::try_into`,
//!    `usize::saturating_add_signed`, and `DimPoint::CENTER`.

mod support;

use std::collections::BTreeMap;
use std::rc::Rc;

use mircc::Compiler;
use mirui::api::NativeApi;
use mirui::app::App;
use mirui::core::persistence::{EncodeOutcome, ModelCodec, PersistenceError};
use mirui::input::event::focus::Focusable;
use mirui::prelude::*;
use mirui::ui::{Hidden, IgnoreHitTest, Style};
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::{ModulePackage, Val, VmError};

#[mirui::model]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct NativeCounter {
    #[observe]
    value: u32,
    busy: bool,
}

#[mirui::model]
impl NativeCounter {}

#[cfg(feature = "audio")]
#[test]
fn audio_constants_and_runtime_calls_share_the_standard_catalog() {
    let app = support::mount(
        r#"
        use mirui::audio::{AudioTone, Waveform};
        use mirui::prelude::*;

        const NOTE: AudioTone = AudioTone::new(60, Waveform::Square, 120, 200).with_delay_ms(30);

        #[compose(export)]
        pub fn panel() -> Entity {
            let tone = NOTE.with_delay_ms(NOTE.delay_ms + 12);
            ui! { Text(id: "tone", format!("{}:{}", tone.pitch, tone.delay_ms)) }
        }
        "#,
    );
    assert_eq!(support::text(&app.world, "tone"), "60:42");
}

#[test]
fn model_codec_encode_prepare_apply_parity() {
    struct NativeArchive;
    impl ModelCodec for NativeArchive {
        type Model = NativeCounter;
        type Prepared = NativeCounter;

        fn encode(
            &self,
            model: &NativeCounter,
            output: &mut Vec<u8>,
        ) -> Result<EncodeOutcome, PersistenceError> {
            if model.busy {
                return Ok(EncodeOutcome::Deferred);
            }
            output.clear();
            output
                .try_reserve_exact(8)
                .map_err(|_| PersistenceError::Capacity)?;
            output.extend_from_slice(b"CNT1");
            output.extend_from_slice(&model.value.to_le_bytes());
            Ok(EncodeOutcome::Encoded)
        }

        fn prepare(
            &self,
            _: &NativeCounter,
            bytes: &[u8],
        ) -> Result<NativeCounter, PersistenceError> {
            if bytes.len() != 8 || &bytes[0..4] != b"CNT1" {
                return Err(PersistenceError::InvalidArchive);
            }
            let raw: [u8; 4] = bytes[4..8]
                .try_into()
                .map_err(|_| PersistenceError::InvalidArchive)?;
            Ok(NativeCounter {
                value: u32::from_le_bytes(raw),
                busy: false,
            })
        }

        fn apply(&self, model: &mut NativeCounter, prepared: NativeCounter) {
            *model = prepared;
        }
    }

    let source = r#"
        use mirui::core::persistence::{EncodeOutcome, ModelCodec, PersistenceError};
        use mirui::prelude::*;

        #[model]
        #[derive(Clone, Copy, Default, PartialEq, Eq)]
        pub struct Counter {
            #[observe]
            pub value: u32,
            pub busy: bool,
        }

        pub struct CounterArchive;

        impl ModelCodec for CounterArchive {
            type Model = Counter;
            type Prepared = Counter;

            fn encode(
                &self,
                model: &Counter,
                output: &mut Vec<u8>,
            ) -> Result<EncodeOutcome, PersistenceError> {
                if model.busy {
                    return Ok(EncodeOutcome::Deferred);
                }
                output.clear();
                output
                    .try_reserve_exact(8)
                    .map_err(|_| PersistenceError::Capacity)?;
                output.extend_from_slice(b"CNT1");
                output.extend_from_slice(&model.value.to_le_bytes());
                Ok(EncodeOutcome::Encoded)
            }

            fn prepare(&self, _: &Counter, bytes: &[u8]) -> Result<Counter, PersistenceError> {
                if bytes.len() != 8 || &bytes[0..4] != b"CNT1" {
                    return Err(PersistenceError::InvalidArchive);
                }
                let raw: [u8; 4] = bytes[4..8]
                    .try_into()
                    .map_err(|_| PersistenceError::InvalidArchive)?;
                Ok(Counter {
                    value: u32::from_le_bytes(raw),
                    busy: false,
                })
            }

            fn apply(&self, model: &mut Counter, prepared: Counter) {
                *model = prepared;
            }
        }

        fn run_codec<C: ModelCodec<Model = Counter, Prepared = Counter>>(
            codec: &C,
            model: &mut Counter,
            value: u32,
            busy: bool,
        ) -> u32 {
            model.value = value;
            model.busy = busy;
            let mut buf = Vec::new();
            let outcome = codec.encode(model, &mut buf).unwrap();
            if outcome == EncodeOutcome::Deferred {
                return 0xFFFF;
            }
            model.value = 0;
            let prepared = codec.prepare(model, &buf).unwrap();
            codec.apply(model, prepared);
            model.value
        }

        #[model]
        impl Counter {
            pub fn new() -> Self {
                Self::default()
            }

            pub fn test_roundtrip(&mut self, value: u32, busy: bool) -> u32 {
                run_codec(&CounterArchive, self, value, busy)
            }

            pub fn test_bad_bytes(&self) -> bool {
                matches!(
                    CounterArchive.prepare(self, b"BAD!"),
                    Err(PersistenceError::InvalidArchive)
                )
            }
        }
    "#;

    let out = Compiler::new()
        .with_api(mirui::api::MiruiPersistence::description())
        .compile_str(source)
        .expect("compile ModelCodec module");
    let bytes: Rc<[u8]> = Rc::from(
        ModulePackage::new(out.mrvm_bytes)
            .encode_mirx()
            .expect("package module"),
    );
    let module = mirvm::Module::from_mirx(bytes).expect("valid module");
    let mut app = App::headless(64, 64);
    let id = app.load_module(&module).expect("load module").id();
    let slot = app
        .world
        .resource::<VmRuntime>()
        .unwrap()
        .module_model_slots(id)
        .unwrap()[0];

    // Compare native vs VM roundtrip for normal and deferred cases.
    let mut native_buf = Vec::new();
    let native_src = NativeCounter {
        value: 0x1234_5678,
        busy: false,
    };
    assert_eq!(
        NativeArchive.encode(&native_src, &mut native_buf).unwrap(),
        EncodeOutcome::Encoded
    );
    let mut native_dst = NativeCounter::default();
    let native_prep = NativeArchive.prepare(&native_dst, &native_buf).unwrap();
    NativeArchive.apply(&mut native_dst, native_prep);

    let vm_val = app
        .call_model_method(
            id,
            slot,
            "test_roundtrip",
            &[Val::u32(0x1234_5678), Val::bool(false)],
        )
        .expect("call test_roundtrip");
    assert_eq!(vm_val, Val::u32(native_dst.value));

    let vm_deferred = app
        .call_model_method(id, slot, "test_roundtrip", &[Val::u32(42), Val::bool(true)])
        .expect("call deferred");
    assert_eq!(vm_deferred, Val::u32(0xFFFF));

    let vm_bad = app
        .call_model_method(id, slot, "test_bad_bytes", &[])
        .expect("call bad bytes");
    assert_eq!(vm_bad, Val::bool(true));
}

#[test]
fn generic_signal_struct_array_and_vec_parity() {
    let source = r#"
        use mirui::prelude::*;
        use mirui::ui::widgets::{Button, Text};

        #[derive(Clone, Copy, Default)]
        struct Stats {
            hits: i32,
            streak: u32,
        }

        #[derive(Clone, Copy)]
        struct Card {
            id: u32,
            a: i32,
            b: i32,
            c: i32,
        }

        #[derive(Clone)]
        struct Fruit {
            name: &'static str,
            color: ColorToken,
        }

        const PALETTE: [Fruit; 3] = [
            Fruit { name: "Apple", color: ColorToken::Error },
            Fruit { name: "Lime", color: ColorToken::Success },
            Fruit { name: "Plum", color: ColorToken::Primary },
        ];

        #[compose]
        fn fruit_rows(rows: Signal<Vec<Fruit>>) {
            ui! {
                Column (id: "list") {
                    walk ${ rows.get() } with fruit {
                        Text (text: fruit.name, text_color: fruit.color)
                    }
                }
            };
        }

        #[compose(export)]
        pub fn panel() {
            let stats = Signal::new(Stats::default());
            let cards = Signal::new([
                Card { id: 1, a: 10, b: 20, c: 30 },
                Card { id: 2, a: 40, b: 50, c: 60 },
                Card { id: 3, a: 70, b: 80, c: 90 },
            ]);
            let fruits = Signal::new(vec![PALETTE[0].clone(), PALETTE[1].clone()]);
            let (stats_tap, cards_tap, fruits_inc, fruits_dec) = (
                stats.clone(),
                cards.clone(),
                fruits.clone(),
                fruits.clone(),
            );
            let fruits_label = fruits.clone();
            let fruits_walk = fruits.clone();
            ui! {
                Column (gap: 4) {
                    Text (
                        id: "stats_out",
                        capacity: 32,
                        ${ format_args!("{}:{}", stats.get().hits, stats.get().streak) }
                    )
                    Text (
                        id: "cards_out",
                        capacity: 32,
                        ${ format_args!("{}:{}", cards.with(|arr| arr[0].id), cards.with(|arr| arr[0].a + arr[2].c)) }
                    )
                    Text (
                        id: "fruits_out",
                        capacity: 32,
                        ${ format_args!("{} fruits", fruits_label.with(|f| f.len())) }
                    )
                    Button (id: "bump_all", "Bump") on Tap {
                        stats_tap.update(|s| {
                            s.hits += 2;
                            s.streak += 1;
                        });
                        cards_tap.update(|arr| {
                            arr[0].a += 5;
                            arr[2].c += 10;
                            arr.rotate_left(1);
                        });
                        fruits_inc.update(|f| {
                            let next = PALETTE[f.len() % PALETTE.len()].clone();
                            f.push(next);
                        });
                    }
                    Button (id: "pop_fruit", "Pop") on Tap {
                        fruits_dec.update(|f| {
                            f.pop();
                        });
                    }
                    fruit_rows (fruits_walk)
                }
            };
        }
    "#;

    let mut app = support::mount(source);
    assert_eq!(support::text(&app.world, "stats_out"), "0:0");
    assert_eq!(support::text(&app.world, "cards_out"), "1:100");
    assert_eq!(support::text(&app.world, "fruits_out"), "2 fruits");

    support::tap(&mut app, "bump_all");
    assert_eq!(support::text(&app.world, "stats_out"), "2:1");
    // After arr[0].a += 5 (15), arr[2].c += 10 (100), rotate_left(1):
    // arr = [Card{id:2,a:40,b:50,c:60}, Card{id:3,a:70,b:80,c:100}, Card{id:1,a:15,b:20,c:30}]
    // arr[0].id = 2, arr[0].a + arr[2].c = 40 + 30 = 70
    assert_eq!(support::text(&app.world, "cards_out"), "2:70");
    assert_eq!(support::text(&app.world, "fruits_out"), "3 fruits");

    support::tap(&mut app, "pop_fruit");
    assert_eq!(support::text(&app.world, "fruits_out"), "2 fruits");
}

#[test]
fn local_component_view_widget_in_ui_parity() {
    let source = r#"
        use mirui::prelude::draw::*;
        use mirui::prelude::*;

        const PALETTE: [Color; 3] = [
            Color::rgb(68, 204, 188),
            Color::rgb(242, 184, 64),
            Color::rgb(238, 122, 112),
        ];

        #[component]
        #[derive(Clone, Copy)]
        pub struct Diamond {
            #[property]
            pub color: Color,
            #[property]
            pub line_width: Fixed,
        }

        impl Diamond {
            fn next_color(self) -> Self {
                let index = PALETTE
                    .iter()
                    .position(|c| *c == self.color)
                    .unwrap_or(0);
                Self {
                    color: PALETTE[(index + 1) % PALETTE.len()],
                    ..self
                }
            }
        }

        impl Default for Diamond {
            fn default() -> Self {
                Self {
                    color: PALETTE[0],
                    line_width: Fixed::from_int(3),
                }
            }
        }

        #[view(component = Diamond, name = "Diamond", priority = 60)]
        pub fn diamond_render(component: component!(), paint: paint!()) {
            let area = paint.rect();
            let transform = paint.transform();
            paint.draw(&DrawCommand::Fill {
                area,
                transform,
                quad: None,
                color: component.color,
                radius: Fixed::from_int(12),
                opa: 255,
            });
            paint.draw(&DrawCommand::Border {
                area,
                transform,
                quad: None,
                color: Color::rgb(255, 255, 255),
                width: component.line_width,
                radius: Fixed::from_int(12),
                opa: 255,
            });
        }

        #[compose(export)]
        pub fn panel() {
            let tint = Signal::new(PALETTE[1]);
            let tint_tap = tint.clone();
            ui! {
                Row (width: 200, height: 100, padding: 8, gap: 8, bg_color: Color::rgb(12, 14, 18)) {
                    Diamond (
                        id: "tile_a",
                        color: PALETTE[0],
                        width: 64,
                        height: 64,
                        bg_color: Color::rgb(24, 28, 36),
                        border_radius: 12
                    ) on Tap(|event: event!(Tap), rows: query!(Diamond), commands: commands!()| {
                        let next = rows.get(event.target).copied().map(Diamond::next_color);
                        if let Some(next) = next {
                            commands.insert(event.target, next);
                        }
                    })
                    Diamond (
                        id: "tile_b",
                        color: ${ tint.get() },
                        line_width: Fixed::from_int(4),
                        width: 64,
                        height: 64
                    ) on Tap {
                        tint_tap.set(PALETTE[2]);
                    }
                }
            };
        }
    "#;

    let mut app = support::mount(source);
    let tile_a = support::entity(&app.world, "tile_a");
    let tile_b = support::entity(&app.world, "tile_b");
    let rect_a = app.world.get::<mirui::ui::ComputedRect>(tile_a).unwrap().0;
    let rect_b = app.world.get::<mirui::ui::ComputedRect>(tile_b).unwrap().0;
    assert_eq!(rect_a.w.to_int(), 64);
    assert_eq!(rect_a.h.to_int(), 64);
    assert_eq!(rect_b.w.to_int(), 64);
    assert_eq!(rect_b.h.to_int(), 64);

    // Framebuffer should contain pixels painted by the custom Diamond view.
    let before = support::conformance::pixels(&mut app);
    assert!(
        before.iter().any(|&b| b != 0),
        "custom view rendered pixels"
    );

    // Tap both tiles: tile_a mutates via commands.insert, tile_b mutates via reactive field binding.
    support::tap(&mut app, "tile_a");
    support::tap(&mut app, "tile_b");
    let after = support::conformance::pixels(&mut app);
    assert_ne!(
        before, after,
        "recolored Diamond widgets must re-render visibly"
    );
}

#[test]
fn cross_module_role_imports_enum_variants_and_qualified_unit_components() {
    let mut files = BTreeMap::new();
    files.insert(
        "motion.rs".to_string(),
        r#"
            use mirui::prelude::*;

            #[animate(component = DriftX)]
            pub fn apply_drift_x(value: motion!(), style: component!(mut Style)) {
                style.layout.left = Dimension::Px(value);
            }
        "#
        .to_string(),
    );
    files.insert(
        "card.rs".to_string(),
        r#"
            use mirui::prelude::*;
            use mirui::ui::widgets::Text;

            ui!(compose Card {
                Column (padding: 4) {
                    @@body {
                        Text (id: "card_default", "fallback")
                    }
                }
            });
        "#
        .to_string(),
    );
    files.insert(
        "render.rs".to_string(),
        r#"
            use mirui::prelude::*;

            #[component]
            #[derive(Clone, Copy, Default)]
            pub struct Field;

            #[view(component = Field, name = "Field", priority = 60)]
            fn field_render(_c: component!(), _p: paint!()) {}

            pub use field_render::view as field_view;
        "#
        .to_string(),
    );

    let root = r#"
        mod motion;
        mod card;
        mod render;

        use mirui::anim::{PlayMode, Tween};
        use mirui::prelude::*;
        use mirui::render::path::PathCmd::{LineTo, MoveTo};
        use mirui::ui::widgets::TextAlign::*;
        use mirui::ui::widgets::{ParagraphStyle, Text};
        use self::card::Card;
        use self::motion::DriftX;
        #[allow(unused_imports)]
        use self::render::{Field, field_view};

        pub fn align_score() -> i32 {
            let align = Center;
            let cmd = MoveTo(Point::new(1, 2));
            let base = match align {
                Start => 10,
                Center => 20,
                End => 30,
                Justify => 40,
            };
            let extra = match cmd {
                MoveTo(p) => p.x.to_int() + p.y.to_int(),
                LineTo(_) => 99,
                _ => 0,
            };
            base + extra
        }

        #[install]
        pub fn install(setup: &mut Setup<'_>) {
            setup.with_widget(ui!(compose Card));
        }

        #[compose(export)]
        pub fn panel() {
            ui! {
                Column (padding: 4) {
                    Card () {
                        @body {
                            Text (
                                id: "card_body",
                                "inside card",
                                paragraph: ParagraphStyle::default().with_align(Start)
                            )
                        }
                    }
                    View (id: "unit_box", width: 20, height: 20) [
                        mirui::ui::IgnoreHitTest,
                        mirui::input::event::focus::Focusable,
                        mirui::ui::Hidden,
                        DriftX(
                            Tween::new(
                                Fixed::ZERO,
                                Fixed::from_int(10),
                                100,
                                &mirui::anim::ease::LINEAR,
                                PlayMode::Once,
                            )
                            .into()
                        ),
                    ]
                }
            };
        }
    "#;

    let out = Compiler::new()
        .compile_sources(root, &files)
        .expect("compile multi-module crate");
    let bytes: Rc<[u8]> = Rc::from(
        ModulePackage::new(out.mrvm_bytes)
            .encode_mirx()
            .expect("package module"),
    );
    let module = mirvm::Module::from_mirx(bytes).expect("valid module");
    let mut app = App::headless(160, 120);
    let root_e = app.spawn_root().id();
    let id = app.load_module(&module).expect("load module").id();

    let score = VmRuntime::call_named(&mut app.world, id, "align_score", &[]).expect("align_score");
    assert_eq!(score, Val::i32(23));

    VmRuntime::mount(&mut app.world, root_e, id, "panel", &[]).expect("mount panel");
    app.step();
    assert_eq!(support::text(&app.world, "card_body"), "inside card");
    let unit_box = support::entity(&app.world, "unit_box");
    assert!(app.world.has::<IgnoreHitTest>(unit_box));
    assert!(app.world.has::<Focusable>(unit_box));
    assert!(app.world.has::<Hidden>(unit_box));
}

#[test]
fn commands_set_prop_staged_and_ownership_rejection() {
    let source = r#"
        use mirui::input::event::focus::FocusState;
        use mirui::prelude::*;
        use mirui::ui::property::prop;
        use mirui::ui::widgets::{Button, Text};

        #[component]
        #[derive(Clone, Copy, Default)]
        struct Mover {
            x: i32,
        }

        #[component]
        #[derive(Clone, Copy, Default)]
        struct LabelTag;

        #[system]
        pub fn move_widgets(rows: query!(Entity, Mover), commands: commands!()) {
            for (entity, mover) in rows {
                commands.set::<prop::Left>(entity, Dimension::px(mover.x));
                commands.set::<prop::Top>(entity, Dimension::px(mover.x * 2));
                commands.set::<prop::BackgroundColor>(entity, ThemedColor::from(Color::rgb(10, 20, 30)));
                commands.set::<prop::Opacity>(entity, 180u8);
            }
        }

        #[system]
        pub fn tamper_host(focus: res!(FocusState), commands: commands!()) {
            if let Some(target) = focus.focused {
                commands.set::<prop::Left>(target, Dimension::px(999));
            }
        }

        #[compose(export)]
        pub fn panel() {
            ui! {
                Column (width: 200, height: 120) {
                    View (id: "mover", width: 20, height: 20) [
                        mirui::ui::OffscreenRender::default(),
                        Mover { x: 42 },
                    ]
                    Text (id: "label", "before") [LabelTag]
                    Button (id: "set_text", "Set") on Tap(
                        |_ev: event!(Tap), labels: query!(Entity, LabelTag), commands: commands!()| {
                            for (e, _) in labels {
                                commands.set::<prop::TextContent>(e, String::from("after"));
                            }
                        }
                    )
                }
            };
        }

        #[install(export)]
        pub fn setup(setup: &mut Setup<'_>) {
            setup.add_system(move_widgets::system());
        }
    "#;

    let out = Compiler::new().compile_str(source).expect("compile module");
    let bytes: Rc<[u8]> = Rc::from(
        ModulePackage::new(out.mrvm_bytes)
            .encode_mirx()
            .expect("package module"),
    );
    let module = mirvm::Module::from_mirx(bytes).expect("valid module");
    let mut app = App::headless(240, 160);
    let root = app.spawn_root().id();
    // Spawn a host-owned widget outside the module to verify ownership rejection.
    let host_widget = app.compose(root, |cx| mirui::ui! { View () });
    let id = app.load_module(&module).expect("load module").id();
    app.install_module(id).expect("install module");
    VmRuntime::mount(&mut app.world, root, id, "panel", &[]).expect("mount panel");
    app.step();

    let mover = support::entity(&app.world, "mover");
    let style = app.world.get::<Style>(mover).expect("mover style");
    assert_eq!(style.layout.left, Dimension::px(42));
    assert_eq!(style.layout.top, Dimension::px(84));
    assert_eq!(
        style.bg_color,
        Some(ThemedColor::from(Color::rgb(10, 20, 30)))
    );
    assert_eq!(
        app.world
            .get::<mirui::ui::OffscreenRender>(mover)
            .map(|o| o.opacity),
        Some(180)
    );

    // Staged TextContent update on module-owned widget works.
    assert_eq!(support::text(&app.world, "label"), "before");
    support::tap(&mut app, "set_text");
    app.step();
    assert_eq!(support::text(&app.world, "label"), "after");

    // Staged prop::Left update on host-owned entity must be rejected without mutating it.
    let host_before = app.world.get::<Style>(host_widget).map(|s| s.layout.left);
    app.world
        .insert_resource(mirui::input::event::focus::FocusState {
            focused: Some(host_widget),
        });
    let err = VmRuntime::call_named(&mut app.world, id, "tamper_host", &[]);
    assert!(
        matches!(err, Err(VmError::PermissionDenied)),
        "expected PermissionDenied for host entity, got {err:?}"
    );
    app.step();
    let host_after = app.world.get::<Style>(host_widget).map(|s| s.layout.left);
    assert_eq!(
        host_before, host_after,
        "host-owned widget must not be mutated by module commands.set"
    );
}

#[test]
fn named_create_page_callback_and_quick_wins_parity() {
    let source = r#"
        use mirui::prelude::*;
        use mirui::types::DimPoint;
        use mirui::ui::widgets::navigation::{CreatePage, NavigationPath, NavigationStack};
        use mirui::ui::widgets::{Button, Text};

        #[derive(Clone, Copy, PartialEq, Eq)]
        pub enum Route {
            Detail(u8),
        }

        #[model]
        pub struct NavState {
            pub path: model!(owned NavigationPath<Route>),
        }

        #[model]
        impl NavState {
            pub fn new() -> Self {
                Self {
                    path: NavigationPath::with_capacity(4).into(),
                }
            }
        }

        #[compose]
        fn badge(title: prop!(String)) -> Entity {
            ui! { Text (id: "badge_one", ${ title.get() }) };
            ui! { Text (id: "badge_two", "second") }
        }

        #[compose]
        fn home_page(path: model!(NavigationPath<Route>)) -> Entity {
            ui! {
                Column () {
                    Text (id: "page_title", "Home")
                    Button (id: "go_detail", "Go") on Tap {
                        let _ = path.push(Route::Detail(7));
                    }
                }
            }
        }

        #[compose]
        fn detail_page(n: u8) -> Entity {
            ui! { Text (id: "detail_title", ${ format!("Detail {n}") }) }
        }

        #[event]
        fn create_page(
            event: event!(CreatePage<Route>),
            _path: model!(NavigationPath<Route>),
        ) -> Entity {
            match *event.route() {
                Route::Detail(n) => ui! { detail_page (n) },
            }
        }

        #[compose(export)]
        pub fn panel(state: model!(NavState)) {
            let path = state.path();
            ui! {
                Column (gap: 4, width: 200, height: 140) {
                    badge ("hello from &str")
                    NavigationStack (id: "stack", path: path.clone(), grow: 1) {
                        home_page (path.clone())
                    } on CreatePage(create_page::callback(path))
                }
            };
        }

        pub fn check_stdlib() -> i32 {
            let a: usize = 5usize.saturating_add_signed(-3);
            let b: usize = 2usize.saturating_add_signed(-10);
            let c: usize = 5usize.saturating_add_signed(4);
            let (cx, cy) = DimPoint::CENTER.resolve(Fixed::from_int(100), Fixed::from_int(40));
            let bytes = [1u8, 0, 0, 0, 2];
            let ok_val = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
            let err_check: Result<[u8; 4], _> = bytes[0..2].try_into();
            if err_check.is_ok() {
                return -1;
            }
            (a + b + c) as i32 + cx.to_int() + cy.to_int() + ok_val as i32
        }
    "#;

    let out = Compiler::new().compile_str(source).expect("compile module");
    let bytes: Rc<[u8]> = Rc::from(
        ModulePackage::new(out.mrvm_bytes)
            .encode_mirx()
            .expect("package module"),
    );
    let module = mirvm::Module::from_mirx(bytes).expect("valid module");
    let mut app = App::headless(240, 160);
    app.with_widget(mirui::ui::widgets::navigation::view::<
        mirui::api::DynValue<0>,
    >())
    .with_default_systems();
    let root = app.spawn_root().id();
    let id = app.load_module(&module).expect("load module").id();

    let res = VmRuntime::call_named(&mut app.world, id, "check_stdlib", &[]).expect("check_stdlib");
    // a=2, b=0, c=9 -> 11; cx=50, cy=20 -> 70; ok_val=1 -> 82
    assert_eq!(res, Val::i32(82));

    VmRuntime::mount(&mut app.world, root, id, "panel", &[]).expect("mount panel");
    app.step();
    assert_eq!(support::text(&app.world, "badge_one"), "hello from &str");
    assert_eq!(support::text(&app.world, "badge_two"), "second");
    assert_eq!(support::text(&app.world, "page_title"), "Home");

    support::tap(&mut app, "go_detail");
    app.step();
    assert_eq!(support::text(&app.world, "detail_title"), "Detail 7");
}
