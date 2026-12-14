//! Device checks apply to the packaged bytes that will go on the wire.
//! Preview permissions and the local native registry are independent.

use core::fmt::Write;
use mirui_live::manifest::{CallSet, DeviceManifest};
use mirvm::{Module, native::NativeMismatch};

use super::push_json_str;

#[derive(Default)]
struct ProjectionWrite {
    import: u16,
    local_id: u16,
    identity: bool,
    dynamic: bool,
}

/// Only matrix writes can change the drawing path. Resolve their IDs from
/// the same framework ABI that compiled the module. A write can be guarded
/// by a branch, scheduled later, or reset to the identity at run time.
fn projection_writes(module: &Module) -> Vec<ProjectionWrite> {
    use mirui::api::{ApiType, CallableRef, Mirui, NativeApi, TyRef};
    use mirui::types::Transform3D;
    use mirui::ui::widgets::WidgetTransform3D;
    use mirvm::format::{Inst, Op};

    let Some(view) = module.view() else {
        return Vec::new();
    };
    let api = Mirui::description();
    let Some(dep) = (0..view.native_dep_count()).find(|&i| {
        view.get_native_dep(i).is_some_and(|d| {
            view.get_str(d.namespace_str_idx) == Some(api.namespace)
                && (d.version, d.fingerprint) == (api.version, api.fingerprint)
        })
    }) else {
        return Vec::new();
    };
    let TyRef::Named(widget) = WidgetTransform3D::TY else {
        return Vec::new();
    };
    let mut identity = None;
    let mut writes = Vec::new();
    for (local_id, call) in api.callables() {
        match call {
            CallableRef::Const { owner, item }
                if owner.self_ty == Transform3D::TY && item.name == "IDENTITY" =>
            {
                identity = Some(local_id);
            }
            CallableRef::ComponentInsert(c)
            | CallableRef::ComponentAttach(c)
            | CallableRef::ComponentWrite(c)
            | CallableRef::ComponentField {
                component: c,
                write: true,
                ..
            } if c.name == widget.name => {
                for import in 0..view.native_import_count() {
                    if view
                        .get_native_import(import)
                        .is_some_and(|x| x.dependency == dep && x.local_id == local_id)
                    {
                        writes.push(ProjectionWrite {
                            import,
                            local_id,
                            ..Default::default()
                        });
                    }
                }
            }
            _ => {}
        }
    }
    if writes.is_empty() {
        return writes;
    }

    // A direct IDENTITY followed by the write is conclusive only if no
    // other control-flow edge can enter at the write instruction.
    let mut targets = Vec::new();
    for idx in 0..view.function_count() {
        let Some(code) = view.get_function(idx).and_then(|f| view.function_code(f)) else {
            continue;
        };
        let instructions = code
            .chunks_exact(4)
            .filter_map(|bytes| Inst::from_bytes(bytes.try_into().ok()?));
        targets.clear();
        targets.resize(code.len() / 4, false);
        for op in instructions.clone() {
            if matches!(op.op, Op::Jump | Op::JumpIfFalse | Op::JumpIfTrue) {
                targets[usize::from(op.imm)] = true;
            }
        }
        let mut previous_identity = false;
        for (pc, op) in instructions.enumerate() {
            if op.op == Op::NativeCall
                && let Some(site) = writes.iter_mut().find(|w| w.import == op.imm)
            {
                if previous_identity && !targets[pc] {
                    site.identity = true;
                } else {
                    site.dynamic = true;
                }
            }
            previous_identity = op.op == Op::NativeCall
                && view
                    .get_native_import(op.imm)
                    .is_some_and(|c| c.dependency == dep && Some(c.local_id) == identity);
        }
    }
    writes.retain(|w| w.dynamic);
    writes
}

/// Return link failures or unverified drawing requirements in import order.
/// Fingerprints are hex strings so JavaScript never has to round a u64.
pub fn check_device_json(mirx: Vec<u8>, manifest: &[u8], limit: u32) -> String {
    let mut out = format!("{{\"bytes\":{},\"limit\":{limit},", mirx.len());
    let finish = |mut json: String, status: &str| {
        let _ = write!(json, "\"status\":\"{status}\",\"issues\":[]}}");
        json
    };
    if mirx.len() > limit as usize {
        return finish(out, "too_large");
    }
    let Ok(module) = Module::from_mirx(mirx) else {
        return finish(out, "invalid_module");
    };
    let Some(device) = DeviceManifest::decode(manifest) else {
        return finish(out, "invalid_manifest");
    };
    let Some(apis) = device.native_support() else {
        return finish(out, "invalid_manifest");
    };
    let Ok(issues) = module.native_issues(&apis) else {
        return finish(out, "invalid_module");
    };
    let projective = match device.projective {
        None => "null",
        Some(true) => "true",
        Some(false) => "false",
    };
    let _ = write!(out, "\"projective\":{projective},\"apis\":[");
    for (i, api) in device.apis.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        out.push_str("{\"namespace\":");
        push_json_str(&mut out, api.namespace);
        let count = match &api.calls {
            CallSet::Dense(n) => *n as usize,
            CallSet::Selected(ids) => ids.len(),
        };
        let _ = write!(
            out,
            ",\"count\":{count},\"version\":{},\"fingerprint\":\"0x{:016x}\"}}",
            api.version, api.fingerprint
        );
    }
    let writes = if issues.is_empty() && device.projective != Some(true) {
        projection_writes(&module)
    } else {
        Vec::new()
    };
    let status = if !issues.is_empty() {
        "blocked"
    } else if !writes.is_empty() {
        "review"
    } else {
        "ready"
    };
    let _ = write!(out, "],\"status\":\"{status}\",\"issues\":[");
    for (i, site) in writes.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        // Sites are grouped by import. If it also writes an identity, the
        // source map cannot distinguish its individual uses.
        let _ = write!(
            out,
            r#"{{"namespace":"mirui","kind":"projection","import":{},"local_id":{},"mixed":{}}}"#,
            site.import, site.local_id, site.identity
        );
    }
    for (i, issue) in issues.iter().enumerate() {
        if i != 0 {
            out.push(',');
        }
        out.push_str("{\"namespace\":");
        push_json_str(&mut out, issue.required.namespace);
        let _ = write!(
            out,
            ",\"version\":{},\"fingerprint\":\"0x{:016x}\",",
            issue.required.version, issue.required.fingerprint
        );
        match issue.reason {
            NativeMismatch::MissingNamespace => out.push_str("\"kind\":\"namespace\""),
            NativeMismatch::Version { available } => {
                let _ = write!(out, "\"kind\":\"version\",\"available\":{available}");
            }
            NativeMismatch::Fingerprint { available } => {
                let _ = write!(
                    out,
                    "\"kind\":\"fingerprint\",\"available\":\"0x{available:016x}\""
                );
            }
            NativeMismatch::MissingCall { import, local_id }
            | NativeMismatch::NotComponent { import, local_id } => {
                let kind = if matches!(issue.reason, NativeMismatch::NotComponent { .. }) {
                    "component"
                } else {
                    "call"
                };
                let _ = write!(
                    out,
                    "\"kind\":\"{kind}\",\"import\":{import},\"local_id\":{local_id}"
                );
            }
        }
        out.push('}');
    }
    out.push_str("]}");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirui::api::{Mirui, NativeApi};
    use mirvm::ModulePackage;

    #[test]
    fn only_final_bytes_and_installed_calls_determine_compatibility() {
        let compiled = crate::playground_compiler()
            .compile_str(
                r#"
            use mirui::prelude::*;
            #[compose(export)]
            pub fn panel() -> Entity { ui! { Text("title") } }
        "#,
            )
            .unwrap();
        let bytes = ModulePackage::new(compiled.mrvm_bytes)
            .encode_mirx()
            .unwrap();
        let limit = bytes.len() as u32;
        let mut manifest = test_manifest();
        let check = |manifest: &[u8]| check_device_json(bytes.clone(), manifest, limit);
        assert!(check_device_json(bytes.clone(), &[], limit - 1).contains("\"too_large\""));
        assert!(check_device_json(vec![0], &manifest, limit).contains("\"invalid_module\""));
        assert!(check(&[]).contains("\"invalid_manifest\""));
        let blocked = check(&manifest);
        assert!(blocked.contains("\"blocked\""), "{blocked}");
        assert!(blocked.contains("\"kind\":\"call\""));
        manifest.truncate(59);
        manifest[50..59].fill(0);
        manifest[51..55].copy_from_slice(&65536u32.to_le_bytes());
        let ready = check(&manifest);
        assert!(ready.contains("\"ready\""), "{ready}");
        manifest[49] ^= 1;
        assert!(check(&manifest).contains("\"kind\":\"fingerprint\""));
        manifest[38] ^= 1;
        assert!(check(&manifest).contains("\"kind\":\"version\""));
        manifest[33] = b'?';
        assert!(check(&manifest).contains("\"kind\":\"namespace\""));
    }

    fn test_manifest() -> Vec<u8> {
        let mut manifest =
            include_str!("../../../../extensions/live/tests/fixtures/native-manifest.hex")
                .trim()
                .as_bytes()
                .chunks_exact(2)
                .map(|pair| u8::from_str_radix(core::str::from_utf8(pair).unwrap(), 16).unwrap())
                .collect::<Vec<_>>();
        manifest[42..50].copy_from_slice(&Mirui::BINDING.description.fingerprint.to_le_bytes());
        manifest
    }

    fn with_api(drawing: u8) -> Vec<u8> {
        use mirui::api::CallableRef;
        let mut manifest = test_manifest();
        let components = Mirui::description()
            .callables()
            .filter_map(|(id, call)| matches!(call, CallableRef::ComponentQuery(_)).then_some(id))
            .collect::<Vec<_>>();
        manifest[1] = drawing;
        manifest[23..27].copy_from_slice(&(mirvm::lang::INTRINSICS.len() as u32).to_le_bytes());
        manifest.truncate(50);
        manifest.push(0);
        manifest.extend((Mirui::description().callable_count() as u32).to_le_bytes());
        manifest.extend((components.len() as u32).to_le_bytes());
        for id in components {
            manifest.extend(id.to_le_bytes());
        }
        manifest
    }

    fn package(src: &str) -> (Vec<u8>, Vec<mircc::NativeUse>) {
        let compiled = crate::playground_compiler()
            .with_native_uses(true)
            .compile_str(src)
            .unwrap();
        (
            ModulePackage::new(compiled.mrvm_bytes)
                .encode_mirx()
                .unwrap(),
            compiled.native_uses,
        )
    }

    #[test]
    fn projected_widgets_are_checked_at_their_writes_for_each_device() {
        for (source, line) in [
            (include_str!("presets/ecs_lab.rs"), 149),
            (include_str!("presets/glass_theme.rs"), 72),
        ] {
            let (bytes, uses) = package(source);
            let check =
                |mode| check_device_json(bytes.clone(), &with_api(mode), bytes.len() as u32);
            let full = check(2);
            assert!(full.contains("\"status\":\"ready\""), "{full}");
            for mode in [0, 1] {
                let report = check(mode);
                assert!(report.contains("\"status\":\"review\""), "{report}");
                assert_eq!(
                    report.matches("\"kind\":\"projection\"").count(),
                    1,
                    "{report}"
                );
                assert!(
                    uses.iter().any(|site| site.line == line
                        && report.contains(&format!(
                            "\"import\":{},\"local_id\":{}",
                            site.import, site.local_id
                        ))),
                    "{report} {line}"
                );
            }
            let mut incompatible = with_api(1);
            incompatible[42] ^= 1;
            let report = check_device_json(bytes.clone(), &incompatible, u32::MAX);
            assert!(report.contains("\"status\":\"blocked\"") && !report.contains("projection"));
        }
    }

    #[test]
    fn values_and_identity_attachments_do_not_require_projective_drawing() {
        let (bytes, _) = package(
            r#"
            use mirui::prelude::*;
            use mirui::types::Transform3D;
            use mirui::ui::widgets::WidgetTransform3D;
            #[compose(export)]
            pub fn panel() -> Entity {
                let _matrix = Transform3D::rotate_y_perspective(10.into(), 200.into());
                ui! { Column [WidgetTransform3D(Transform3D::IDENTITY)] { Text("ok") } }
            }
        "#,
        );
        for mode in [0, 1, 2] {
            let report = check_device_json(bytes.clone(), &with_api(mode), u32::MAX);
            assert!(report.contains("\"status\":\"ready\""), "{report}");
        }
    }

    #[test]
    fn reading_a_transform_never_counts_as_drawing() {
        let (bytes, _) = package(
            r#"
            use mirui::prelude::*;
            use mirui::ui::widgets::WidgetTransform3D;
            #[system(export)]
            pub fn inspect(cards: query!(WidgetTransform3D;)) {
                for card in cards {
                    let _matrix = card.0;
                }
            }
        "#,
        );
        let report = check_device_json(bytes, &with_api(1), u32::MAX);
        assert!(report.contains("\"status\":\"ready\""), "{report}");
    }

    #[test]
    fn shared_imports_do_not_blame_an_identity_on_another_widget() {
        let (bytes, _) = package(
            r#"
            use mirui::prelude::*;
            use mirui::types::Transform3D;
            use mirui::ui::widgets::WidgetTransform3D;
            #[compose(export)]
            pub fn panel() -> Entity {
                ui! { Column {
                    View () [WidgetTransform3D(Transform3D::IDENTITY)]
                    View () [WidgetTransform3D(Transform3D::rotate_y_deg(12.into()))]
                } }
            }
        "#,
        );
        let report = check_device_json(bytes, &with_api(1), u32::MAX);
        assert!(
            report.contains("\"status\":\"review\"") && report.contains("\"mixed\":true"),
            "{report}"
        );
    }

    #[test]
    fn a_branch_can_jump_past_identity_at_an_attachment() {
        let (bytes, _) = package(
            r#"
            use mirui::prelude::*;
            use mirui::types::Transform3D;
            use mirui::ui::widgets::WidgetTransform3D;
            #[compose(export)]
            pub fn panel(active: bool) -> Entity {
                ui! { View () [WidgetTransform3D(if active {
                    Transform3D::rotate_y_deg(12.into())
                } else {
                    Transform3D::IDENTITY
                })] }
            }
        "#,
        );
        let report = check_device_json(bytes, &with_api(1), u32::MAX);
        assert!(report.contains("\"status\":\"review\""), "{report}");
    }
}
