//! Spellings the native macros do not accept are rejected with a position.

fn panel(body: &str) -> String {
    format!("#[compose(export)]\npub fn panel() {{\n{body}\n}}\n")
}

#[test]
fn dynamic_only_spellings_report_their_position() {
    let widgets = [
        "Switch (checked: true)",
        "Image (src: \"a\", composite_mode: CompositeMode::SourceOver)",
        "Icon (src: \"a\")",
        "LazyList (items: 1_u32, item_extent: 10, extent: 1)",
        "Icon (path: ICON_STAR, color: ${ ColorToken::Primary })",
        "View (bg: Color::rgb(0, 0, 0))",
        "View (background: Color::rgb(0, 0, 0))",
        "View (color: Color::rgb(0, 0, 0))",
        "View (radius: 1)",
        "View (w: 1)",
        "View (h: 1)",
        "View (pad: 1)",
        "Text (\"a\", font_family: FontToken::Body)",
        "View (align_items: AlignItems::Start)",
        "View (justify_content: JustifyContent::End)",
        "View (width: Dimension::AUTO)",
        "View (bg_color: Color::hex(0))",
        "View (width: Fixed::ONE.sin_deg())",
        "View (width: res!(Theme))",
        "View () [ DropShadow { offset_x: Fixed::ONE } ]",
        "Button () on DoubleTap { }",
        "Button () on Quitting { }",
        "TextInput () on TextChanged { }",
        "TextInput () on Changed { }",
        "Button () on Tap { Theme::set(\"light\"); }",
    ];
    let mut sources: Vec<String> = widgets
        .iter()
        .map(|widget| panel(&format!("    ui! {{ {widget} }}")))
        .collect();
    sources.push(panel(
        "    let theme = res!(Theme);\n    ui! { Text (\"a\") }",
    ));
    sources.push("#[compose(inline)]\npub fn panel() {\n    ui! { View () }\n}\n".into());
    sources.push("#[system]\nfn tick(amount: i32) {}\n".into());
    sources.push("#[timer(every = 1)]\nfn tick(amount: i32) {}\n".into());
    sources.push(
        "#[event]\nfn tap(state: model!(mut State)) {}\n#[model]\nstruct State { a: i32 }\n".into(),
    );
    sources.push(
        "#[event]\nfn tap(commands: commands!()) { commands.set_palette(\"light\"); }\n\
         #[compose(export)]\npub fn panel() { ui! { Button () on Tap(tap::callback()) } }\n"
            .into(),
    );

    for widget in [
        "Column () { card () { Text (\"a\") } }",
        "Column () { @@header { Text (\"a\") } }",
        "Column () { @header { Text (\"a\") } }",
    ] {
        sources.push(format!(
            "#[compose]\nfn card() {{ ui! {{ View () }} }}\n{}",
            panel(&format!("    ui! {{ {widget} }}"))
        ));
    }

    for source in [
        "fn read(q: query!(Style)) {}",
        "fn write(c: commands!()) {}",
        "fn read(dt: res!(DeltaTimeMs)) {}",
        "fn read(e: entity!()) {}",
        "fn read(e: Entity) { let value = com!(e, Style); }",
        "#[compose(export)]\npub fn panel(e: prop!(Entity)) {\n    ui! { View (width: ${ if com!(e.get(), Style).is_some() { 1 } else { 2 } }) }\n}",
    ] {
        sources.push(source.into());
    }

    let register = |name: &str| {
        format!(
            "#[install(export)]\npub fn setup(app: &mut Setup<'_>) {{ app.with_widget(ui!(compose {name})); }}\n"
        )
    };
    let card = format!(
        "ui!(compose Card(title: prop!(String), pad: i32) {{ View () {{ @@body }} }});\n{}",
        register("Card")
    );
    for widget in [
        "Card () { @missing { } }",
        "Card () { View () { @body { } } }",
        "Card () { @@extra }",
        "Card () { if ${ true } { @body { } } }",
        "Card (subtitle: \"x\")",
        "Card (pad: ${ 1 })",
        "Card (title: 3)",
        "Card (pad: \"wide\")",
    ] {
        sources.push(format!(
            "{card}{}",
            panel(&format!("    ui! {{ {widget} }}"))
        ));
    }
    for template in [
        "Text (title)",
        "View (width: title)",
        "View () { @@a @@a }",
        "View () { if ${ true } { @@a } }",
        "View () { walk 0..2 with i { @@a } }",
        "Card ()",
    ] {
        sources.push(
            format!(
                "ui!(compose Card(title: prop!(i32)) {{ {template} }});\n{}",
                register("Card")
            ) + &panel("    ui! { Card () }"),
        );
    }
    sources.push(format!(
        "ui!(compose Card {{ @@body }});\n{}",
        panel("    ui! { Card () }")
    ));
    sources.push("ui!(compose Card(level: u8) { @@body });\n".into());
    sources.push("ui!(compose Card {});\n".into());
    sources.push("ui!(compose Card);\n".into());

    let mut failures = Vec::new();
    for source in &sources {
        match mircc::Compiler::new().compile_str(source) {
            Ok(_) => failures.push(format!("accepted:\n{source}")),
            Err(error) if !error.to_string().contains("(line ") => {
                failures.push(format!("no position: {error}\n{source}"));
            }
            Err(error) => println!("{error}"),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
