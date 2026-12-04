fn compile(body: &str) -> Result<(), String> {
    let source = format!(
        "#[component]\nstruct Spin {{ speed: Fixed }}\n#[component]\nstruct Speed(Fixed);\n\
         #[compose(export)]\npub fn panel() -> Entity {{\n    ui! {{\n        {body}\n    }}\n}}\n"
    );
    mircc::Compiler::new()
        .compile_str(&source)
        .map(drop)
        .map_err(|error| error.to_string())
}

#[test]
fn component_fields_reject_float_literals_with_a_position() {
    for body in [
        "ProgressBar (value: 0.6)",
        "Slider (value: 0.5)",
        "Slider (min: 0.5, max: 2)",
        "TabBar (indicator_height: 2.0)",
        "LazyList (item_extent: 20.0)",
        "View () [ Spin { speed: 1.5 } ]",
        "View () [ Spin { speed: -1.5 } ]",
        "View () [ Speed(1.5) ]",
    ] {
        let Err(error) = compile(body) else {
            panic!("accepted {body}");
        };
        assert!(error.contains("floating-point literal"), "{body}: {error}");
        assert!(error.contains(" (line "), "{body}: {error}");
    }
}

#[test]
fn float_literals_stay_accepted_where_native_converts_them() {
    for body in [
        "ProgressBar (value: -0.5)",
        "ProgressBar (value: (0.5))",
        "View (border_radius: 1.5, grow: 1.5, scale: 1.5, rotate: 1.5)",
        "ProgressBar (value: Fixed::from_ratio(3, 5))",
    ] {
        compile(body).unwrap_or_else(|error| panic!("{body}: {error}"));
    }
}
