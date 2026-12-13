//! Device checks apply to the packaged bytes that will go on the wire.
//! Preview permissions and the local native registry are independent.

use core::fmt::Write;
use mirui_live::manifest::{CallSet, DeviceManifest};
use mirvm::{Module, native::NativeMismatch};

use super::push_json_str;

/// Return the module size check and all native link failures in import order.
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
    let status = if issues.is_empty() {
        "ready"
    } else {
        "blocked"
    };
    let _ = write!(out, "],\"status\":\"{status}\",\"issues\":[");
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
        let mut manifest =
            include_str!("../../../../extensions/live/tests/fixtures/native-manifest.hex")
                .trim()
                .as_bytes()
                .chunks_exact(2)
                .map(|pair| u8::from_str_radix(core::str::from_utf8(pair).unwrap(), 16).unwrap())
                .collect::<Vec<_>>();
        let check = |manifest: &[u8]| check_device_json(bytes.clone(), manifest, limit);
        assert!(check_device_json(bytes.clone(), &[], limit - 1).contains("\"too_large\""));
        assert!(check_device_json(vec![0], &manifest, limit).contains("\"invalid_module\""));
        assert!(check(&[]).contains("\"invalid_manifest\""));
        manifest[42..50].copy_from_slice(&Mirui::BINDING.description.fingerprint.to_le_bytes());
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
}
