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
    for call in [
        "child ($ 1, $ 2)",
        "child (width, width)",
        "child (width + 1, 1)",
        "child (1, width)",
    ] {
        sources.push(format!(
            "#[compose]\nfn child(a: prop!(i32), b: i32) {{ ui! {{ View (width: b) }} }}\n\
             #[compose(export)]\npub fn panel(width: prop!(i32)) {{ ui! {{ Column () {{ {call} }} }} }}\n"
        ));
    }
    sources.push(panel("    ui! { Column () { imported ($ 1) } }"));
    sources.push(format!(
        "ui!(compose Card {{ @@body }});\n{}",
        panel("    ui! { Card () }")
    ));
    sources.push("ui!(compose Card(level: u8) { @@body });\n".into());
    sources.push("ui!(compose Card {});\n".into());
    sources.push("ui!(compose Card);\n".into());

    for widget in [
        "TextInput (text: \"a\")",
        "TextInput (value: \"a\")",
        "TextInput (text: ${ \"a\" })",
        "TextInput () [ TextEditing::new(3) ]",
        "TextInput () [ TextEditing::default().with_capacity(4) ]",
        "TextInput () on TextEditing::Changed(|ev| { let text = ev.text(); })",
        "TextInput () on TextEditing::Submitted { let text = event.text(); }",
    ] {
        sources.push(panel(&format!("    ui! {{ {widget} }}")));
    }
    let document = |new: &str, method: &str| {
        format!(
            "#[model(export)]\npub struct Notes {{ pub doc: model!(owned TextDocument), pub count: i32 }}\n\
             #[model]\nimpl Notes {{\n    pub fn new() -> Self {{ {new} }}\n    {method}\n}}\n{}",
            panel("    ui! { View () }")
        )
    };
    let empty = "Self { doc: TextDocument::new().into(), count: 0 }";
    sources.push(document("Self { doc: 1, count: 0 }", ""));
    sources.push(document(
        "let mut doc = TextDocument::new(); doc.set_capacity(2).unwrap(); doc.set_text(\"long\").unwrap(); Self { doc: doc.into(), count: 0 }",
        "",
    ));
    sources.push(document(
        "let mut doc = TextDocument::new(); doc.replace(0..0, \"a\").unwrap(); Self { doc: doc.into(), count: 0 }",
        "",
    ));
    sources.push(document(
        empty,
        "pub fn peek(&self) { self.doc.set_text(\"a\"); }",
    ));
    sources.push(document(
        empty,
        "pub fn swap(&mut self) { self.doc = self.doc(); }",
    ));
    sources.push(document(empty, "pub fn count(&self) { self.doc.chars(); }"));

    let model_new = |body: &str| {
        format!(
            "#[model(export)]\npub struct Counter {{ pub count: i32 }}\n\
             #[model]\nimpl Counter {{\n    pub fn new() -> Self {{ {body} }}\n}}\n{}",
            panel("    ui! { View () }")
        )
    };
    for body in [
        "let mut start = 1; start += 1; Self { count: 0 }",
        "log(1); Self { count: 0 }",
        "if true { return Self { count: 1 }; } Self { count: 0 }",
        "return Self { count: 1 };",
        "Self::default()",
        "Self { count: 1, ..Default::default() }",
    ] {
        sources.push(model_new(body));
    }

    for item in [
        "#[system] fn bad(q: query!(Nope)) {}",
        "#[system] fn bad(r: res!(Nope)) {}",
    ] {
        sources.push(format!("{item}\n{}", panel("    ui! { View () }")));
    }

    for item in [
        "#[compose] pub struct S;",
        "#[compose] pub mod m {}",
        "#[system] pub struct S;",
        "#[timer(every = 16)] impl Host {}",
        "#[model] fn helper() {}",
        "#[component] fn helper() {}",
    ] {
        sources.push(format!("{item}\n{}", panel("    ui! { View () }")));
    }

    for body in [
        "ui! { View(width: 1.5) }",
        "ui! { View(height: ${ 1.5 }) }",
        "ui! { View(left: 1.5) }",
        "ui! { Column(gap: 1.5) }",
        "ui! { View(font_size: 12.5) }",
        "ui! { View(frame: (1.5, 2)) }",
        "ui! { View(opacity: 0.5) }",
    ] {
        sources.push(panel(&format!("    {body}")));
    }
    sources.push(format!(
        "const S: Style = style! {{ width: 1.5 }};\n{}",
        panel("    ui! { View(style: S) }")
    ));

    for item in ["fn a<T>(x: T) {}", "#[model] pub struct M<T> { pub a: T }"] {
        let source = format!("{item}\n{}", panel("    ui! { View () }"));
        let error = mircc::Compiler::new().compile_str(&source).err().unwrap();
        assert!(error.to_string().contains("module.rs:1:"), "{error}");
    }

    for body in [
        "ui! { View() on Toggled {} }",
        "ui! { Slider() on Toggled {} }",
        "ui! { Switch() on ValueChanged {} }",
        "ui! { Text(\"a\") on Toggled {} }",
        "ui! { View() on CreateCell {} }",
        "ui! { View() on Checkbox::ValueChanged {} }",
        "ui! { View() on Scroll::ScrollChanged {} }",
    ] {
        sources.push(panel(&format!("    {body}")));
    }

    for body in [
        "ui! { View(id: ${ \"a\" }) }",
        "ui! { View(style: @width { Style::default() }) }",
        "ui! { View(class: @width { \"a\" }) }",
        "ui! { Column(gap: @width { 1 }) }",
        "ui! { Text(\"a\", capacity: @width { 8 }) }",
        "ui! { View(capacity: 8) }",
        "ui! { Slider(capacity: 8) }",
    ] {
        sources.push(panel(&format!("    {body}")));
    }

    let query = |body: &str| {
        format!(
            "#[system] fn bad(q: query!(Entity, mut Style), e: res!(FocusState)) {{ {body} }}\n{}",
            panel("    ui! { View () }")
        )
    };
    for body in [
        "if let Some(entity) = e.focused { if let Some(_) = q.get_mut(entity) {} }",
        "for _ in q.iter() {}",
        "for _ in q.iter_mut() {}",
        "for _ in &q {}",
        "for _ in &mut q {}",
        "let _n = q.len();",
        "let _empty = q.is_empty();",
    ] {
        sources.push(query(body));
    }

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
