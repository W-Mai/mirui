use super::extract_focus;

#[cfg(any(feature = "web-canvas", feature = "snapshot"))]
#[test]
fn demo_catalog_has_unique_slugs_and_valid_bounds() {
    use super::DEMOS;
    use std::collections::HashSet;

    assert!(!DEMOS.is_empty());
    let mut slugs = HashSet::new();
    for demo in DEMOS {
        assert!(slugs.insert(demo.slug), "duplicate slug: {}", demo.slug);
        assert!(!demo.label.is_empty());
        assert!(!demo.category.is_empty());
        assert!(
            demo.size.min_width.is_some()
                || demo.size.min_height.is_some()
                || demo.size.max_width.is_some()
                || demo.size.max_height.is_some()
        );
        if let (Some(min), Some(max)) = (demo.size.min_width, demo.size.max_width) {
            assert!(min <= max, "invalid width bounds for {}", demo.slug);
        }
        if let (Some(min), Some(max)) = (demo.size.min_height, demo.size.max_height) {
            assert!(min <= max, "invalid height bounds for {}", demo.slug);
        }
    }
}

#[cfg(any(feature = "web-canvas", feature = "snapshot"))]
#[test]
fn split_demo_sources_include_child_modules() {
    for &(slug, modules, implementation, catalog_source) in super::demo_sources::CASES {
        let source = super::lookup_demo(slug)
            .expect("split demo is registered")
            .source;
        assert_eq!(
            source, catalog_source,
            "{slug} source differs from its catalog"
        );
        for module in modules {
            assert!(source.contains(module), "{slug} source omits {module}");
        }
        assert!(
            source.contains(implementation),
            "{slug} source omits implementation marker {implementation}"
        );
    }
}

#[test]
fn no_markers_returns_full_source() {
    let src = "fn main() {\n    let x = 1;\n}\n";
    assert_eq!(extract_focus(src), src);
}

#[test]
fn single_region_dedented() {
    let src =
        "use foo;\n//~focus-start\nfn core() {\n    let x = 1;\n}\n//~focus-end\nfn tail() {}\n";
    assert_eq!(extract_focus(src), "fn core() {\n    let x = 1;\n}");
}

#[test]
fn nested_region_keeps_relative_indent() {
    let src = "//~focus-start\n        ui! {\n            row () {}\n        }\n//~focus-end\n";
    assert_eq!(extract_focus(src), "ui! {\n    row () {}\n}");
}

#[test]
fn multiple_regions_joined() {
    let src = "//~focus-start\n    a();\n//~focus-end\nnoise();\n//~focus-start\n    b();\n//~focus-end\n";
    assert_eq!(extract_focus(src), "a();\nb();");
}

#[test]
fn blank_lines_preserved_without_indent() {
    let src = "//~focus-start\n    a();\n\n    b();\n//~focus-end\n";
    assert_eq!(extract_focus(src), "a();\n\nb();");
}

#[test]
fn mixed_depth_dedents_to_shallowest() {
    let src = "//~focus-start\n    a();\n        b();\n//~focus-end\n";
    assert_eq!(extract_focus(src), "a();\n    b();");
}

#[test]
fn start_without_end_runs_to_eof() {
    let src = "head();\n//~focus-start\n    a();\n    b();\n";
    assert_eq!(extract_focus(src), "a();\nb();");
}

#[test]
fn lone_end_is_ignored() {
    let src = "a();\n//~focus-end\nb();\n";
    assert_eq!(extract_focus(src), src);
}
