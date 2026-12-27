//! High-level `#[crate::event]` callbacks for buffer switching, explorer navigation,
//! inline Find mode, caret switching, and `KeymapPlugin` shortcuts (zero raw `World`).

use alloc::string::String;
use core::ops::Range;

use crate::core::history::HistoryLimits;
use crate::core::model::BindType;
use crate::ecs::commands::DeferredCommands;
use crate::prelude::*;
use crate::ui::widgets::code_editor::{
    Changed as CodeEditorChanged, CursorMoved as CodeEditorCursorMoved, EditorCursor, SearchQuery,
    SelectionSet,
};
use crate::ui::widgets::{ListItem, TextDocument};

use super::data::{CodeEditorMarker, ExplorerTreeMarker, FindInputMarker, StudioCaretMarker};
use super::state::{PendingFocus, StudioState};

type StateHandle = <StudioState as BindType>::Shared;
type DocHandle = <TextDocument as BindType>::Shared;

#[crate::system(order = PreRender)]
pub(super) fn apply_pending_focus(pending: res!(mut PendingFocus), commands: commands!()) {
    if let Some(target) = pending.0.take() {
        commands.focus(target);
    }
}

fn apply_search_jump(
    range: Range<usize>,
    state: &StateHandle,
    source_doc: &DocHandle,
    ed_entity: Entity,
    ed: &mut CodeEditor,
    commands: &mut DeferredCommands<'_>,
) {
    ed.set_selections(SelectionSet::single(EditorCursor::new(
        range.start,
        range.end,
    )));
    commands.code_editor(ed_entity, CodeEditorCommand::RevealPrimaryCursor);
    source_doc.read_str(|s| state.update_cursor(s, range.end));
}

fn switch_buffer(
    target_file: usize,
    focus_editor: bool,
    state: &StateHandle,
    source_doc: &DocHandle,
    ed_target: Option<(Entity, &mut CodeEditor)>,
    tree_sel: Option<&mut ListSelection>,
    commands: &mut DeferredCommands<'_>,
) {
    if target_file == state.active_file() {
        if focus_editor {
            if let Some((ed_entity, _)) = ed_target {
                commands.focus(ed_entity);
            }
        }
        return;
    }

    let prev_cursor = ed_target
        .as_ref()
        .map_or(0, |(_, ed)| ed.selections().primary().cursor);
    source_doc.read_str(|s| state.save_current_buffer(s, prev_cursor));

    state.switch_to_file(target_file);
    let (next_text, saved_cursor, diags, marks, tree_row) = state.active_buffer_snapshot();

    source_doc.disable_history();
    let _ = source_doc.set_text(&next_text);
    source_doc.enable_history(HistoryLimits::EDITOR_DEFAULT);

    if let (Some(sel), Some(row)) = (tree_sel, tree_row) {
        let _ = sel.set_active(Some(ListKey::Index(row)));
    }

    if let Some((ed_entity, ed)) = ed_target {
        ed.set_selections(SelectionSet::single(EditorCursor::caret(saved_cursor)));
        commands.code_editor(ed_entity, CodeEditorCommand::SetDiagnostics(diags));
        commands.code_editor(ed_entity, CodeEditorCommand::SetGutterMarks(marks));
        if state.find_open() {
            let query = state.current_search_query();
            commands.code_editor(
                ed_entity,
                CodeEditorCommand::SetSearch(SearchQuery::new(query)),
            );
        }
        commands.code_editor(ed_entity, CodeEditorCommand::RevealPrimaryCursor);
        if focus_editor {
            commands.focus(ed_entity);
        }
    }
}

fn open_find_mode(
    state: &StateHandle,
    source_doc: &DocHandle,
    keymap: &mut KeymapState,
    pending_focus: &mut PendingFocus,
    ed_target: Option<(Entity, &mut CodeEditor)>,
    find_input: Option<Entity>,
    commands: &mut DeferredCommands<'_>,
) {
    state.open_find();
    let query = state.current_search_query();
    let first_match = state.current_match_range();
    keymap.set_scope("find");
    if let Some((ed_entity, ed)) = ed_target {
        commands.code_editor(
            ed_entity,
            CodeEditorCommand::SetSearch(SearchQuery::new(query)),
        );
        if let Some(m) = first_match {
            apply_search_jump(m, state, source_doc, ed_entity, ed, commands);
        }
    }
    if let Some(input_entity) = find_input {
        // Queue focus for `PreRender` (after `flush_signal_dirty` unhides the Find bar) and
        // also attempt immediate focus when the Find bar is already visible.
        pending_focus.0 = Some(input_entity);
        commands.focus(input_entity);
    }
}

fn close_find_mode(
    state: &StateHandle,
    keymap: &mut KeymapState,
    pending_focus: &mut PendingFocus,
    ed_target: Option<(Entity, &mut CodeEditor)>,
    commands: &mut DeferredCommands<'_>,
) {
    pending_focus.0 = None;
    state.close_find();
    keymap.set_scope("editor");
    if let Some((ed_entity, ed)) = ed_target {
        let head = ed.selections().primary().cursor;
        ed.set_selections(SelectionSet::single(EditorCursor::caret(head)));
        commands.code_editor(
            ed_entity,
            CodeEditorCommand::SetSearch(SearchQuery::default()),
        );
        commands.focus(ed_entity);
    }
}

#[crate::event]
pub(super) fn on_select_tab(
    file_idx: usize,
    state: model!(StudioState),
    source_doc: model!(TextDocument),
    editors: query!(Entity, mut CodeEditor; with CodeEditorMarker;),
    trees: query!(mut ListSelection; with ExplorerTreeMarker;),
    commands: commands!(),
) {
    let mut ed_opt = editors.into_iter().next();
    let mut tree_opt = trees.into_iter().next();
    switch_buffer(
        file_idx,
        true,
        state,
        source_doc,
        ed_opt.as_mut().map(|(e, ed)| (*e, &mut **ed)),
        tree_opt.as_deref_mut(),
        &mut commands,
    );
}

#[crate::event]
pub(super) fn on_tree_row_tap(
    item: model!(ListItem),
    state: model!(StudioState),
    source_doc: model!(TextDocument),
    clock: res!(optional MonoClock),
    editors: query!(Entity, mut CodeEditor; with CodeEditorMarker;),
    trees: query!(mut ListSelection; with ExplorerTreeMarker;),
    commands: commands!(),
) -> bool {
    let now_ms = clock.as_deref().map(MonoClock::now_ms);
    let picked = state.tree_file_at(item.index());
    state.handle_tree_tap(item.index(), now_ms);
    if let Some(file_idx) = picked {
        let mut ed_opt = editors.into_iter().next();
        let mut tree_opt = trees.into_iter().next();
        switch_buffer(
            file_idx,
            false,
            state,
            source_doc,
            ed_opt.as_mut().map(|(e, ed)| (*e, &mut **ed)),
            tree_opt.as_deref_mut(),
            &mut commands,
        );
    }
    // Return `false` so `ListSelection` updates active focus on the tapped row.
    false
}

#[crate::event]
pub(super) fn on_tree_activated(
    ev: event!(ListActivated),
    state: model!(StudioState),
    source_doc: model!(TextDocument),
    clock: res!(optional MonoClock),
    editors: query!(Entity, mut CodeEditor; with CodeEditorMarker;),
    trees: query!(mut ListSelection; with ExplorerTreeMarker;),
    commands: commands!(),
) {
    let now_ms = clock.as_deref().map(MonoClock::now_ms);
    let picked = state.tree_file_at(ev.index);
    state.handle_tree_activate(ev.index, now_ms);
    if let Some(file_idx) = picked {
        let mut ed_opt = editors.into_iter().next();
        let mut tree_opt = trees.into_iter().next();
        switch_buffer(
            file_idx,
            true,
            state,
            source_doc,
            ed_opt.as_mut().map(|(e, ed)| (*e, &mut **ed)),
            tree_opt.as_deref_mut(),
            &mut commands,
        );
    }
}

#[crate::event]
pub(super) fn on_tree_expand(
    ev: event!(TreeExpandRequested),
    state: model!(StudioState),
    trees: query!(mut ListSelection; with ExplorerTreeMarker;),
) {
    let before = state.active_tree_row();
    state.handle_tree_nav_right(ev.index);
    let after = state.active_tree_row();
    if after != before {
        for mut sel in trees {
            let _ = sel.set_active(Some(ListKey::Index(after)));
        }
    }
}

#[crate::event]
pub(super) fn on_tree_collapse(
    ev: event!(TreeCollapseRequested),
    state: model!(StudioState),
    trees: query!(mut ListSelection; with ExplorerTreeMarker;),
) {
    let before = state.active_tree_row();
    state.handle_tree_nav_left(ev.index);
    let after = state.active_tree_row();
    if after != before {
        for mut sel in trees {
            let _ = sel.set_active(Some(ListKey::Index(after)));
        }
    }
}

#[crate::event]
pub(super) fn on_toggle_wrap(
    state: model!(StudioState),
    editors: query!(Entity; with CodeEditorMarker;),
    commands: commands!(),
) {
    state.toggle_wrap();
    let next = state.current_wrap();
    if let Some(entity) = editors.into_iter().next() {
        commands.code_editor(entity, CodeEditorCommand::SetWrap(next));
    }
}

#[crate::event]
pub(super) fn on_cycle_lines(
    state: model!(StudioState),
    editors: query!(Entity; with CodeEditorMarker;),
    commands: commands!(),
) {
    state.cycle_line_numbers();
    let next = state.current_line_numbers();
    if let Some(entity) = editors.into_iter().next() {
        commands.code_editor(entity, CodeEditorCommand::SetLineNumbers(next));
    }
}

#[crate::event]
pub(super) fn on_toggle_caret(
    state: model!(StudioState),
    carets: query!(mut TextInputCaret; with StudioCaretMarker;),
) {
    state.toggle_cursor_shape();
    let shape = state.current_cursor_shape();
    let is_block = shape == CursorShape::Block;
    for mut caret in carets {
        caret.shape = shape;
        caret.ime_enabled = !is_block;
    }
}

#[crate::event]
pub(super) fn on_toggle_find(
    state: model!(StudioState),
    source_doc: model!(TextDocument),
    keymap: res!(mut KeymapState),
    pending_focus: res!(mut PendingFocus),
    editors: query!(Entity, mut CodeEditor; with CodeEditorMarker;),
    find_inputs: query!(Entity; with FindInputMarker;),
    commands: commands!(),
) {
    let mut ed_opt = editors.into_iter().next();
    if state.find_open() {
        close_find_mode(
            state,
            &mut keymap,
            &mut pending_focus,
            ed_opt.as_mut().map(|(e, ed)| (*e, &mut **ed)),
            &mut commands,
        );
    } else {
        let input_entity = find_inputs.into_iter().next();
        open_find_mode(
            state,
            source_doc,
            &mut keymap,
            &mut pending_focus,
            ed_opt.as_mut().map(|(e, ed)| (*e, &mut **ed)),
            input_entity,
            &mut commands,
        );
    }
}

#[crate::event]
pub(super) fn on_close_find(
    state: model!(StudioState),
    keymap: res!(mut KeymapState),
    pending_focus: res!(mut PendingFocus),
    editors: query!(Entity, mut CodeEditor; with CodeEditorMarker;),
    commands: commands!(),
) {
    let mut ed_opt = editors.into_iter().next();
    close_find_mode(
        state,
        &mut keymap,
        &mut pending_focus,
        ed_opt.as_mut().map(|(e, ed)| (*e, &mut **ed)),
        &mut commands,
    );
}

#[crate::event]
pub(super) fn on_find_query_changed(
    state: model!(StudioState),
    find_doc: model!(TextDocument),
    source_doc: model!(TextDocument),
    editors: query!(Entity, mut CodeEditor; with CodeEditorMarker;),
    commands: commands!(),
) {
    let query = find_doc.read_str(|s| String::from(s));
    state.update_search(&query);
    let first_match = state.current_match_range();
    if let Some((ed_entity, mut ed)) = editors.into_iter().next() {
        commands.code_editor(
            ed_entity,
            CodeEditorCommand::SetSearch(SearchQuery::new(query)),
        );
        if let Some(m) = first_match {
            apply_search_jump(m, state, source_doc, ed_entity, &mut ed, &mut commands);
        }
    }
}

#[crate::event]
pub(super) fn on_find_next(
    state: model!(StudioState),
    source_doc: model!(TextDocument),
    editors: query!(Entity, mut CodeEditor; with CodeEditorMarker;),
    commands: commands!(),
) {
    state.step_search(1);
    if let Some(m) = state.current_match_range() {
        if let Some((ed_entity, mut ed)) = editors.into_iter().next() {
            apply_search_jump(m, state, source_doc, ed_entity, &mut ed, &mut commands);
        }
    }
}

#[crate::event]
pub(super) fn on_find_prev(
    state: model!(StudioState),
    source_doc: model!(TextDocument),
    editors: query!(Entity, mut CodeEditor; with CodeEditorMarker;),
    commands: commands!(),
) {
    state.step_search(-1);
    if let Some(m) = state.current_match_range() {
        if let Some((ed_entity, mut ed)) = editors.into_iter().next() {
            apply_search_jump(m, state, source_doc, ed_entity, &mut ed, &mut commands);
        }
    }
}

#[crate::event]
pub(super) fn on_editor_undo(
    editors: query!(Entity; with CodeEditorMarker;),
    commands: commands!(),
) {
    if let Some(entity) = editors.into_iter().next() {
        commands.code_editor(entity, CodeEditorCommand::Undo);
    }
}

#[crate::event]
pub(super) fn on_editor_redo(
    editors: query!(Entity; with CodeEditorMarker;),
    commands: commands!(),
) {
    if let Some(entity) = editors.into_iter().next() {
        commands.code_editor(entity, CodeEditorCommand::Redo);
    }
}

#[crate::event]
pub(super) fn on_editor_comment(
    editors: query!(Entity; with CodeEditorMarker;),
    commands: commands!(),
) {
    if let Some(entity) = editors.into_iter().next() {
        commands.code_editor(entity, CodeEditorCommand::ToggleLineComment);
    }
}

#[crate::event]
pub(super) fn on_editor_changed(
    _ev: event!(CodeEditorChanged),
    state: model!(StudioState),
    source_doc: model!(TextDocument),
    editors: query!(Entity, CodeEditor; with CodeEditorMarker;),
    commands: commands!(),
) {
    let Some((ed_entity, ed)) = editors.into_iter().next() else {
        return;
    };
    let cursor_byte = ed.selections().primary().cursor;
    source_doc.read_str(|s| state.on_buffer_edited(s, cursor_byte));
    let diags = state.active_diagnostics();
    commands.code_editor(ed_entity, CodeEditorCommand::SetDiagnostics(diags));
}

#[crate::event]
pub(super) fn on_editor_cursor_moved(
    _ev: event!(CodeEditorCursorMoved),
    state: model!(StudioState),
    source_doc: model!(TextDocument),
    editors: query!(CodeEditor; with CodeEditorMarker;),
) {
    let Some(ed) = editors.into_iter().next() else {
        return;
    };
    let cursor_byte = ed.selections().primary().cursor;
    source_doc.read_str(|s| state.update_cursor(s, cursor_byte));
}

#[crate::event]
pub(super) fn on_studio_keymap(
    ev: event!(KeymapTriggered),
    state: model!(StudioState),
    source_doc: model!(TextDocument),
    keymap: res!(mut KeymapState),
    pending_focus: res!(mut PendingFocus),
    editors: query!(Entity, mut CodeEditor; with CodeEditorMarker;),
    find_inputs: query!(Entity; with FindInputMarker;),
    commands: commands!(),
) {
    let mut ed_opt = editors.into_iter().next();
    match ev.action {
        "studio.find" => {
            let input_entity = find_inputs.into_iter().next();
            open_find_mode(
                state,
                source_doc,
                &mut keymap,
                &mut pending_focus,
                ed_opt.as_mut().map(|(e, ed)| (*e, &mut **ed)),
                input_entity,
                &mut commands,
            );
        }
        "find.close" => {
            close_find_mode(
                state,
                &mut keymap,
                &mut pending_focus,
                ed_opt.as_mut().map(|(e, ed)| (*e, &mut **ed)),
                &mut commands,
            );
        }
        "studio.save" => {
            state.mark_active_saved();
            if let Some((ed_entity, _)) = ed_opt {
                commands.code_editor(ed_entity, CodeEditorCommand::MarkSaved);
            }
        }
        "studio.explorer" => {
            state.toggle_explorer();
        }
        "studio.wrap" => {
            state.toggle_wrap();
            let next = state.current_wrap();
            if let Some((ed_entity, _)) = ed_opt {
                commands.code_editor(ed_entity, CodeEditorCommand::SetWrap(next));
            }
        }
        _ => {}
    }
}
