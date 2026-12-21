//! Author declarations on a widget take precedence over its classes.

use crate::support;
use mirui::app::App;
use mirui::types::{Color, Dimension, Fixed};
use mirui::ui::Style;
use mirui::ui::theme::ThemedColor;
use mirui::ui::widgets::WidgetTransform;
use mirvm::runtime::MirvmAppExt;
use support::entity;

const SOURCE: &str = r#"
    const CARD: StylePreset = style!(height: 20, translate_x: 3);

    #[install(export)]
    fn setup(app: &mut Setup<'_>) {
        app.with_style_sheet(StyleSheet::new().class("c", style!(
            bg_color: Color::rgb(0, 255, 0),
            width: 99,
            height: 99,
            translate_x: 99,
            grow: 5,
        )));
    }

    #[compose(export)]
    pub fn panel() {
        let on = Signal::new(false);
        ui! {
            Column () {
                View (id: "static", class: "c", style: CARD, bg_color: Color::rgb(255, 0, 0), width: 10)
                View (id: "dynamic", class: ${ if on.get() { "c" } else { "c" } }, style: CARD,
                    bg_color: Color::rgb(255, 0, 0), width: 10)
                View (id: "bound", class: "c", style: CARD,
                    bg_color: ${ if on.get() { Color::rgb(0, 0, 0) } else { Color::rgb(255, 0, 0) } },
                    width: 10)
            }
        }
    }
"#;

#[test]
fn classes_fill_only_the_fields_a_widget_leaves_open() {
    let out = mircc::Compiler::new().compile_str(SOURCE).unwrap();
    let module = mirvm::Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut app = App::headless(240, 160);
    let handle = app.load_module(&module).unwrap();
    app.install_module(&handle).unwrap();
    let root = app.spawn_root().id();
    app.compose(root, handle.mount("panel"));
    app.step();
    app.step();

    for name in ["static", "dynamic", "bound"] {
        let widget = entity(&app.world, name);
        let style = app.world.get::<Style>(widget).unwrap();
        assert_eq!(
            style.bg_color,
            Some(ThemedColor::Raw(Color::rgb(255, 0, 0))),
            "{name}"
        );
        assert_eq!(style.layout.width, Dimension::px(10), "{name}");
        assert_eq!(style.layout.height, Dimension::px(20), "{name}");
        assert_eq!(style.layout.grow, Fixed::from_int(5), "{name}");
        let transform = app
            .world
            .get::<WidgetTransform>(widget)
            .expect("preset transform");
        assert_eq!(transform.0.tx, Fixed::from_int(3), "{name}");
    }
}
