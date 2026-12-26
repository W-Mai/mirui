//! Typed `#[event]` callbacks for global shortcuts, keymap chords, editor commands, and autocomplete.

use mirui::app::plugins::KeymapTriggered;
use mirui::input::event::input::{KEY_ESCAPE, KEY_RETURN, KEY_TAB, Key, PhysicalKey};
use mirui::prelude::*;
use mirui::ui::text_input::{CursorShape, TextInputCaret};
use mirui::ui::widgets::code_editor::{
    Changed as CodeEditorChanged, CursorMoved as CodeEditorCursorMoved, EditorCursor, SelectionSet,
};
use mirui::ui::widgets::switch::Toggled as SwitchToggled;
use mirui::ui::widgets::{TabKey, TextDocument, TextEditing};

use crate::analyzer::analyze_rust_source;
use crate::state::WorkbenchState;

#[component]
pub(crate) struct CodeInput;

#[component]
pub(crate) struct TaskInput;

#[event]
pub(crate) fn toggle_caret(
    state: model!(WorkbenchState),
    rows: query!(mut TextInputCaret; with CodeInput;),
    code_carets: query!(mut TextInputCaret; with CodeEditor;),
) {
    state.toggle_cursor_shape();
    let block = state.block_cursor();
    let shape = if block {
        CursorShape::Block
    } else {
        CursorShape::Bar
    };
    for mut caret in rows {
        caret.shape = shape;
        caret.ime_enabled = !block;
    }
    for mut caret in code_carets {
        caret.shape = shape;
        caret.ime_enabled = !block;
    }
}

#[event]
pub(crate) fn modal_toggle_caret(
    state: model!(WorkbenchState),
    rows: query!(mut TextInputCaret; with CodeInput;),
    code_carets: query!(mut TextInputCaret; with CodeEditor;),
) {
    state.toggle_cursor_shape();
    let block = state.block_cursor();
    let shape = if block {
        CursorShape::Block
    } else {
        CursorShape::Bar
    };
    for mut caret in rows {
        caret.shape = shape;
        caret.ime_enabled = !block;
    }
    for mut caret in code_carets {
        caret.shape = shape;
        caret.ime_enabled = !block;
    }
    state.close_modal();
}

#[event]
pub(crate) fn toggle_tab_key(
    toggled: event!(SwitchToggled),
    state: model!(WorkbenchState),
    rows: query!(mut TextEditing; with CodeInput;),
) {
    state.set_tab_insert(toggled.now);
    let mode = if toggled.now {
        TabKey::Insert
    } else {
        TabKey::Focus
    };
    for mut editing in rows {
        editing.set_tab_key(mode);
    }
}

#[event]
pub(crate) fn cycle_theme(state: model!(WorkbenchState), commands: commands!()) {
    state.next_theme();
    commands.set_theme(state.active_theme());
}

#[event]
pub(crate) fn modal_cycle_theme(state: model!(WorkbenchState), commands: commands!()) {
    state.next_theme();
    commands.set_theme(state.active_theme());
    state.close_modal();
}

#[event]
pub(crate) fn add_task_from_input(
    state: model!(WorkbenchState),
    task_doc: model!(TextDocument),
    rows: query!(mut TextEditing; with TaskInput;),
) {
    let text = task_doc.read(|slice| slice.chars().collect::<String>());
    if text.trim().is_empty() {
        return;
    }
    state.add_task_text(text);
    for mut editing in rows {
        let _ = editing.set_text("");
    }
}

#[event]
pub(crate) fn global_shortcuts(
    key: event!(Key),
    state: model!(WorkbenchState),
    editors: query!(TextEditing),
    code_editors: query!(CodeEditor),
    commands: commands!(),
) -> bool {
    if !key.pressed {
        return false;
    }
    let mods = key.modifiers.unwrap_or_default();
    if mods.control || mods.alt || mods.meta {
        return false;
    }

    // Esc always closes an open modal first.
    if state.modal_open() && (key.code == KEY_ESCAPE || key.physical == Some(PhysicalKey::Escape)) {
        state.close_modal();
        return true;
    }

    // Do not hijack printable keys while typing in a focused TextInput/CodeEditor or inside a modal.
    if state.modal_open() {
        return false;
    }
    for ed in editors {
        if ed.focused() {
            return false;
        }
    }
    for ed in code_editors {
        if ed.focused() {
            return false;
        }
    }

    match char::from_u32(key.code) {
        Some('1') => {
            state.select_tab(0);
            true
        }
        Some('2') => {
            state.select_tab(1);
            true
        }
        Some('3') => {
            state.select_tab(2);
            true
        }
        Some('p' | 'P') => {
            state.open_modal();
            true
        }
        Some('r' | 'R') => {
            state.toggle_live_stream();
            true
        }
        Some('s' | 'S') => {
            state.inject_spike();
            true
        }
        Some('t' | 'T') => {
            state.next_theme();
            commands.set_theme(state.active_theme());
            true
        }
        _ => false,
    }
}

#[event]
pub(crate) fn on_keymap_action(
    ev: event!(KeymapTriggered),
    state: model!(WorkbenchState),
    editors: query!(TextEditing),
    code_editors: query!(CodeEditor),
) {
    if state.modal_open() {
        return;
    }
    for ed in editors {
        if ed.focused() {
            return;
        }
    }
    for ed in code_editors {
        if ed.focused() {
            return;
        }
    }
    match ev.action {
        "tab.telemetry" => state.select_tab(0),
        "tab.code" => state.select_tab(1),
        "tab.tasks" => state.select_tab(2),
        "modal.palette" => state.open_modal(),
        _ => {}
    }
}

#[event]
pub(crate) fn code_editor_toggle_wrap(editors: query!(Entity, CodeEditor), commands: commands!()) {
    if let Some((entity, ed)) = editors.into_iter().next() {
        let next = match ed.config.wrap {
            CodeWrap::None => CodeWrap::Viewport,
            CodeWrap::Viewport | CodeWrap::Column(_) => CodeWrap::None,
        };
        commands.code_editor(entity, CodeEditorCommand::SetWrap(next));
    }
}

#[event]
pub(crate) fn code_editor_cycle_lines(editors: query!(Entity, CodeEditor), commands: commands!()) {
    if let Some((entity, ed)) = editors.into_iter().next() {
        let next = match ed.config.gutter.line_numbers {
            LineNumberMode::Absolute => LineNumberMode::Relative,
            LineNumberMode::Relative => LineNumberMode::Hybrid,
            LineNumberMode::Hybrid | LineNumberMode::None => LineNumberMode::Absolute,
        };
        commands.code_editor(entity, CodeEditorCommand::SetLineNumbers(next));
    }
}

#[event]
pub(crate) fn code_editor_undo(editors: query!(Entity, CodeEditor), commands: commands!()) {
    if let Some((entity, _)) = editors.into_iter().next() {
        commands.code_editor(entity, CodeEditorCommand::Undo);
    }
}

#[event]
pub(crate) fn code_editor_redo(editors: query!(Entity, CodeEditor), commands: commands!()) {
    if let Some((entity, _)) = editors.into_iter().next() {
        commands.code_editor(entity, CodeEditorCommand::Redo);
    }
}

#[event]
pub(crate) fn code_editor_comment(editors: query!(Entity, CodeEditor), commands: commands!()) {
    if let Some((entity, _)) = editors.into_iter().next() {
        commands.code_editor(entity, CodeEditorCommand::ToggleLineComment);
    }
}

#[event]
pub(crate) fn code_editor_save(editors: query!(Entity, CodeEditor), commands: commands!()) {
    if let Some((entity, _)) = editors.into_iter().next() {
        commands.code_editor(entity, CodeEditorCommand::MarkSaved);
    }
}

#[event]
pub(crate) fn on_editor_changed(
    ev: event!(CodeEditorChanged),
    state: model!(WorkbenchState),
    source_doc: model!(TextDocument),
    editors: query!(Entity, CodeEditor),
    commands: commands!(),
) {
    let Some((entity, ed)) = editors.into_iter().next() else {
        return;
    };
    let cursor_byte = ed.selections().primary().cursor;
    let src = source_doc.read_str(|s| String::from(s));
    let analysis = analyze_rust_source(&src);
    commands.code_editor(
        entity,
        CodeEditorCommand::SetDiagnostics(analysis.diagnostics.clone()),
    );
    commands.code_editor(
        entity,
        CodeEditorCommand::SetGutterMarks(analysis.gutter_marks.clone()),
    );
    state.record_analysis(&src, analysis, cursor_byte, Some(ev.revision), true, false);
}

#[event]
pub(crate) fn on_editor_cursor_moved(
    _ev: event!(CodeEditorCursorMoved),
    state: model!(WorkbenchState),
    source_doc: model!(TextDocument),
    editors: query!(CodeEditor),
) {
    let Some(ed) = editors.into_iter().next() else {
        return;
    };
    let cursor_byte = ed.selections().primary().cursor;
    let src = source_doc.read_str(|s| String::from(s));
    state.update_cursor_hover(&src, cursor_byte);
}

#[event]
pub(crate) fn trigger_manual_completion(
    state: model!(WorkbenchState),
    source_doc: model!(TextDocument),
    editors: query!(Entity, CodeEditor),
    commands: commands!(),
) {
    let Some((entity, ed)) = editors.into_iter().next() else {
        return;
    };
    let cursor_byte = ed.selections().primary().cursor;
    let src = source_doc.read_str(|s| String::from(s));
    let analysis = analyze_rust_source(&src);
    commands.code_editor(
        entity,
        CodeEditorCommand::SetDiagnostics(analysis.diagnostics.clone()),
    );
    commands.code_editor(
        entity,
        CodeEditorCommand::SetGutterMarks(analysis.gutter_marks.clone()),
    );
    state.record_analysis(&src, analysis, cursor_byte, None, true, true);
    commands.focus(entity);
}

#[event]
pub(crate) fn toggle_lsp_hover(
    state: model!(WorkbenchState),
    source_doc: model!(TextDocument),
    editors: query!(Entity, CodeEditor),
    commands: commands!(),
) {
    if let Some((entity, ed)) = editors.into_iter().next() {
        let cursor_byte = ed.selections().primary().cursor;
        let src = source_doc.read_str(|s| String::from(s));
        let analysis = analyze_rust_source(&src);
        commands.code_editor(
            entity,
            CodeEditorCommand::SetDiagnostics(analysis.diagnostics.clone()),
        );
        commands.code_editor(
            entity,
            CodeEditorCommand::SetGutterMarks(analysis.gutter_marks.clone()),
        );
        state.record_analysis(&src, analysis, cursor_byte, None, false, false);
    }
    state.toggle_popover();
}

#[event]
pub(crate) fn accept_completion_at(
    state: model!(WorkbenchState),
    source_doc: model!(TextDocument),
    idx: usize,
    editors: query!(Entity, mut CodeEditor),
    commands: commands!(),
) {
    let Some((entity, mut ed)) = editors.into_iter().next() else {
        return;
    };
    let next_rev = source_doc.revision().saturating_add(1);
    if let Some((start, end, insert_text, label)) = state.peek_completion_choice(Some(idx)) {
        state.finish_completion(label, next_rev);
        ed.set_selections(SelectionSet::single(EditorCursor::new(start, end)));
        commands.code_editor(entity, CodeEditorCommand::InsertText(insert_text));
        commands.focus(entity);
    }
}

#[event]
pub(crate) fn editor_completion_key(
    ev: event!(Key),
    state: model!(WorkbenchState),
    source_doc: model!(TextDocument),
    editors: query!(Entity, mut CodeEditor),
    commands: commands!(),
) -> bool {
    let mods = ev.modifiers.unwrap_or_default();
    let is_ctrl_space = mods.control
        && !mods.alt
        && !mods.meta
        && (ev.physical == Some(PhysicalKey::Space) || ev.code == 0 || ev.code == b' ' as u32);
    if is_ctrl_space {
        if ev.pressed
            && let Some((entity, ed)) = editors.into_iter().next()
        {
            let cursor_byte = ed.selections().primary().cursor;
            let src = source_doc.read_str(|s| String::from(s));
            let analysis = analyze_rust_source(&src);
            commands.code_editor(
                entity,
                CodeEditorCommand::SetDiagnostics(analysis.diagnostics.clone()),
            );
            commands.code_editor(
                entity,
                CodeEditorCommand::SetGutterMarks(analysis.gutter_marks.clone()),
            );
            state.record_analysis(&src, analysis, cursor_byte, None, true, true);
        }
        return true;
    }

    if !state.completion_open() {
        return false;
    }

    let is_down = ev.physical == Some(PhysicalKey::ArrowDown)
        || (mods.control && !mods.alt && ev.physical == Some(PhysicalKey::KeyN));
    let is_up = ev.physical == Some(PhysicalKey::ArrowUp)
        || (mods.control && !mods.alt && ev.physical == Some(PhysicalKey::KeyP));
    let is_accept = matches!(
        (ev.physical, ev.code),
        (Some(PhysicalKey::Enter | PhysicalKey::Tab), _) | (_, KEY_RETURN | KEY_TAB)
    ) && !mods.control
        && !mods.alt
        && !mods.meta;
    let is_esc = ev.physical == Some(PhysicalKey::Escape) || ev.code == KEY_ESCAPE;

    if !ev.pressed {
        return is_down || is_up || is_accept || is_esc;
    }

    if is_down {
        state.step_completion(1);
        return true;
    }
    if is_up {
        state.step_completion(-1);
        return true;
    }
    if is_esc {
        state.close_completion();
        return true;
    }
    if is_accept {
        if let Some((entity, mut ed)) = editors.into_iter().next() {
            let next_rev = source_doc.revision().saturating_add(1);
            if let Some((start, end, insert_text, label)) = state.peek_completion_choice(None) {
                state.finish_completion(label, next_rev);
                ed.set_selections(SelectionSet::single(EditorCursor::new(start, end)));
                commands.code_editor(entity, CodeEditorCommand::InsertText(insert_text));
            }
        }
        return true;
    }
    false
}

#[event]
pub(crate) fn quit_app(commands: commands!()) {
    commands.request_exit();
}
