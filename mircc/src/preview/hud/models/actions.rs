//! Bridge methods connecting `SharedHostState` to `ModelInspectorHud` and
//! `PreviewSession::{inspect_models, edit_model}`.

use super::{
    ModelInspectorHudHandle, ModelTreeController, ModelUiAction, RowTapOp, apply_inline_edit,
    revert_inline_edit,
};
use crate::preview::hud::state::SharedHostState;

impl SharedHostState {
    pub(crate) fn sync_models_if_needed(
        &mut self,
        models_hud: &mut ModelInspectorHudHandle,
        force: bool,
    ) {
        if !self.models_open {
            return;
        }
        let roots = self.session.inspect_models();
        let fp =
            ModelTreeController::compute_fingerprint(&roots, self.model_tree.editing_row_key());
        if !force && fp == self.model_tree.last_fingerprint {
            return;
        }
        self.model_tree.last_fingerprint = fp;
        let (badge, rows) = self.model_tree.build_rows(&roots);
        models_hud.sync_rows(badge, rows);
    }

    pub(crate) fn apply_model_action(
        &mut self,
        action: ModelUiAction,
        models_hud: &mut ModelInspectorHudHandle,
    ) {
        match action {
            ModelUiAction::RowOp(RowTapOp::None) => {}
            ModelUiAction::RowOp(RowTapOp::ToggleCollapse(key)) => {
                if !self.model_tree.collapsed_keys.remove(&key) {
                    self.model_tree.collapsed_keys.insert(key);
                }
                self.sync_models_if_needed(models_hud, true);
            }
            ModelUiAction::RowOp(RowTapOp::Edit { target, op }) => {
                match self.session.edit_model(&target, op) {
                    Ok(true) => {
                        self.sync_guest_pixels();
                        self.hud_dirty = true;
                    }
                    Ok(false) => {}
                    Err(err) => {
                        self.flash_note = Some((format!("Edit error: {err}"), 2_000_000_000));
                        self.hud_dirty = true;
                    }
                }
                self.sync_models_if_needed(models_hud, true);
            }
            ModelUiAction::RowOp(RowTapOp::Inline(session)) => {
                let title = session.title.clone();
                let init = session.initial_text.clone();
                self.model_tree.collapsed_keys.remove(&session.row_key);
                let doc = models_hud.editor_doc();
                if doc.capacity().is_some_and(|cap| init.len() + 256 > cap) {
                    let _ = doc.set_capacity((init.len() + 256).max(4096));
                }
                let _ = doc.set_text(&init);
                self.model_tree.inline_edit = Some(session);
                models_hud.set_editor_banner(true, title, String::new());
                self.request_editor_focus = true;
                self.sync_models_if_needed(models_hud, true);
            }
            ModelUiAction::InlineTextChanged => {
                let Some(inline) = self.model_tree.inline_edit.clone() else {
                    return;
                };
                let text = models_hud.editor_doc().read(|s| s.to_string());
                if let Ok(true) = apply_inline_edit(&mut self.session, &inline, &text, true) {
                    models_hud.set_editing_error(String::new());
                    self.sync_guest_pixels();
                    self.hud_dirty = true;
                    self.sync_models_if_needed(models_hud, true);
                }
            }
            ModelUiAction::CommitInlineEdit => {
                let Some(inline) = self.model_tree.inline_edit.clone() else {
                    return;
                };
                let text = models_hud.editor_doc().read(|s| s.to_string());
                match apply_inline_edit(&mut self.session, &inline, &text, false) {
                    Ok(changed) => {
                        if changed {
                            self.sync_guest_pixels();
                            self.hud_dirty = true;
                        }
                        self.model_tree.inline_edit = None;
                        models_hud.set_editor_banner(false, String::new(), String::new());
                        self.clear_editor_focus = true;
                        self.sync_models_if_needed(models_hud, true);
                    }
                    Err(err) => {
                        models_hud.set_editing_error(err);
                    }
                }
            }
            ModelUiAction::CancelInlineEdit => {
                if let Some(inline) = self.model_tree.inline_edit.take()
                    && revert_inline_edit(&mut self.session, &inline)
                {
                    self.sync_guest_pixels();
                    self.hud_dirty = true;
                }
                models_hud.set_editor_banner(false, String::new(), String::new());
                self.clear_editor_focus = true;
                self.sync_models_if_needed(models_hud, true);
            }
        }
    }
}
