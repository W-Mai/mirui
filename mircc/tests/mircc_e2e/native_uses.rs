//! Source annotations are tied to the final import table, never to the package.
use std::collections::BTreeMap;

use mircc::{Compiler, NativeUse};
use mirvm::format::{CapabilityMask, VerifyLimits, verify_module};

fn token<'a>(source: &'a str, site: &NativeUse) -> &'a str {
    assert_eq!(site.line, site.end_line);
    let line = source.lines().nth(site.line as usize - 1).unwrap();
    let byte = |column: u32| {
        line.char_indices()
            .map(|(i, _)| i)
            .chain([line.len()])
            .nth(column as usize - 1)
            .unwrap()
    };
    &line[byte(site.column)..byte(site.end_column)]
}

#[test]
fn uses_retain_each_authored_site_and_the_final_import_identity() {
    let root = "mod panel;\nuse panel::header;\n#[compose(export)]\npub fn screen() -> Entity { ui! { Column { header() } } }";
    let sub = r#"use mirui::prelude::*;
#[compose]
pub fn header() {
    ui! { Column {
        View (/* 你好 🦀 */ border: (ColorToken::Primary, 1))
        View (border: (ColorToken::Outline, 2))
        Button (text: "ok") on Tap {}
    } }
}
"#
    .replace('\n', "\r\n");
    let files = BTreeMap::from([("panel.rs".to_string(), sub.clone())]);
    let cc = Compiler::new();
    let plain = cc.compile_sources(root, &files).unwrap();
    let tracked = cc
        .with_native_uses(true)
        .compile_sources(root, &files)
        .unwrap();
    assert!(plain.native_uses.is_empty());
    assert_eq!(plain.mrvm_bytes, tracked.mrvm_bytes);
    assert_eq!(plain.bind_rs, tracked.bind_rs);
    let module = verify_module(
        &tracked.mrvm_bytes,
        &VerifyLimits {
            allowed_capabilities: CapabilityMask::ALL,
            ..Default::default()
        },
    )
    .unwrap();
    for site in &tracked.native_uses {
        let import = module.get_native_import(site.import).unwrap();
        let dep = module.get_native_dep(import.dependency).unwrap();
        assert_eq!(
            site.namespace,
            module.get_str(dep.namespace_str_idx).unwrap()
        );
        assert_eq!(site.local_id, import.local_id);
    }
    let mut sub_uses = tracked.native_uses.iter().filter(|s| s.file == "panel.rs");
    let borders: Vec<_> = sub_uses
        .clone()
        .filter(|s| token(&sub, s) == "border")
        .collect();
    assert_eq!(borders.len(), 2);
    assert_eq!(borders[0].import, borders[1].import);
    assert_eq!((borders[0].line, borders[1].line), (5, 6));
    assert!(sub_uses.clone().any(|s| token(&sub, s) == "Tap"));
    assert!(sub_uses.any(|s| token(&sub, s) == "text"));
}

#[test]
fn query_operands_point_to_type_tokens() {
    let source = r#"
use mirui::prelude::*;
use mirui::ui::Hidden;
#[system(export)]
pub fn tick(q: query!(mut Style; without Hidden;)) {
    for s in q {
        s.border_width = Fixed::from_int(2);
    }
}"#;
    let out = Compiler::new()
        .with_native_uses(true)
        .compile_str(source)
        .unwrap();
    for ty in ["Style", "Hidden"] {
        assert!(
            out.native_uses.iter().any(|site| token(source, site) == ty),
            "{ty}"
        );
    }
}

#[test]
fn stripping_previews_removes_their_sites() {
    let source = r#"use mirui::prelude::*;
#[compose(export)]
pub fn banner() -> Entity { ui! { Text("Hi") } }
#[preview(name="Frame", size=(240,160))]
pub fn framed() -> Entity { ui! { View(border: (ColorToken::Outline,1)) } }
"#;
    let cc = Compiler::new().with_native_uses(true);
    let dev = cc.compile_str(source).unwrap();
    assert!(dev.native_uses.iter().any(|s| token(source, s) == "border"));
    let stripped = cc.with_strip_previews(true).compile_str(source).unwrap();
    assert!(!stripped.native_uses.is_empty());
    assert!(
        stripped
            .native_uses
            .iter()
            .all(|s| s.file == "lib.rs" && s.line == 3)
    );
}

#[test]
fn synthetic_widget_construction_uses_the_widget_token() {
    let source = r#"use mirui::prelude::*;
use mirui::ui::widgets::TextInput;
#[compose(export)]
pub fn panel() -> Entity {
    ui! { TextInput (id: "edit", width: 80) }
}"#;
    let out = Compiler::new()
        .with_native_uses(true)
        .compile_str(source)
        .unwrap();
    let view = verify_module(
        &out.mrvm_bytes,
        &VerifyLimits {
            allowed_capabilities: CapabilityMask::ALL,
            ..Default::default()
        },
    )
    .unwrap();
    for index in 0..view.native_import_count() {
        let site = out
            .native_uses
            .iter()
            .find(|s| s.import == index)
            .expect("widget call site");
        assert_eq!(token(source, site), "TextInput");
    }
}

#[test]
fn packed_field_assignment_borrows_the_receiver_and_reports_the_full_write() {
    let source = r#"use mirui::prelude::*;
fn adjust(c: &mut Color) {
    c.g += c.r;
}
fn tint() -> Color {
    let mut color = Color::rgb(4, 5, 6);
    adjust(&mut color);
    color
}
#[compose(export)]
pub fn panel() -> Entity {
    ui! { View (bg_color: tint()) }
}"#;
    let plain = Compiler::new().compile_str(source).unwrap();
    let tracked = Compiler::new()
        .with_native_uses(true)
        .compile_str(source)
        .unwrap();
    assert_eq!(plain.mrvm_bytes, tracked.mrvm_bytes);
    let sites: Vec<_> = tracked
        .native_uses
        .iter()
        .filter(|s| s.line == 3)
        .map(|s| token(source, s))
        .collect();
    assert!(sites.contains(&"c.g += c.r"), "{sites:?}");
    assert!(sites.contains(&"c.r"), "{sites:?}");
}

#[test]
fn component_attachments_point_to_the_component_in_the_list() {
    let source = r#"use mirui::prelude::*;
use mirui::ui::{HitTarget, IgnoreHitTest};
#[compose(export)]
pub fn panel() -> Entity {
    ui! { Column {
        View () [
            HitTarget,
        ]
        View () [IgnoreHitTest]
    } }
}"#;
    let out = Compiler::new()
        .with_native_uses(true)
        .compile_str(source)
        .unwrap();
    for name in ["HitTarget", "IgnoreHitTest"] {
        assert!(
            out.native_uses
                .iter()
                .any(|site| token(source, site) == name),
            "{name}"
        );
    }
}
