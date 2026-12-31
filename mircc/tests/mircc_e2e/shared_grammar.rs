//! Declarations the native attribute macros reject are rejected by `mircc` with
//! the same diagnostic and a source position.

fn rejects(cases: &[(&str, &str)]) {
    for (source, expected) in cases {
        let Err(error) = mircc::Compiler::new().compile_str(source) else {
            panic!("accepted:\n{source}");
        };
        let error = error.to_string();
        assert!(error.contains(expected), "{source}\n{error}");
        assert!(
            error.contains("(line ") || error.contains("lib.rs:"),
            "{source}\n{error}"
        );
    }
}

#[test]
fn system_declarations() {
    rejects(&[
        (
            "#[system]\nfn tick() -> u32 { 0 }",
            "systems return `()` implicitly",
        ),
        (
            "#[system(order = Later)]\nfn tick() {}",
            "unknown SystemSlot; expected",
        ),
        (
            "#[system(expect = [])]\nfn tick() {}",
            "`expect` cannot be empty",
        ),
        (
            "#[system]\nfn tick(a: commands!(), b: commands!()) {}",
            "`#[system]` accepts at most one `commands!()` parameter",
        ),
        (
            "#[system]\nfn tick(e: entity!()) {}",
            "binding role `entity!` is not available in `#[system]`",
        ),
        (
            "#[system]\nfn tick(mut c: commands!()) {}",
            "system binding parameters must use a plain identifier",
        ),
    ]);
}

#[test]
fn timer_declarations() {
    rejects(&[
        ("#[timer]\nfn tick() {}", "requires exactly one schedule"),
        (
            "#[timer(every = 1, after = 2)]\nfn tick() {}",
            "timer schedule forms are mutually exclusive",
        ),
        (
            "#[timer(period = 1)]\nfn tick() {}",
            "unknown timer schedule; expected",
        ),
        (
            "#[timer(repeat = (1))]\nfn tick() {}",
            "`repeat` expects `(count, period)`",
        ),
        (
            "#[timer(every = 1)]\nfn tick() -> u32 { 0 }",
            "timers return `()` implicitly",
        ),
        (
            "#[timer(every = 1)]\nfn tick(a: entity!(), b: entity!()) {}",
            "`#[timer]` accepts at most one `entity!()` parameter",
        ),
        (
            "#[timer(every = 1)]\nfn tick(c: commands!(Mark)) {}",
            "timer capability roles do not accept arguments",
        ),
    ]);
}

#[test]
fn animate_declarations() {
    rejects(&[
        (
            "#[animate]\nfn pulse() {}",
            "requires `component = MotionComponentName`",
        ),
        (
            "#[animate(curve = Pulse)]\nfn pulse() {}",
            "unknown `#[animate]` argument; expected `component`",
        ),
        (
            "#[animate(component = Pulse)]\nfn pulse() -> u32 { 0 }",
            "animations return `()` implicitly",
        ),
        (
            "#[animate(component = Pulse)]\nfn pulse(a: motion!(), b: motion!()) {}",
            "motion!()",
        ),
        (
            "#[animate(component = Pulse)]\nfn pulse(p: component!(mut Pulse)) {}",
            "generated motion component",
        ),
    ]);
}

#[test]
fn event_declarations() {
    rejects(&[
        (
            "#[event(export)]\nfn tap() {}",
            "`#[event]` does not take arguments",
        ),
        (
            "#[event]\nfn tap(mut value: i32) {}",
            "event parameters use plain identifiers",
        ),
        (
            "#[event]\nfn tap(a: i32, a: i32) {}",
            "duplicate event parameter",
        ),
        (
            "#[event]\nfn tap(a: entity!(), b: entity!()) {}",
            "event callbacks accept at most one `entity!` parameter",
        ),
        ("#[event]\nfn tap(m: motion!()) {}", "motion!"),
    ]);
}

#[test]
fn install_declarations() {
    rejects(&[
        (
            "#[install(once)]\nfn boot(setup: &mut Setup<'_>) {}",
            "expected bare `export`",
        ),
        ("#[install]\nfn boot() {}", "expected a Setup parameter"),
        (
            "#[install]\nfn boot(setup: &mut Setup<'_>, c: commands!()) {}",
            "installer captures must be values or Model bindings",
        ),
    ]);
}

#[test]
fn compose_declarations() {
    rejects(&[
        (
            "#[compose(once)]\nfn panel() {}",
            "`#[compose]` only accepts `export`",
        ),
        (
            "#[compose]\nfn panel(cx: i32) {}",
            "cannot have a parameter named `cx`",
        ),
        ("#[compose]\nfn panel(c: commands!()) {}", "commands!"),
        (
            "#[compose]\nfn panel(ref title: prop!(i32)) {}",
            "Prop parameters must use an identifier",
        ),
        (
            "#[compose]\nfn panel(mut state: model!(State)) {}",
            "Compose Model parameters must use a plain identifier",
        ),
    ]);
}

#[test]
fn model_declarations() {
    rejects(&[
        (
            "#[model(cache)]\nstruct State { value: i32 }",
            "expected change, watch, persistence, export, singleton, or inspect",
        ),
        (
            "#[model]\nstruct State { #[observe(always)] value: i32 }",
            "#[observe] does not take arguments",
        ),
        (
            "#[model]\nstruct State { #[persist] value: i32 }",
            "#[persist] requires #[model(persistence)]",
        ),
        (
            "#[model]\nstruct State { #[export(rename)] value: i32 }",
            "only supports `#[export(skip)]`",
        ),
        (
            "#[model]\nstruct State { child: model!(Child) }",
            "expected `owned`",
        ),
        (
            "#[model(export)]\nimpl State {}",
            "model impl takes no options",
        ),
        (
            "struct State;\n#[model]\nimpl State { #[observe] fn total(&mut self) -> i32 { 0 } }",
            "observed methods require &self, no arguments, and no generics",
        ),
        (
            "struct State;\n#[model]\nimpl State { fn name(&self) -> &str { \"\" } }",
            "model methods cannot return references",
        ),
    ]);
}

#[test]
fn component_declarations() {
    rejects(&[(
        "#[component(sparse)]\nstruct Spin { speed: i32 }",
        "unknown component option",
    )]);
}

#[test]
fn ui_attribute_rules() {
    let module = |widget: &str| {
        format!("#[compose(export)]\nfn panel(n: prop!(i32)) {{ ui! {{ {widget} }} }}")
    };
    for (widget, expected) in [
        (
            "View (border: $ n)",
            "`border` does not support reactive `$` binding; bind `border_color` and `border_width` separately",
        ),
        (
            "View (width: 4, frame: 4)",
            "duplicate `width` or `height` attribute (conflicts with `frame`)",
        ),
        (
            "View (border: 4)",
            "`border` must be a two-element tuple: (color, width)",
        ),
        (
            "Text (\"a\", capacity: $ n)",
            "`capacity` must be a compile-time constant",
        ),
        (
            "Text (\"a\", \"b\")",
            "Text accepts only one positional argument",
        ),
        (
            "View (animate: $ n)",
            "expected a single static `animate` declaration",
        ),
    ] {
        rejects(&[(&module(widget), expected)]);
    }
}
