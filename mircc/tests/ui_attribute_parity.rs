mod support;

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
    assert_eq!(editing.capacity(), 8);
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
        ("View (bg_color: missing)", "for `bg_color`"),
        ("View (padding: missing)", "for `padding`"),
        ("View (grow: true)", "for `grow`"),
        ("View (align: missing)", "for `align`"),
        ("View (wrap: missing)", "for `wrap`"),
        ("View (width: missing)", "for `width`"),
        ("View (gap: missing)", "for `row_gap`"),
        ("View (border: (missing, 1))", "for `border_color`"),
        ("View (class: missing)", "`class:` requires constant names"),
        ("View (max_lines: 2)", "has no attribute `max_lines`"),
        (
            "Text (\"a\", normal_color: ColorToken::Primary)",
            "has no attribute `normal_color`",
        ),
        ("View (capacity: 4)", "has no attribute `capacity`"),
        (
            "Text (\"a\", preedit_capacity: 4)",
            "has no attribute `preedit_capacity`",
        ),
        (
            "Text (\"a\", capacity: missing)",
            "requires a constant integer",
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
        ("View (style: missing)", "non-preset `style:`"),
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
        "applies only to `Text`",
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
        "unknown widget `Card`",
    );
}

#[test]
fn compose_parameters_accept_only_model_and_prop_roles() {
    for (parameter, diagnostic) in [
        ("value: res!(Clock)", "binding role"),
        ("value: commands!()", "binding role"),
        ("value: stat!(Counter)", "unknown binding role `stat!`"),
        (
            "value: model!(optional Counter)",
            "not supported in dynamic modules",
        ),
    ] {
        rejected(
            &format!("#[compose(export)] fn panel({parameter}) {{ ui! {{ View }} }}"),
            diagnostic,
        );
    }
}

/// A native custom component takes these names as its own fields.
#[test]
fn extension_widgets_keep_properties_named_like_widget_style_fields() {
    use mirui_schema::extension::{ExtensionPropDesc, ExtensionSchema, ExtensionWidgetDesc};
    use mirui_schema::prop::PropValueKind;
    use mirui_schema::widget::DefaultDirection;

    const fn prop(local_id: u16, attr_name: &'static str) -> ExtensionPropDesc {
        ExtensionPropDesc {
            local_id,
            attr_name,
            value_kind: PropValueKind::U32,
            supports_reactive: false,
            supports_responsive: false,
        }
    }
    static PROPS: &[ExtensionPropDesc] = &[prop(1, "normal_color"), prop(2, "line_height")];
    static WIDGETS: &[ExtensionWidgetDesc] = &[ExtensionWidgetDesc {
        local_id: 1,
        name: "Gauge",
        primary_attr: None,
        default_direction: DefaultDirection::Row,
        greedy_viewport: false,
        props: PROPS,
        events: &[],
    }];
    static EXTENSION: ExtensionSchema = ExtensionSchema {
        enchants: &[],
        namespace: "meter",
        version: 1,
        widgets: WIDGETS,
    };

    Compiler::new()
        .with_extension(&EXTENSION)
        .compile_str(&module("Gauge (normal_color: 1, line_height: 2)"))
        .unwrap();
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
        (
            "TextInput (lines: 256)",
            "`lines` requires an integer from 0 to 255",
        ),
        (
            "TextInput (lines: -1)",
            "`lines` requires an integer from 0 to 255",
        ),
        ("TextInput (lines: 2.0)", "floating-point literal"),
        ("TextInput (cursor_color: 1.5)", "floating-point literal"),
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
                ("TextInput", "placeholder_color") => ("Color::rgb(1, 2, 3)", |input| {
                    format!("{:?}", input.placeholder_color)
                }),
                ("TextInput", "cursor_color") => ("Color::rgb(1, 2, 3)", |input| {
                    format!("{:?}", input.cursor_color)
                }),
                ("TextInput", "focus_border_color") => ("Color::rgb(1, 2, 3)", |input| {
                    format!("{:?}", input.focus_border_color)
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
}
