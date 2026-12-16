//! Module probing, `#[compose] stage_shell` mounting, and auto-bind export discovery.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use mirui::core::resource::SharedBytes;

use mirui::app::{App, RendererFactory};
use mirui::ecs::Entity;
use mirui::surface::Surface;
use mirui::ui::despawn_subtree;
use mirvm::format::{ExportKind, INIT_MODEL_SLOT, ModuleView};
use mirvm::{Module, VmError, VmRuntime, mount};

pub(super) struct ProbedPreview {
    pub(super) preview_count: u16,
    pub(super) target: String,
    pub(super) theme: Option<String>,
    pub(super) locale: Option<String>,
}

pub(super) fn probe_module(
    runtime: &VmRuntime,
    token: &str,
    bytes: &SharedBytes,
    preview_idx: usize,
) -> Result<ProbedPreview, String> {
    let module = Module::from_mirx_with(bytes.clone(), &runtime.limits)
        .map_err(|e| format!("invalid mirx: {e}"))?;
    runtime.check_native_imports(&module).map_err(|err| {
        // Leave space for four-byte characters in the 200-byte status message.
        if let Some(view) = module.view() {
            let namespace = |index| view.get_str(view.get_native_dep(index)?.namespace_str_idx);
            match err {
                VmError::NativeDependencyMismatch { index } => {
                    if let Some(name) = namespace(index) {
                        return format!("missing or incompatible native API {name:.40}");
                    }
                }
                VmError::ImportNotLinked { index } => {
                    if let Some(call) = view.get_native_import(index)
                        && let Some(name) = namespace(call.dependency)
                    {
                        return format!("cannot link native call {name:.40}#{}", call.local_id);
                    }
                }
                _ => {}
            }
        }
        format!("{err}")
    })?;
    let meta = module.meta();
    let preview_count = u16::try_from(meta.previews.len()).map_err(|_| "too many previews")?;
    if let Some(pv) = meta.previews.get(preview_idx) {
        Ok(ProbedPreview {
            preview_count,
            target: format!("{token}::{}", pv.fn_name),
            theme: pv.theme.clone(),
            locale: pv.locale.clone(),
        })
    } else if preview_idx != 0 || preview_count != 0 {
        Err(format!("unknown preview {preview_idx}"))
    } else if let Some(c) = meta.composes.first() {
        Ok(ProbedPreview {
            preview_count: 0,
            target: format!("{token}::{c}"),
            theme: None,
            locale: None,
        })
    } else {
        Err(String::from("module has no #[preview] or #[compose]"))
    }
}

#[mirui::compose]
fn stage_shell(target: String) -> Entity {
    use mirui::prelude::*;
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            padding: 0,
            align: AlignItems::Stretch,
            justify: JustifyContent::Center,
            bg_color: ColorToken::SurfaceVariant
        ) {
            mount (target)
        }
    }
}

pub(super) fn mount_stage_shell<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    target: String,
) {
    let prev_root = app.root;
    let new_root = app.spawn_root().id();
    if let Some(old) = prev_root
        && old != new_root
    {
        despawn_subtree(&mut app.world, old);
    }
    app.compose(new_root, stage_shell(target));
}

pub(super) fn scheduled_installs(view: ModuleView<'_>) -> Vec<String> {
    let mut installs = Vec::new();
    for index in 0..view.export_count() {
        let Some(export) = view.get_export(index) else {
            continue;
        };
        if export.kind != ExportKind::Install {
            continue;
        }
        let Some(name) = view.get_str(export.name_str_idx) else {
            continue;
        };
        let Some(desc) = view.get_system(export.target_idx) else {
            continue;
        };
        if desc.init_param_types[..usize::from(desc.init_param_count)]
            .iter()
            .all(|&tag| tag == INIT_MODEL_SLOT)
        {
            installs.push(String::from(name));
        }
    }
    installs
}
