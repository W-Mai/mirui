//! Typed `#[system]` code drawing on a `Canvas` widget through its described
//! methods: the same system compiled natively and for the VM records the
//! same operations, frame after frame.

use mircc::Compiler;
use mirui::app::App;
use mirui::ui::widgets::{Canvas, CanvasOp};
use mirvm::runtime::{MirvmAppExt, VmRuntime};

mod support;
#[path = "../../tests/support/tracking_allocator.rs"]
mod tracking_allocator;
use support::Headless;

/// The native build of [`SOURCE`].
#[mirui::module]
mod native {
    use mirui::prelude::*;
    use mirui::ui::widgets::Canvas;

    #[compose(export)]
    pub fn panel() -> Entity {
        ui! {
            Canvas (id: "stage", width: 80, height: 60)
        }
    }

    #[system(export)]
    pub fn draw(theme: res!(Theme), canvases: query!(mut Canvas)) {
        let accent = theme.resolve(ColorToken::Primary);
        for mut canvas in canvases {
            canvas.clear();
            canvas.fill_rect(0, 0, 80, 60, ColorToken::SurfaceVariant);
            canvas.fill_rounded_rect(10, 12, 12, 12, 3, accent);
            canvas.stroke_rect(2, 2, 76, 56, 4, 1, ColorToken::Outline);
            canvas.fill_circle(40, 30, 4, ColorToken::Secondary);
            canvas.stroke_circle(40, 30, 9, 2, accent);
            canvas.line(40, 30, Fixed::from_ratio(121, 2), 18, 2, accent);
            canvas.arc(40, 30, 14, 0, 270, 2, ColorToken::Primary);
        }
    }
}

/// The same for the VM.
const SOURCE: &str = r#"
    use mirui::ui::widgets::Canvas;

    #[compose(export)]
    fn panel() -> Entity {
        ui! {
            Canvas (id: "stage", width: 80, height: 60)
        }
    }

    #[system(export)]
    fn draw(theme: res!(Theme), canvases: query!(mut Canvas)) {
        let accent = theme.resolve(ColorToken::Primary);
        for mut canvas in canvases {
            canvas.clear();
            canvas.fill_rect(0, 0, 80, 60, ColorToken::SurfaceVariant);
            canvas.fill_rounded_rect(10, 12, 12, 12, 3, accent);
            canvas.stroke_rect(2, 2, 76, 56, 4, 1, ColorToken::Outline);
            canvas.fill_circle(40, 30, 4, ColorToken::Secondary);
            canvas.stroke_circle(40, 30, 9, 2, accent);
            canvas.line(40, 30, Fixed::from_ratio(121, 2), 18, 2, accent);
            canvas.arc(40, 30, 14, 0, 270, 2, ColorToken::Primary);
        }
    }
"#;

fn ops(app: &Headless) -> Vec<CanvasOp> {
    let stage = app.world.find_by_id("stage").expect("stage");
    app.world.get::<Canvas>(stage).expect("Canvas").ops.clone()
}

#[test]
fn canvas_drawing_matches_native() {
    let mut native: Headless = App::headless(80, 60);
    let root = native.spawn_root().id();
    native.compose(root, native::panel());
    native.add_system(native::draw::system());

    let out = Compiler::new()
        .compile_str(SOURCE)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = mirvm::Module::from_mrvm(out.mrvm_bytes).unwrap();
    assert!(
        module
            .view()
            .unwrap()
            .find_function("panel#spawn")
            .is_some(),
        "the typed pipeline owns `panel`"
    );
    let mut vm: Headless = App::headless(80, 60);
    let root = vm.spawn_root().id();
    let handle = vm.load_module(&module).expect("load");
    VmRuntime::mount(&mut vm.world, root, handle.id(), "panel", &[]).expect("mount");
    vm.add_system(handle.system("draw").unwrap());

    for frame in 0..3 {
        native.step();
        vm.step();
        let drawn = ops(&vm);
        assert_eq!(drawn.len(), 7, "frame {frame}");
        assert_eq!(ops(&native), drawn, "frame {frame}");
        assert_eq!(
            support::conformance::pixels(&mut native),
            support::conformance::pixels(&mut vm),
            "frame {frame} pixels"
        );
    }
}

#[test]
fn drawing_with_the_current_theme_does_not_allocate_after_warmup() {
    let out = Compiler::new().compile_str(SOURCE).unwrap();
    let module = mirvm::Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut app: Headless = App::headless(80, 60);
    let root = app.spawn_root().id();
    let handle = app.load_module(&module).unwrap();
    VmRuntime::mount(&mut app.world, root, handle.id(), "panel", &[]).unwrap();
    app.add_system(handle.system("draw").unwrap());
    for _ in 0..3 {
        app.step();
    }
    let before = ops(&app);
    let allocations = tracking_allocator::tracked_allocations(|| {
        for _ in 0..8 {
            app.step();
        }
    });
    assert_eq!(allocations, 0);
    app.edit_theme(|theme| {
        theme.set(
            mirui::prelude::ColorToken::Primary,
            mirui::prelude::Color::rgb(17, 23, 27),
        );
    });
    app.step();
    assert_ne!(ops(&app), before);
}
