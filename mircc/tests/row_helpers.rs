//! Proposal B: component-row and style-row parameters in helper functions via
//! per-call-kind monomorphization (`Value` vs `Row`), with zero runtime
//! overhead and no new VM opcodes.

mod support;
#[path = "../../tests/support/tracking_allocator.rs"]
mod tracking_allocator;

use mircc::Compiler;
use mirui::app::App;
use mirui::prelude::*;
use mirui::types::Fixed;
use mirui::ui::IdMap;
use mirui::ui::widgets::Text;
use mirvm::Module;
use mirvm::runtime::{MirvmAppExt, VmRuntime};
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

fn compile_typed(name: &str, src: &str) -> Module {
    let out = Compiler::new()
        .with_module_name(name)
        .with_new_pipeline()
        .compile_str(src)
        .unwrap_or_else(|error| panic!("compile `{name}` failed:\n{error}"));
    Module::from_mrvm(out.mrvm_bytes).expect("verify module")
}

fn entity(world: &mirui::ecs::World, name: &str) -> mirui::ecs::Entity {
    world
        .resource::<IdMap>()
        .and_then(|ids| ids.get(name))
        .unwrap_or_else(|| panic!("missing named entity `{name}`"))
}

// ============================================================================
// 1. Paint & typed #[view] helpers passing ctx.style() (&Style), query Style
//    (&Style + &mut PaintCtx), and component!() (&Frame + &mut PaintCtx) —
//    pixel-identical to native and 0-alloc steady state.
// ============================================================================

dual_module!(paint_view_mod {
    use mirui::prelude::*;
    use mirui::render::command::DrawCommand;
    use mirui::types::{Color, Fixed, Rect};
    use mirui::ui::view::PaintCtx;

    #[component]
    pub struct Frame {
        pub inset: i32,
        pub accent: Color,
    }

    #[component]
    pub struct Swatch {
        pub tag: u32,
    }

    fn border_width_of(style: &Style) -> Fixed {
        style.border_width
    }

    fn border_metrics(style: &Style) -> (Fixed, Fixed) {
        (border_width_of(style), style.border_radius)
    }

    fn draw_border_from_style(style: &Style, ctx: &mut PaintCtx) {
        let (width, radius) = border_metrics(style);
        let area = ctx.rect();
        let transform = ctx.transform();
        ctx.draw(&DrawCommand::Border {
            area,
            transform,
            quad: None,
            color: Color::rgb(235, 240, 250),
            width,
            radius,
            opa: 255,
        });
    }

    fn draw_inner(frame: &Frame, border_w: Fixed, ctx: &mut PaintCtx) {
        let area = ctx.rect();
        let transform = ctx.transform();
        let pad = Fixed::from_int(frame.inset) + border_w;
        let inner = Rect::new(
            area.x + pad,
            area.y + pad,
            area.w - pad * Fixed::from_int(2),
            area.h - pad * Fixed::from_int(2),
        );
        ctx.draw(&DrawCommand::Fill {
            area: inner,
            transform,
            quad: None,
            color: frame.accent,
            radius: Fixed::from_int(2),
            opa: 255,
        });
    }

    #[view(component = Frame, priority = 70)]
    pub fn draw_frame(ctx: paint!(), frame: component!(), swatches: query!(Style; with Swatch;)) {
        // Inline `ctx.style()` passed directly into chained helpers.
        let (inline_w, _) = border_metrics(ctx.style());
        // Bound `let s = ctx.style()` passed into a helper.
        let s = ctx.style();
        let bound_w = border_width_of(s);
        // Queried `&Style` row passed alongside `ctx: &mut PaintCtx`.
        for swatch_style in swatches {
            draw_border_from_style(swatch_style, ctx);
        }
        // `component!()` `&Frame` row passed alongside `ctx: &mut PaintCtx`.
        let pad_w = if inline_w == bound_w { inline_w } else { Fixed::ZERO };
        draw_inner(frame, pad_w, ctx);
    }

    #[compose(export)]
    pub fn scene() -> Entity {
        ui! {
            View (width: 48, height: 48, bg_color: Color::rgb(18, 22, 32)) {
                View (
                    id: "swatch",
                    width: 4,
                    height: 4,
                    border_width: 3,
                    border_radius: 7
                ) [
                    Swatch { tag: 1 },
                ]
                View (
                    id: "card",
                    width: 36,
                    height: 36,
                    border_width: 3,
                    border_radius: 7,
                    bg_color: Color::rgb(36, 46, 68)
                ) [
                    Frame { inset: 4, accent: Color::rgb(72, 196, 168) },
                ]
            }
        }
    }

    #[install(export)]
    pub fn setup(app: &mut Setup<'_>) {
        app.with_widget(draw_frame::view());
    }
});

#[test]
fn paint_and_view_row_helpers_match_native_pixels_with_zero_steady_allocs() {
    let module = compile_typed("paint_view_row_helpers", paint_view_mod::SOURCE);

    let mut native: Headless = App::headless(48, 48);
    native.with_default_widgets();
    native.with_widget(paint_view_mod::draw_frame::view());
    let nroot = native.spawn_root().id();
    native.compose(nroot, paint_view_mod::scene());
    native.step();
    let native_px = pixels(&mut native);

    let mut vm: Headless = App::headless(48, 48);
    vm.with_default_widgets();
    let vroot = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    VmRuntime::mount(&mut vm.world, vroot, handle.id(), "scene", &[]).expect("mount");
    vm.step();
    let vm_px = pixels(&mut vm);

    assert_eq!(
        vm_px, native_px,
        "VM view row helpers must match native pixels"
    );
    assert!(
        vm_px
            .chunks_exact(4)
            .any(|p| p[0] == 72 && p[1] == 196 && p[2] == 168),
        "inner accent fill from draw_inner(frame, pad_w, ctx) must be visible"
    );

    // Steady-state repaint: mark the card dirty and re-render with 0 heap allocations.
    let card = entity(&vm.world, "card");
    vm.world.mark_subtree_dirty(card);
    vm.render_dirty().expect("warm render");
    vm.world.mark_subtree_dirty(card);
    let allocs = tracking_allocator::tracked_allocations(|| {
        vm.render_dirty().expect("steady render");
    });
    assert_eq!(
        allocs, 0,
        "steady-state repaint through row-specialized view helpers must not allocate"
    );
}

// ============================================================================
// 2. Query & component row helpers: &C and &mut C (module + described/builtin),
//    same helper called with BOTH values and rows, and chained forwarding.
// ============================================================================

dual_module!(query_helpers_mod {
    use mirui::prelude::*;
    use mirui::types::Fixed;
    use mirui::ui::widgets::Text;

    #[component]
    pub struct Counter {
        pub value: i32,
        pub step: i32,
    }

    impl Counter {
        fn score(&self) -> i32 {
            self.value * 10 + self.step
        }

        fn bump(&mut self) {
            self.value += self.step;
        }
    }

    fn read_total(c: &Counter) -> i32 {
        c.score() + c.value
    }

    fn apply_step(c: &mut Counter, extra: i32) {
        c.bump();
        c.value += extra;
    }

    fn advance_chained(c: &mut Counter, extra: i32) -> i32 {
        apply_step(c, extra);
        // Downgrade &mut Counter row -> &Counter row in a chained helper call,
        // plus explicit `&*c` reborrow.
        let a = read_total(c);
        let b = read_total(&*c);
        a + b
    }

    fn set_border_inner(s: &mut Style, w: Fixed) {
        s.border_width = w;
    }

    fn set_border_chained(s: &mut Style, w: Fixed) -> Fixed {
        set_border_inner(s, w);
        read_border(s)
    }

    fn read_border(s: &Style) -> Fixed {
        s.border_width
    }

    fn relabel_text(t: &mut Text, msg: &str) {
        let _ = t.try_set_str(msg);
    }

    #[compose(export)]
    pub fn panel() -> Entity {
        ui! {
            Column {
                View (id: "item", width: 20, height: 20, border_width: 1) [
                    Counter { value: 2, step: 3 },
                ]
                Text ("init", id: "out")
            }
        }
    }

    #[system(export)]
    pub fn tick(
        counters: query!(mut Counter, mut Style),
        texts: query!(mut Text),
    ) {
        // Call the exact same helpers with plain local values (&Counter / &mut Counter).
        let mut local = Counter { value: 4, step: 5 };
        let val_score = advance_chained(&mut local, 1);
        let val_read = read_total(&local);

        // Call the exact same helpers with query rows (&mut Counter, &mut Style).
        let mut row_score = 0;
        let mut row_border = 0;
        for (c, s) in counters {
            row_score += advance_chained(c, 2);
            row_border += set_border_chained(s, Fixed::from_int(6)).to_int();
        }

        let summary = format!("{val_score}|{val_read}|{row_score}|{row_border}");
        for t in texts {
            relabel_text(t, &summary);
        }
    }
});

#[test]
fn query_and_component_row_helpers_specialize_value_row_and_chains() {
    let module = compile_typed("query_helpers", query_helpers_mod::SOURCE);

    let mut native: Headless = App::headless(64, 48);
    native.with_default_widgets();
    let nroot = native.spawn_root().id();
    native.compose(nroot, query_helpers_mod::panel());
    native.add_system(query_helpers_mod::tick::system());
    native.step();

    let mut vm: Headless = App::headless(64, 48);
    vm.with_default_widgets();
    let vroot = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    VmRuntime::mount(&mut vm.world, vroot, handle.id(), "panel", &[]).expect("mount");
    vm.add_system(handle.system("tick").unwrap());
    vm.step();

    let n_text = native
        .world
        .get::<Text>(entity(&native.world, "out"))
        .unwrap()
        .resolve(None)
        .into_owned();
    let v_text = vm
        .world
        .get::<Text>(entity(&vm.world, "out"))
        .unwrap()
        .resolve(None)
        .into_owned();
    assert_eq!(v_text, n_text);
    // local: value 4 -> 4+5+1=10, score=105, read_total=115, advance=230, val_read=115
    // row:   value 2 -> 2+3+2=7,  score=73,  read_total=80,  advance=160, border=6
    assert_eq!(v_text, "230|115|160|6");

    let n_border = native
        .world
        .get::<Style>(entity(&native.world, "item"))
        .unwrap()
        .border_width;
    let v_border = vm
        .world
        .get::<Style>(entity(&vm.world, "item"))
        .unwrap()
        .border_width;
    assert_eq!(v_border, n_border);
    assert_eq!(v_border, Fixed::from_int(6));
}

// ============================================================================
// 3. Function pointer / non-call use: gets the Value instance, and passing a
//    component row to a `fn` pointer is a compile-time error with actionable help.
// ============================================================================

dual_module!(fn_ptr_value_mod {
    use mirui::prelude::*;
    use mirui::ui::widgets::Text;

    #[component]
    pub struct Counter {
        pub value: i32,
        pub step: i32,
    }

    fn read_val(c: &Counter) -> i32 {
        c.value + c.step
    }

    #[compose(export)]
    pub fn panel() -> Entity {
        ui! {
            Column {
                View (id: "item") [ Counter { value: 10, step: 7 } ]
                Text ("init", id: "out")
            }
        }
    }

    #[system(export)]
    pub fn run(q: query!(Counter), texts: query!(mut Text)) {
        // Function pointer obtains the Value instance and works on a value.
        let fp = read_val;
        let local = Counter { value: 3, step: 4 };
        let via_ptr = fp(&local);
        // Direct call on a row uses the Row specialization.
        let mut via_row = 0;
        for c in q {
            via_row += read_val(c);
        }
        let msg = format!("{via_ptr}|{via_row}");
        for t in texts {
            let _ = t.try_set_str(&msg);
        }
    }
});

#[test]
fn fn_pointer_uses_value_instance_and_rejects_component_row_args() {
    use mircc::new_pipeline::{self, Input};
    use std::collections::BTreeMap;

    // (a) Taking a fn pointer gets the Value instance and runs identically to native.
    let module = compile_typed("fn_ptr_value", fn_ptr_value_mod::SOURCE);

    let mut native: Headless = App::headless(64, 48);
    native.with_default_widgets();
    let nroot = native.spawn_root().id();
    native.compose(nroot, fn_ptr_value_mod::panel());
    native.add_system(fn_ptr_value_mod::run::system());
    native.step();

    let mut vm: Headless = App::headless(64, 48);
    vm.with_default_widgets();
    let vroot = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    VmRuntime::mount(&mut vm.world, vroot, handle.id(), "panel", &[]).expect("mount");
    vm.add_system(handle.system("run").unwrap());
    vm.step();

    let n_text = native
        .world
        .get::<Text>(entity(&native.world, "out"))
        .unwrap()
        .resolve(None)
        .into_owned();
    let v_text = vm
        .world
        .get::<Text>(entity(&vm.world, "out"))
        .unwrap()
        .resolve(None)
        .into_owned();
    assert_eq!(v_text, n_text);
    assert_eq!(v_text, "7|17");

    // (b) Explicit `fn(&Style) -> i32` annotation: taking a fn pointer compiles
    //     on values, while passing `ctx.style()` to a `fn` pointer is rejected at
    //     compile time with an actionable help.
    let apis = new_pipeline::catalog_apis(&[]);
    let empty = BTreeMap::new();
    const STYLE_FP_ERR: &str = r#"
        use mirui::ui::Style;
        use mirui::ui::view::PaintCtx;

        fn ignore_style(_s: &Style) -> i32 {
            1
        }

        pub fn paint(ctx: &mut PaintCtx) {
            let fp: fn(&Style) -> i32 = ignore_style;
            let _ = fp(ctx.style());
        }
    "#;
    let err = new_pipeline::program(
        &Input::Virtual {
            root: STYLE_FP_ERR,
            submodules: &empty,
        },
        &apis,
    )
    .expect_err("passing ctx.style() to a fn pointer must fail")
    .to_string();
    assert!(
        err.contains("cannot pass a component row to a function pointer"),
        "{err}"
    );
    assert!(err.contains("help:"), "{err}");
    assert!(err.contains("call the helper function directly"), "{err}");

    // (c) Passing a module component query row to a `fn` pointer (both via
    //     inferred `let fp = read;` through `Compiler::compile_str` and via
    //     explicit `fn(&Counter) -> i32`) is rejected at compile time.
    const QUERY_FP_ERR_INFERRED: &str = r#"
        use mirui::prelude::*;

        #[component]
        pub struct Counter {
            pub value: i32,
        }

        fn read(c: &Counter) -> i32 {
            c.value
        }

        #[system(export)]
        pub fn bad(q: query!(Counter)) {
            let fp = read;
            for c in q {
                let _ = fp(c);
            }
        }
    "#;
    let err = Compiler::new()
        .with_new_pipeline()
        .compile_str(QUERY_FP_ERR_INFERRED)
        .expect_err("passing a query row to a fn pointer must fail")
        .to_string();
    assert!(
        err.contains("cannot pass a component row to a function pointer"),
        "{err}"
    );
    assert!(err.contains("help:"), "{err}");
    assert!(err.contains("call the helper function directly"), "{err}");

    const QUERY_FP_ERR_TYPED: &str = r#"
        use mirui::prelude::*;

        #[component]
        pub struct Counter {
            pub value: i32,
        }

        fn read(c: &Counter) -> i32 {
            c.value
        }

        #[system(export)]
        pub fn bad(q: query!(Counter)) {
            let fp: fn(&Counter) -> i32 = read;
            for c in q {
                let _ = fp(c);
            }
        }
    "#;
    let err = new_pipeline::program(
        &Input::Virtual {
            root: QUERY_FP_ERR_TYPED,
            submodules: &empty,
        },
        &apis,
    )
    .expect_err("passing a query row to a typed fn pointer must fail")
    .to_string();
    assert!(
        err.contains("cannot pass a component row to a function pointer"),
        "{err}"
    );
    assert!(err.contains("help:"), "{err}");
    assert!(err.contains("call the helper function directly"), "{err}");
}

// ============================================================================
// 4. Code-size check: a helper taking `&C` / `&Style` called ONLY with values
//    emits exactly ONE function instance in the compiled MRVM module.
// ============================================================================

#[test]
fn value_only_helper_emits_single_function_instance() {
    const SRC: &str = r#"
        use mirui::prelude::*;

        #[component]
        pub struct Counter {
            pub value: i32,
        }

        fn value_only_counter(c: &Counter) -> i32 {
            c.value + 1
        }

        fn value_only_style(_s: &Style) -> i32 {
            42
        }

        pub fn probe_counter() -> i32 {
            let c = Counter { value: 9 };
            value_only_counter(&c)
        }

        pub fn probe_style(s: &Style) -> i32 {
            value_only_style(s)
        }
    "#;

    let module = compile_typed("value_only_size", SRC);
    let view = module.view().expect("module view");
    let names: Vec<&str> = (0..view.function_count())
        .map(|i| {
            let hdr = view.get_function(i).expect("fn header");
            view.get_str(hdr.name_str_idx).expect("fn name")
        })
        .collect();

    let counter_fns: Vec<&str> = names
        .iter()
        .copied()
        .filter(|n| n.contains("value_only_counter"))
        .collect();
    let style_fns: Vec<&str> = names
        .iter()
        .copied()
        .filter(|n| n.contains("value_only_style"))
        .collect();

    assert_eq!(
        counter_fns.len(),
        1,
        "expected exactly one instance for value_only_counter, got: {names:?}"
    );
    assert_eq!(
        style_fns.len(),
        1,
        "expected exactly one instance for value_only_style, got: {names:?}"
    );
    assert!(
        !names.iter().any(|n| n.contains("__row_")),
        "value-only callers must not emit any row specialization: {names:?}"
    );
}
