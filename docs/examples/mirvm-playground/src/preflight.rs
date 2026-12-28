//! Device checks apply to the packaged bytes that will go on the wire.
//! Preview permissions and the local native registry are independent.

use core::fmt::Write;
use mirui::render::RenderFeature;
use mirui_live::manifest::{CallSet, DeviceManifest};
use mirvm::{Module, native::NativeMismatch};

use super::push_json_str;

// Dirty frames describe only part of a preview. Keep every feature actually
// used until the next build or preview replaces it with a full frame.
#[cfg(any(test, target_arch = "wasm32"))]
pub(super) struct Drawing {
    features: Vec<RenderFeature>,
    revision: u32,
}

#[cfg(any(test, target_arch = "wasm32"))]
impl Drawing {
    pub(super) fn new() -> Self {
        Self {
            features: Vec::with_capacity(2),
            revision: 1,
        }
    }

    fn advance(&mut self) {
        // Zero requests a full snapshot, even when the preview is empty.
        self.revision = self.revision.wrapping_add(1).max(1);
    }

    pub(super) fn reset(&mut self) {
        self.features.clear();
        self.advance();
    }

    pub(super) fn observe(&mut self, feature: RenderFeature) {
        if !self.features.contains(&feature) {
            self.features.push(feature);
            self.advance();
        }
    }

    pub(super) fn snapshot_since(&self, revision: u32) -> Option<String> {
        if revision == self.revision {
            return None;
        }
        let mut out = format!(r#"{{"revision":{},"features":["#, self.revision);
        for (i, feature) in self.features.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            let _ = write!(out, r#""{feature:?}""#);
        }
        out.push_str("]}");
        Some(out)
    }
}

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
    // Use the same feature identity that the renderer supplies for a draw.
    // Unreported and explicitly unavailable capabilities stay distinct.
    let _ = write!(
        out,
        "\"drawing\":{{\"{:?}\":{}}},\"apis\":[",
        RenderFeature::ProjectiveGeometry,
        match device.projective {
            None => "null",
            Some(true) => "true",
            Some(false) => "false",
        }
    );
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
            ",\"count\":{count},\"version\":{},\"fingerprint\":\"0x{:016x}\",\"has_desc\":{}}}",
            api.version,
            api.fingerprint,
            api.has_desc()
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
#[path = "../tests/unit/preflight.rs"]
mod tests;
