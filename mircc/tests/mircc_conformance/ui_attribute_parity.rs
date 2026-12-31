use crate::support;
use mircc::Compiler;
use mirui::types::{Color, Dimension, Fixed};
use mirui::ui::layout::{FlexWrap, Padding, Position};
use mirui::ui::widgets::{Button, ParagraphStyle, Text, TextEditing};
use mirui::ui::{FontSize, Style};
use support::{Headless, entity, mount};

fn module(body: &str) -> String {
    format!("#[compose(export)]\nfn panel() {{\n    ui! {{\n{body}\n    }}\n}}\n")
}

fn style<'a>(app: &'a Headless, name: &str) -> &'a Style {
    app.world.get::<Style>(entity(&app.world, name)).unwrap()
}

#[track_caller]
fn rejected(source: &str, diagnostic: &str) {
    let Err(error) = Compiler::new().compile_str(source) else {
        panic!("accepted:\n{source}");
    };
    let error = error.to_string();
    assert!(error.contains(diagnostic), "{error}");
    // The role lowering's `(line ..)`, or the typed front end's `lib.rs:..`.
    assert!(
        error.contains("(line ") || error.contains("lib.rs:"),
        "missing position: {error}"
    );
}

#[test]
fn layout_attributes_follow_the_native_rules() {
    let app = mount(&module(
        r#"
        Column (id: "root", wrap: FlexWrap::Wrap, clip_children: true, padding: (4, 6)) {
            View (id: "border", border_color: Color::rgb(1, 2, 3))
            View (id: "wide", border_color: Color::rgb(1, 2, 3), border_width: 3)
            View (id: "placed", left: 8, shrink: 0, font_size: FontSize::pixels(18))
            View (id: "flex", top: 8, position: Position::Flex)
        }
        "#,
    ));
    let root = style(&app, "root");
    assert_eq!(root.layout.wrap, FlexWrap::Wrap);
    assert!(root.clip_children);
    assert_eq!(root.layout.padding, Padding::hv_px(4, 6));
    assert_eq!(style(&app, "border").border_width, Fixed::ONE);
    assert_eq!(style(&app, "wide").border_width, Fixed::from_int(3));
    let placed = style(&app, "placed");
    assert_eq!(placed.layout.position, Position::Absolute);
    assert_eq!(placed.layout.shrink, Fixed::ZERO);
    assert_eq!(placed.font_size, FontSize::pixels(18));
    assert_eq!(style(&app, "flex").layout.position, Position::Flex);
}

#[test]
fn presets_apply_paragraph_position_and_widget_fields() {
    let app = mount(
        r#"
        const LABEL: StylePreset<Text> = style!(max_lines: 2, left: 4, bg_color: Color::rgb(9, 9, 9));
        const KEY: StylePreset<Button> = style!(pressed_text_color: ColorToken::Primary);
        const FRAMED: StylePreset = style!(border_width: 4);

        #[compose(export)]
        fn panel() {
            ui! {
                Column {
                    Text (id: "label", "hello", style: LABEL)
                    Button (id: "key", "go", style: KEY)
                    View (id: "framed", style: FRAMED, border_color: Color::rgb(1, 2, 3))
                }
            }
        }
        "#,
    );
    assert_eq!(style(&app, "label").layout.position, Position::Absolute);
    let text = app.world.get::<Text>(entity(&app.world, "label")).unwrap();
    assert_eq!(*text.paragraph(), ParagraphStyle::new().with_max_lines(2));
    let key = app.world.get::<Button>(entity(&app.world, "key")).unwrap();
    assert!(key.pressed_text_color.is_some());
    assert_eq!(style(&app, "framed").border_width, Fixed::from_int(4));
}

#[test]
fn paragraph_overrides_merge_with_the_widget_default() {
    let app = mount(&module(
        r#"
        Column {
            Text (id: "text", "hello", max_lines: 2, line_height: 14)
            Button (id: "button", "go", max_lines: 3)
        }
        "#,
    ));
    let paragraph = |name: &str| {
        let text = app.world.get::<Text>(entity(&app.world, name)).unwrap();
        text.paragraph().clone()
    };
    assert_eq!(
        paragraph("text"),
        ParagraphStyle::new().with_max_lines(2).with_line_height(14)
    );
    assert_eq!(
        paragraph("button"),
        ParagraphStyle::label().with_max_lines(3)
    );
}

#[test]
fn capacities_reserve_bounded_buffers() {
    let app = mount(&module(
        r#"
        Column {
            Text (id: "empty", capacity: 12)
            TextInput (id: "input", capacity: 8, preedit_capacity: 5)
        }
        "#,
    ));
    let text = app.world.get::<Text>(entity(&app.world, "empty")).unwrap();
    assert_eq!(text.capacity(), Some(12));
    let editing = app
        .world
        .get::<TextEditing>(entity(&app.world, "input"))
        .unwrap();
    assert_eq!(editing.capacity(), Some(8));
    assert_eq!(editing.preedit_capacity(), 5);
}

#[test]
fn values_computed_from_parameters_are_not_dropped() {
    let app = mount(
        r#"
        const TINT: Color = Color::rgb(4, 5, 6);

        #[compose]
        fn cell(size: i32, tint: Color) {
            ui! { View (id: "cell", width: size * 2, bg_color: tint, gap: size) }
        }

        #[compose(export)]
        fn panel() {
            ui! { Column { cell(7, TINT) } }
        }
        "#,
    );
    let cell = style(&app, "cell");
    assert_eq!(cell.layout.width, Dimension::px(14));
    assert_eq!(cell.layout.row_gap, Dimension::px(7));
    assert_eq!(cell.bg_color, Some(Color::rgb(4, 5, 6).into()));
}

#[test]
fn unsupported_attributes_are_positioned_errors() {
    for (body, diagnostic) in [
        ("View (bg_color: missing)", "cannot find value `missing`"),
        ("View (padding: missing)", "cannot find value `missing`"),
        ("View (grow: true)", "Fixed: From<bool>"),
        ("View (align: missing)", "cannot find value `missing`"),
        ("View (wrap: missing)", "cannot find value `missing`"),
        ("View (width: missing)", "cannot find value `missing`"),
        ("View (gap: missing)", "cannot find value `missing`"),
        ("View (border: (missing, 1))", "cannot find value `missing`"),
        ("View (class: missing)", "cannot find value `missing`"),
        (
            "View (max_lines: 2)",
            "`max_lines` on `View` is not supported",
        ),
        (
            "Text (\"a\", normal_color: ColorToken::Primary)",
            "has no attribute `normal_color`",
        ),
        (
            "View (capacity: 4)",
            "`capacity` on `View` is not supported",
        ),
        (
            "Text (\"a\", preedit_capacity: 4)",
            "has no attribute `preedit_capacity`",
        ),
        (
            "Text (\"a\", capacity: missing)",
            "cannot find value `missing`",
        ),
        (
            "View (frame: 4, width: 4)",
            "duplicate `width` attribute (already set by `frame`)",
        ),
        (
            "View (border: (ColorToken::Primary, 1), border_width: 2)",
            "duplicate `border_width` attribute (already set by `border`)",
        ),
        ("View (gap: 1, row_gap: 2)", "duplicate `row_gap`"),
        (
            "Text (\"a\", max_lines: 1, max_lines: 2)",
            "duplicate `max_lines`",
        ),
        ("View (style: missing)", "cannot find value `missing`"),
        (
            "Button (\"a\", normal_color: ColorToken::Primary, normal_color: ColorToken::Primary)",
            "duplicate component property `normal_color`",
        ),
        (
            "Slider (value: 1, value: 2)",
            "duplicate component property `value`",
        ),
        ("Text (\"a\", other: 1)", "Text has no attribute `other`"),
        (
            "View (bogus: ${ 1 })",
            "`bogus` does not support reactive `$` binding",
        ),
    ] {
        rejected(&module(body), diagnostic);
    }
}

#[test]
fn compose_calls_and_presets_reject_what_they_cannot_apply() {
    rejected(
        "const P: StylePreset<Text> = style!(max_lines: 1);\n\
         #[compose(export)] fn panel() { ui! { View (style: P) } }",
        "StylePreset: From<StylePreset<Text>>",
    );
    for body in ["child() [ Marker ]", "child() on Tap { }"] {
        rejected(
            &format!(
                "#[compose] fn child() {{ ui! {{ View }} }}\n\
                 #[compose(export)] fn panel() {{ ui! {{ Column {{ {body} }} }} }}"
            ),
            "accept no handlers or attachments",
        );
    }
    rejected(
        "#[compose] fn Card() { ui! { View } }\n\
         #[compose(export)] fn panel() { ui! { Column { Card (width: 4) } } }",
        "no widget `Card`",
    );
}

#[test]
fn compose_parameters_accept_only_model_and_prop_roles() {
    for (parameter, diagnostic) in [
        ("value: res!(Clock)", "binding role"),
        ("value: commands!()", "binding role"),
        (
            "value: stat!(Counter)",
            "type macro `stat!` is not supported",
        ),
        ("value: model!(optional Counter)", "not supported"),
    ] {
        rejected(
            &format!("#[compose(export)] fn panel({parameter}) {{ ui! {{ View }} }}"),
            diagnostic,
        );
    }
}

#[test]
fn id_and_paragraph_are_written_once() {
    for (body, diagnostic) in [
        (r#"View (id: "a", id: "b")"#, "duplicate `id` attribute"),
        (
            r#"Text ("a", paragraph: ParagraphStyle::new(), paragraph: ParagraphStyle::label())"#,
            "duplicate `paragraph` attribute",
        ),
        (
            r#"Button ("a", paragraph: ParagraphStyle::new(), paragraph: ParagraphStyle::label())"#,
            "duplicate `paragraph` attribute",
        ),
    ] {
        rejected(&module(body), diagnostic);
    }
}

#[test]
fn text_input_style_fields_reject_what_native_builds_reject() {
    for (body, diagnostic) in [
        (
            "TextInput (lines: ${ 2 })",
            "`lines` does not support reactive `$` binding",
        ),
        (
            "TextInput (cursor_color: ${ ColorToken::Primary })",
            "`cursor_color` does not support reactive `$` binding",
        ),
        (
            "TextInput (lines: @width { 2 })",
            "`lines` does not support layout-responsive `@` binding",
        ),
        ("TextInput (lines: 256)", "out of range for `u8`"),
        ("TextInput (lines: -1)", "cannot apply unary operator `-`"),
        ("TextInput (lines: 2.0)", "expected `u8`, found `{float}`"),
        ("TextInput (cursor_color: 1.5)", "ThemedColor: From<f64>"),
    ] {
        rejected(&module(body), diagnostic);
    }
}

/// Each field in a widget's schema style field list changes the component a
/// dynamic module builds. A new entry needs a sample and a reader here.
#[test]
fn every_component_style_field_reaches_its_component() {
    use mirui::ui::widgets::TextInput;

    for widget in mirui_schema::widget::BUILTIN_WIDGETS {
        for field in widget.component_style_fields {
            let (value, read): (&str, fn(&TextInput) -> String) = match (widget.name, *field) {
                ("TextInput", "lines") => ("7", |input| input.lines.to_string()),
                ("TextInput", "max_rows") => ("5", |input| input.max_rows.to_string()),
                ("TextInput", "placeholder_color") => ("Color::rgb(1, 2, 3)", |input| {
                    format!("{:?}", input.placeholder_color)
                }),
                ("TextInput", "cursor_color") => ("Color::rgb(1, 2, 3)", |input| {
                    format!("{:?}", input.cursor_color)
                }),
                ("TextInput", "focus_border_color") => ("Color::rgb(1, 2, 3)", |input| {
                    format!("{:?}", input.focus_border_color)
                }),
                ("TextInput", "selection_color") => ("Color::rgb(4, 5, 6)", |input| {
                    format!("{:?}", input.selection_color)
                }),
                ("TextInput", "preedit_underline_color") => ("Color::rgb(7, 8, 9)", |input| {
                    format!("{:?}", input.preedit_underline_color)
                }),
                other => panic!("no dynamic module check for {other:?}"),
            };
            let app = mount(&module(&format!(
                "{} (id: \"target\", {field}: {value})",
                widget.name
            )));
            let built = app
                .world
                .get::<TextInput>(entity(&app.world, "target"))
                .unwrap();
            assert_ne!(read(built), read(&TextInput::new()), "{field}");
        }
    }

    // Explicit `None` clears the optional focus border color in dynamic modules too.
    let app = mount(&module(
        r#"TextInput (id: "target", focus_border_color: None)"#,
    ));
    let built = app
        .world
        .get::<TextInput>(entity(&app.world, "target"))
        .unwrap();
    assert_eq!(built.focus_border_color, None);
}

#[test]
fn reports_both_compose_calls_and_the_id_declaration() {
    let src = r#"use mirui::prelude::*;
#[compose(export)]
fn row() -> Entity { ui! { Text(id: "name", "A") } }
#[compose(export)]
fn nested() -> Entity { ui! { Column { row() } } }
#[preview]
fn preview() -> Entity {
    ui! { Column {
        nested()
        nested()
    } }
}"#;
    for part in [
        "duplicate widget id",
        "name",
        "lib.rs:10:9",
        "lib.rs:9:9",
        "lib.rs:3:37",
    ] {
        rejected(src, part);
    }
    Compiler::new()
        .compile_str(&src.replace("nested()\n        nested()", "nested()"))
        .unwrap();
    rejected(
        &module(r#"Column { View(id: "title") Text(id: "title", "Hello") }"#),
        "duplicate widget id",
    );
}

#[test]
fn a_second_independent_mount_traps_without_stealing_the_id() {
    use mirui::app::App;
    use mirvm::runtime::{MirvmAppExt, VmRuntime};
    let output = Compiler::new()
        .compile_str(&module(r#"Text(id: "name", "A")"#))
        .unwrap();
    let package = mirvm::ModulePackage::new(output.mrvm_bytes)
        .encode_mirx()
        .unwrap();
    let module = mirvm::Module::from_mirx(package).unwrap();
    let mut app = App::headless(240, 160);
    let root = app.spawn_root().id();
    let id = app.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut app.world, root, id, "panel", &[]).unwrap();
    let first = entity(&app.world, "name");
    let error = VmRuntime::mount(&mut app.world, root, id, "panel", &[]).unwrap_err();
    assert!(error.to_string().contains("DuplicateWidgetId"), "{error}");
    assert_eq!(entity(&app.world, "name"), first);
}
