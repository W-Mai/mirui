//! Paint functions compiled by the typed pipeline draw what the same
//! functions draw natively: fills, borders, lines, filled and stroked paths
//! (constant and local dash patterns), a border of the painted entity's
//! style read through `ctx.style()` and a name bound to it, a clip path whose body draws through
//! the scope's own context, and an explicitly clipped draw. Once warm, a
//! frame of a typed paint allocates nothing, as the native one does not:
//! a path of a constant is kept with the constant.

mod support;
#[path = "../../tests/support/tracking_allocator.rs"]
mod tracking_allocator;

use std::cell::Cell;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::prelude::*;
use mirui::ui::view::PaintCtx;
use mirvm::runtime::{FnId, MirvmAppExt, ModuleId, VmRuntime};
use mirvm::{Val, VmError};
use support::Headless;
use support::conformance::{compile_with, pixels};

macro_rules! paint_fns {
    ($($source:tt)*) => {
        #[allow(dead_code, unused_imports)]
        mod native {
            $($source)*

            pub const SOURCE: &str = stringify!($($source)*);
        }
    };
}

paint_fns! {
    use mirui::render::command::{DrawCommand, LineCap, LineJoin, Paint};
    use mirui::render::path::{Path, PathCmd};
    use mirui::render::raster::FillRule;
    use mirui::types::{Color, Fixed, Point, Rect};
    use mirui::ui::view::PaintCtx;

    const TRIANGLE: &[PathCmd] = &[
        PathCmd::MoveTo(Point { x: Fixed::from_int(3), y: Fixed::from_int(3) }),
        PathCmd::LineTo(Point { x: Fixed::from_int(29), y: Fixed::from_int(5) }),
        PathCmd::LineTo(Point { x: Fixed::from_int(14), y: Fixed::from_int(28) }),
        PathCmd::Close,
    ];

    const DASH: &[Fixed] = &[Fixed::from_int(4), Fixed::from_int(2)];

    pub fn shapes(ctx: &mut PaintCtx) {
        let area = ctx.rect();
        let transform = ctx.transform();
        ctx.draw(&DrawCommand::Fill {
            area,
            transform,
            quad: None,
            color: Color::rgb(200, 30, 40),
            radius: Fixed::from_int(4),
            opa: 255,
        });
        ctx.draw(&DrawCommand::Border {
            area,
            transform,
            quad: None,
            color: Color::rgb(10, 20, 220),
            width: Fixed::from_int(2),
            radius: Fixed::from_int(4),
            opa: 200,
        });
        ctx.draw(&DrawCommand::Line {
            p1: Point { x: Fixed::from_int(2), y: Fixed::from_int(30) },
            p2: Point { x: Fixed::from_int(30), y: Fixed::from_int(2) },
            transform,
            color: Color::rgb(250, 250, 250),
            width: Fixed::from_int(2),
            opa: 255,
        });
    }

    pub fn paths(ctx: &mut PaintCtx) {
        let path = Path::from_static(TRIANGLE);
        let transform = ctx.transform();
        let fill = Paint::Color(Color::rgb(0, 160, 60).into());
        ctx.draw(&DrawCommand::FillPath {
            path: &path,
            transform,
            paint: &fill,
            opa: 255,
            fill_rule: FillRule::NonZero,
        });
        let stroke = Paint::Color(Color::rgb(250, 200, 0).into());
        ctx.draw(&DrawCommand::StrokePath {
            path: &path,
            transform,
            paint: &stroke,
            width: Fixed::from_int(2),
            opa: 255,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            miter_limit: Fixed::from_int(4),
            dash: DASH,
        });
        let dash = [Fixed::from_int(1), Fixed::from_int(3), Fixed::from_int(2)];
        let thin = Paint::Color(Color::rgb(20, 20, 20).into());
        ctx.draw(&DrawCommand::StrokePath {
            path: &path,
            transform,
            paint: &thin,
            width: Fixed::from_int(1),
            opa: 255,
            line_cap: LineCap::Butt,
            line_join: LineJoin::Miter,
            miter_limit: Fixed::from_int(4),
            dash: &dash,
        });
    }

    pub fn styled(ctx: &mut PaintCtx) {
        let width = ctx.style().border_width;
        let style = ctx.style();
        let radius = style.border_radius;
        let clip = style.clip_children;
        ctx.draw(&DrawCommand::Border {
            area: ctx.rect(),
            transform: ctx.transform(),
            quad: None,
            color: if clip { Color::rgb(0, 0, 0) } else { Color::rgb(0, 120, 255) },
            width: width * Fixed::from_int(2),
            radius,
            opa: 255,
        });
    }

    pub fn clipped(ctx: &mut PaintCtx) {
        let path = Path::from_static(TRIANGLE);
        let area = ctx.rect();
        let color = Color::rgb(90, 0, 200);
        ctx.with_clip_path(&path, ctx.transform(), FillRule::EvenOdd, |inner| {
            inner.draw(&DrawCommand::Fill {
                area,
                transform: inner.transform(),
                quad: None,
                color,
                radius: Fixed::ZERO,
                opa: 255,
            });
        });
        ctx.draw_clipped(
            &DrawCommand::Line {
                p1: Point { x: Fixed::from_int(0), y: Fixed::from_int(16) },
                p2: Point { x: Fixed::from_int(32), y: Fixed::from_int(16) },
                transform: ctx.transform(),
                color: Color::rgb(0, 0, 0),
                width: Fixed::from_int(3),
                opa: 255,
            },
            Rect {
                x: Fixed::from_int(8),
                y: Fixed::ZERO,
                w: Fixed::from_int(16),
                h: Fixed::from_int(32),
            },
        );
    }
}

#[mirui::component]
struct Probe;

/// A native paint function.
type NativePaint = fn(&mut PaintCtx<'_>);

/// What the probe's paint runs.
#[derive(Clone, Copy)]
enum Painter {
    Native(NativePaint),
    Vm(ModuleId, FnId),
}

thread_local! {
    static PAINTER: Cell<Option<Painter>> = const { Cell::new(None) };
    static FAILED: Cell<Option<VmError>> = const { Cell::new(None) };
    /// The allocations of the last paint call.
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

fn render(world: &World, entity: Entity, paint: &mut PaintCtx<'_>) {
    let mut failed = None;
    let allocations = tracking_allocator::tracked_allocations(|| match PAINTER.with(Cell::get) {
        Some(Painter::Native(f)) => f(paint),
        Some(Painter::Vm(module, func)) => {
            let mut out = [Val::UNIT];
            failed = VmRuntime::call_paint(world, module, func, entity, paint, &[], &mut out).err();
        }
        None => {}
    });
    ALLOCATIONS.with(|a| a.set(allocations));
    if failed.is_some() {
        FAILED.with(|f| f.set(failed));
    }
}

#[mirui::compose]
fn scene() {
    ui! {
        View (width: 48, height: 48) {
            View (width: 32, height: 32, border_width: 3, border_radius: 9) [ Probe ]
        }
    };
}

fn app() -> Headless {
    let mut app: Headless = App::headless(48, 48);
    app.with_default_widgets()
        .with_widget(mirui::__macro_support::assemble_view::<Probe>(
            mirui::__macro_support::ViewDescriptor {
                name: "Probe",
                paint: Some((70, render)),
                attach: None,
                input: None,
                observation: None,
                query_dependencies: &[],
                systems: &[],
                invalidation: mirui::ui::ViewInvalidation::Visual,
            },
        ));
    let root = app.spawn_root().id();
    app.compose(root, scene());
    app
}

/// The pixels `painter` draws, and the allocations its last paint call
/// made.
fn draw(painter: Painter, app: &mut Headless) -> (Vec<u8>, usize) {
    PAINTER.with(|p| p.set(Some(painter)));
    let out = pixels(app);
    PAINTER.with(|p| p.set(None));
    if let Some(error) = FAILED.with(Cell::take) {
        panic!("paint call failed: {error:?}");
    }
    (out, ALLOCATIONS.with(Cell::get))
}

#[test]
fn typed_paint_functions_draw_as_native_ones_do() {
    let module = compile_with(&Compiler::new().with_new_pipeline(), native::SOURCE)
        .unwrap_or_else(|error| panic!("{error}"));
    let view = module.view().expect("a module");
    let mut vm = app();
    let id = vm.load_module(&module).expect("load").id();
    let blank = pixels(&mut app());
    let cases: [(&str, NativePaint); 4] = [
        ("shapes", native::shapes),
        ("paths", native::paths),
        ("styled", native::styled),
        ("clipped", native::clipped),
    ];
    for (name, native) in cases {
        let func = FnId(view.find_function(name).expect("compiled"));
        let mut reference = app();
        let (expected, _) = draw(Painter::Native(native), &mut reference);
        assert_ne!(expected, blank, "{name} draws something");
        let (got, _) = draw(Painter::Vm(id, func), &mut vm);
        assert!(
            got == expected,
            "{name}: the typed paint differs from the native one"
        );
        // Warm: a constant dash pattern was kept on its first draw.
        let (_, native_allocations) = draw(Painter::Native(native), &mut reference);
        let (_, vm_allocations) = draw(Painter::Vm(id, func), &mut vm);
        eprintln!("{name}: {vm_allocations} allocations per frame, native {native_allocations}");
        assert_eq!(
            (vm_allocations, native_allocations),
            (0, 0),
            "{name}: allocations per frame (typed, native)"
        );
    }
}

#[test]
fn undescribed_paint_items_are_refused_with_their_help() {
    use mirui::render::command::UNDESCRIBED as COMMANDS;
    use mirui::ui::view::PAINT_UNDESCRIBED as METHODS;
    // The compiler's list is the framework's.
    for (ty, list) in [("DrawCommand", COMMANDS), ("PaintCtx", METHODS)] {
        for (item, help) in list {
            assert_eq!(
                miril::undescribed::help("mirui", ty, item),
                Some(*help),
                "{ty}::{item}"
            );
        }
    }
    assert_eq!(
        miril::undescribed::ITEMS.len(),
        COMMANDS.len() + METHODS.len()
    );
    let uses = [
        (
            "let _ = ctx.poll_draw(&DrawCommand::PopClip);",
            METHODS[0].1,
        ),
        ("ctx.draw(&DrawCommand::Blit { opa: 255 });", COMMANDS[2].1),
        (
            "ctx.draw(&DrawCommand::GlyphRun { opa: 255 });",
            COMMANDS[0].1,
        ),
        // A `&Style` parameter called with a `&Style` value (not a row) has no fields.
        (
            "let _ = ctx.rect(); } \
             pub fn check(s: &mirui::ui::Style) -> mirui::types::Fixed { width(s) } \
             fn width(style: &mirui::ui::Style) -> mirui::types::Fixed { style.border_width",
            "`ctx.style().border_width`",
        ),
    ];
    for (body, help) in uses {
        let source = format!(
            "use mirui::render::command::DrawCommand;\n\
             use mirui::ui::view::PaintCtx;\n\
             pub fn paint(ctx: &mut PaintCtx) {{ {body} }}"
        );
        let error = compile_with(&Compiler::new().with_new_pipeline(), &source)
            .err()
            .unwrap_or_else(|| panic!("{body} compiled"))
            .to_string();
        assert!(error.contains(help), "{body}: {error}");
    }
}
