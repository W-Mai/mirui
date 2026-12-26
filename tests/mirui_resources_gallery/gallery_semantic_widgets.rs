use std::fs;
use std::path::Path;

fn visit_rust_sources(path: &Path, visit: &mut impl FnMut(&Path)) {
    for entry in fs::read_dir(path).expect("source directory") {
        let path = entry.expect("source entry").path();
        if path.is_dir() {
            visit_rust_sources(&path, visit);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            visit(&path);
        }
    }
}

fn container_text_attributes(source: &str) -> Vec<&'static str> {
    let mut violations = Vec::new();
    for widget in ["View", "Row", "Column"] {
        let mut offset = 0usize;
        while let Some(relative) = source[offset..].find(widget) {
            let index = offset + relative;
            let after = index + widget.len();
            offset = after;
            let is_ident = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
            if index > 0 && is_ident(source.as_bytes()[index - 1]) {
                continue;
            }
            if source
                .as_bytes()
                .get(after)
                .is_some_and(|byte| is_ident(*byte))
            {
                continue;
            }
            let rest = &source[after..];
            let Some(header) = rest.trim_start().strip_prefix('(') else {
                continue;
            };
            let mut depth = 1usize;
            let mut end = None;
            for (index, byte) in header.bytes().enumerate() {
                match byte {
                    b'(' => depth += 1,
                    b')' => {
                        depth -= 1;
                        if depth == 0 {
                            end = Some(index);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if end.is_some_and(|end| header[..end].contains("text:")) {
                violations.push(widget);
            }
        }
    }
    violations
}

#[test]
fn gallery_containers_do_not_carry_text_attributes() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut violations = Vec::new();

    for directory in [
        root.join("src/gallery/demos"),
        root.join("gallery/examples"),
    ] {
        visit_rust_sources(&directory, &mut |path| {
            let source = fs::read_to_string(path).expect("gallery demo source");
            for widget in container_text_attributes(&source) {
                violations.push(format!("{}: {widget}", path.display()));
            }
        });
    }

    assert!(
        violations.is_empty(),
        "container text must use a Text child:\n{}",
        violations.join("\n")
    );
}

#[test]
fn public_documentation_uses_semantic_text_widgets() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut paths = vec![root.join("README.md")];
    paths.extend(
        fs::read_dir(root.join("docs"))
            .expect("docs directory")
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                (path.extension().is_some_and(|extension| extension == "md")).then_some(path)
            }),
    );
    let mut violations = Vec::new();
    for path in paths {
        let source = fs::read_to_string(&path).expect("public documentation");
        for widget in container_text_attributes(&source) {
            violations.push(format!("{}: {widget}", path.display()));
        }
    }
    assert!(
        violations.is_empty(),
        "public examples must use semantic Text children:\n{}",
        violations.join("\n")
    );
}

#[test]
fn semantic_guard_detects_container_text() {
    assert_eq!(
        container_text_attributes("ui! { View (height: 20, text: \"bad\") }"),
        ["View"]
    );
    assert!(container_text_attributes("ui! { View (height: 20) { Text (\"ok\") } }").is_empty());
}

#[test]
fn themed_gallery_surfaces_do_not_embed_palette_literals() {
    for source in [
        include_str!("../../src/gallery/demos/nested_scroll.rs"),
        include_str!("../../src/gallery/demos/scroll.rs"),
        include_str!("../../src/gallery/demos/tabbar.rs"),
        include_str!("../../src/gallery/demos/lazy_list.rs"),
        include_str!("../../src/gallery/demos/pinch_rotate.rs"),
        include_str!("../../src/gallery/demos/layout_lab.rs"),
        include_str!("../../src/gallery/demos/interaction_lab.rs"),
        include_str!("../../src/gallery/demos/curve_text.rs"),
        include_str!("../../src/gallery/demos/curve_text_compact.rs"),
        include_str!("../../src/gallery/demos/typography_lab.rs"),
        include_str!("../../src/gallery/demos/book_flip.rs"),
        include_str!("../../src/gallery/demos/flip_card.rs"),
        include_str!("../../src/gallery/demos/image_flip.rs"),
        include_str!("../../src/gallery/demos/kinetic_console.rs"),
        include_str!("../../src/gallery/demos/orbit_console.rs"),
        include_str!("../../src/gallery/demos/code_editor.rs"),
        include_str!("../../src/gallery/demos/code_editor/composition.rs"),
        include_str!("../../src/gallery/demos/code_editor_compact.rs"),
        include_str!("../../src/gallery/demos/workbench.rs"),
        include_str!("../../src/gallery/demos/workbench/composition.rs"),
    ] {
        assert!(!source.contains("bg_color: Color::"));
        assert!(!source.contains("text_color: Color::"));
    }
}

#[test]
fn gallery_theme_ownership_stays_with_theme_studies() {
    let demos = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/gallery/demos");
    let theme_studies = ["theme_swap.rs", "widgets.rs", "widgets_compact.rs"];
    let mut violations = Vec::new();

    for entry in fs::read_dir(demos).expect("gallery demos directory") {
        let path = entry.expect("gallery demo entry").path();
        let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if path.extension().is_none_or(|extension| extension != "rs")
            || theme_studies.contains(&file_name)
        {
            continue;
        }

        let source = fs::read_to_string(&path).expect("gallery demo source");
        let runtime = source.split("#[cfg(test)]").next().unwrap_or(&source);
        if runtime.contains("Theme::light()")
            || runtime.contains("Theme::dark()")
            || runtime.contains("theme::set_theme(")
            || runtime.contains(".with_theme(")
        {
            violations.push(path.display().to_string());
        }
    }

    assert!(
        violations.is_empty(),
        "only theme studies may replace the active gallery theme:\n{}",
        violations.join("\n")
    );
}

#[test]
fn native_compact_demos_declare_fixed_logical_canvases() {
    for (module, size) in [
        (
            "curve_text_compact",
            mirui::gallery::demos::curve_text_compact::DEMO_SIZE,
        ),
        (
            "kinetic_console",
            mirui::gallery::demos::kinetic_console::DEMO_SIZE,
        ),
        (
            "effect_glass",
            mirui::gallery::demos::effect_glass::DEMO_SIZE,
        ),
        (
            "life_compact",
            mirui::gallery::demos::life_compact::DEMO_SIZE,
        ),
        (
            "widgets_compact",
            mirui::gallery::demos::widgets_compact::DEMO_SIZE,
        ),
        (
            "code_editor_compact",
            mirui::gallery::demos::code_editor_compact::DEMO_SIZE,
        ),
    ] {
        assert_eq!(
            size.fixed_size(),
            Some((128, 128)),
            "compact demo `{module}` must retain its native logical canvas"
        );
    }
}
