use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::Path;

use miril::ui::{UiNodeIr, parse_ui};
use mirui::anim::Transition;
use mirui_schema::{
    anim::{ANIM_SLOTS, AnimSlot, AnimTransitionSpec},
    binding::{BUILTIN_BINDING_ROLES, BindingRole},
    color::{BUILTIN_COLOR_TOKENS, ColorTokenId, color_token_by_name},
    ease::{BUILTIN_EASES, EaseId, ease_by_name},
    enchant::{BUILTIN_ENCHANTS, EnchantId},
    event::{BUILTIN_EVENTS, EventId},
    prop::{BUILTIN_PROPS, PropId},
    style::{STYLE_FIELDS, StyleFieldId},
    widget::{BUILTIN_WIDGETS, WidgetId},
};
use mirvm::linker::ModuleRegistry;
use quote::{format_ident, quote};

#[path = "../../xtask/src/schema/audit.rs"]
mod audit;

#[test]
fn source_and_schema_are_in_sync() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let findings = audit::classify(root).unwrap();
    assert!(findings.is_empty(), "{}", findings.join("\n"));

    for (file, expected) in audit::mirrors(root).unwrap() {
        let actual = std::fs::read(root.join("mirui-schema/src").join(file)).unwrap();
        assert!(
            actual == expected.as_bytes(),
            "{file} is stale. Run `cargo xtask schema sync`."
        );
    }
}

#[test]
fn schema_preserves_wire_fingerprint() {
    assert_eq!(
        mirui_schema::schema_abi_fingerprint(),
        0x221b_4873_3e12_382d
    );
}

fn assert_table<'a>(count: usize, entries: impl IntoIterator<Item = (usize, &'a str)>) {
    let mut seen = BTreeSet::new();
    for (index, (raw, name)) in entries.into_iter().enumerate() {
        assert_eq!(raw, index, "{name}");
        assert!(seen.insert(name), "duplicate schema name {name}");
    }
    assert_eq!(seen.len(), count);
}

#[test]
fn ids_are_contiguous_and_names_unique() {
    macro_rules! check_table {
        ($id:ident, $decode:ident, $table:expr, $row:pat => ($raw:expr, $name:expr)) => {{
            assert_table(
                $id::COUNT,
                $table.iter().map(|$row| {
                    let raw = $raw as usize;
                    assert_eq!(
                        $id::$decode(raw.try_into().unwrap()).map(|id| id as usize),
                        Some(raw)
                    );
                    (raw, $name)
                }),
            );
            assert_eq!($id::$decode($id::COUNT.try_into().unwrap()), None);
        }};
    }
    check_table!(WidgetId, from_u16, BUILTIN_WIDGETS, row => (row.id, row.name));
    check_table!(EnchantId, from_u16, BUILTIN_ENCHANTS, row => (row.id, row.name));
    check_table!(EventId, from_u16, BUILTIN_EVENTS, row => (row.id, row.name));
    check_table!(PropId, from_u16, BUILTIN_PROPS, row => (row.id, row.rust_name));
    check_table!(StyleFieldId, from_u8, STYLE_FIELDS, row => (row.id, row.key));
    check_table!(AnimSlot, from_u8, ANIM_SLOTS, &(id, name, _) => (id, name));
    check_table!(EaseId, from_u8, BUILTIN_EASES, &(id, name) => (id, name));
    check_table!(ColorTokenId, from_u16, BUILTIN_COLOR_TOKENS, &(id, name) => (id, name));
    check_table!(BindingRole, from_u8, BUILTIN_BINDING_ROLES, &(id, name) => (id, name));
}

#[test]
fn vm_registers_each_builtin() {
    let mut registry = ModuleRegistry::new();
    mirvm::builtins::register_defaults(&mut registry);
    for desc in BUILTIN_WIDGETS {
        assert!(
            registry.find_widget_spawner(desc.id as u16).is_some(),
            "{}",
            desc.name
        );
    }
    for desc in BUILTIN_ENCHANTS {
        assert!(registry.enchant_applier(desc.id).is_some(), "{}", desc.name);
        assert!(
            !(desc.run_before_props && desc.supports_id_ref),
            "{}",
            desc.name
        );
    }
    for desc in BUILTIN_EVENTS {
        assert!(
            registry.find_event_binder(desc.id as u16).is_some(),
            "{}",
            desc.name
        );
    }
}

#[test]
fn easing_and_theme_names_match_core() {
    for &(id, name) in BUILTIN_EASES {
        assert_eq!(ease_by_name(name), Some(id));
        let spec = AnimTransitionSpec {
            kind_or_ease: id as u8,
            pad: 0,
            duration_ms: 123,
            param_raw: 0,
        };
        let transition =
            Transition::try_from(spec).unwrap_or_else(|_| panic!("missing core easing {name}"));
        assert_eq!(AnimTransitionSpec::try_from(transition), Ok(spec), "{name}");
    }
    for &(id, name) in BUILTIN_COLOR_TOKENS {
        assert_eq!(color_token_by_name(name), Some(id));
        let token = mirvm::val::builtin_token_from_u8(id as u8).unwrap();
        assert_eq!(format!("{token:?}"), name);
    }
}

#[test]
fn compiler_encodes_builtin_theme_tokens() {
    let mut source = String::from("#[compose(export)] pub fn palette() { ui! { Column {\n");
    for &(_, name) in BUILTIN_COLOR_TOKENS {
        writeln!(source, "View(bg_color: ColorToken::{name})").unwrap();
    }
    source.push_str("} } }");

    let output = mircc::Compiler::new().compile_str(&source).unwrap();
    let module =
        mirvm::format::verify_module(&output.mrvm_bytes, &mirvm::format::VerifyLimits::default())
            .unwrap();
    for &(id, name) in BUILTIN_COLOR_TOKENS {
        let expected = mirvm::Val::builtin_color_token(id);
        assert!(
            (0..module.const_count()).any(|index| module.get_const(index) == Some(expected)),
            "bytecode has no constant for ColorToken::{name}"
        );
    }
}

#[test]
fn ir_recognizes_every_widget_and_event() {
    for desc in BUILTIN_WIDGETS {
        let name = format_ident!("{}", desc.name);
        let tree = parse_ui(quote!(#name())).unwrap_or_else(|err| panic!("{name}: {err}"));
        let [UiNodeIr::Widget(widget)] = &tree.nodes[..] else {
            panic!("expected one widget for {name}");
        };
        assert_eq!(widget.widget_id, Some(desc.id));
    }
    for desc in BUILTIN_EVENTS {
        let name = format_ident!("{}", desc.name);
        let tree = parse_ui(quote!(View on #name {})).unwrap_or_else(|err| panic!("{name}: {err}"));
        let [UiNodeIr::Widget(widget)] = &tree.nodes[..] else {
            panic!("expected one widget for {name}");
        };
        assert_eq!(widget.events.len(), 1, "{name}");
        assert_eq!(widget.events[0].event_id, Some(desc.id), "{name}");
    }
}
