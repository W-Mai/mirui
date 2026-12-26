//! Keyboard, IME, pointer, clipboard, and [`CodeEditorCommand`] interaction for [`CodeEditor`].

mod commands;
mod editing;
mod lines;
mod motion;

use alloc::string::String;
use alloc::vec::Vec;

use crate::core::history::HistoryLimits;
use crate::core::model::{BindType, ModelHandle};
use crate::ecs::{Entity, MonoClock};
use crate::input::event::focus::{FocusState, Focusable};
use crate::input::event::gesture::{DragCancel, DragEnd, DragMove, DragStart, Tap};
use crate::input::event::input::{
    KEY_A, KEY_BACKSPACE, KEY_DELETE, KEY_END, KEY_ESCAPE, KEY_HOME, KEY_LEFT, KEY_RETURN,
    KEY_RIGHT, KEY_TAB, Key, KeyModifiers, PhysicalKey, TextCommitted,
};
use crate::input::event::scroll::{ScrollAxis, ScrollConfig, ScrollOffset, TouchAction};
use crate::types::Point;
use crate::ui::clipboard::{
    ClipboardData, ClipboardError, CopySelection, CutSelection, InspectSelection, PasteSelection,
    SelectionState,
};
use crate::ui::dirty::Dirty;
use crate::ui::selection::{RequestError, SelectAll};
use crate::ui::text_input::{CompositionEnded, CompositionUpdated, TextInputCaret};
use crate::ui::widgets::text_document::TextDocument;
use crate::ui::widgets::text_editing::CursorBlinkPhase;
use crate::ui::{ComputedRect, Parent};

use super::selection::{EditorCursor, word_range_at};
use super::{Changed, CodeEditor, CursorMoved, EditorInputMode, LineEnding, PreeditState};

pub(crate) use commands::apply_command_on_editor;
use commands::{run_redo, run_undo};
use editing::{
    collect_selected_text, delete_backward, delete_forward, delete_selected_or_lines,
    insert_newline_auto_indent, insert_text_at_cursors, paste_text_at_cursors,
};
use lines::{indent_or_outdent, move_selected_lines, toggle_line_comment};
use motion::{
    add_cursor_vertical, compute_reveal_scroll, hit_test_point, move_home_end, move_horizontal,
    move_vertical, page_rows, select_all, select_next_occurrence,
};

struct ClipboardContext {
    document: Option<<TextDocument as BindType>::Shared>,
    content_rev: u64,
    selections: Vec<(usize, usize)>,
    preedit_gen: u64,
}

impl PartialEq for ClipboardContext {
    fn eq(&self, other: &Self) -> bool {
        self.content_rev == other.content_rev
            && self.preedit_gen == other.preedit_gen
            && self.selections == other.selections
            && match (&self.document, &other.document) {
                (Some(left), Some(right)) => left.access().same_identity(right.access()),
                (None, None) => true,
                _ => false,
            }
    }
}

impl Eq for ClipboardContext {}

#[crate::event]
pub(super) fn attach(entity: entity!(), editors: query!(mut CodeEditor), commands: commands!()) {
    let Some(mut editor) = editors.get(entity) else {
        return;
    };
    if !editor.usable_by(crate::core::reactive::current_world_id()) {
        return;
    }
    // Automatically enable bounded Undo/Redo history on the bound document if not already active.
    if !editor.read_document(TextDocument::has_history) {
        editor.mutate_document(|doc| doc.enable_history(HistoryLimits::EDITOR_DEFAULT));
    }
    let detected = editor.read(LineEnding::detect);
    {
        let mut rt = editor.runtime.borrow_mut();
        if !rt.line_ending_detected {
            rt.line_ending_detected = true;
            if let Some(le) = detected {
                drop(rt);
                editor.config.line_ending = le;
            }
        }
    }
    editor.sync_runtime();
    // Install runtime companion components in a single deferred record so view attach stays well
    // within the default CommandCapacity budget (including in dynamic MRVM modules).
    commands.apply(entity, (), |world, e, ()| {
        if !world.has::<Focusable>(e) {
            world.insert(e, Focusable);
        }
        if !world.has::<TouchAction>(e) {
            world.insert(e, TouchAction::PanY);
        }
        if !world.has::<TextInputCaret>(e) {
            world.insert(e, TextInputCaret::default());
        }
        if !world.has::<crate::ui::text_input::LiveCaretProvider>(e) {
            world.insert(
                e,
                crate::ui::text_input::LiveCaretProvider(super::geometry::live_caret_rect),
            );
        }
        if !world.has::<ScrollConfig>(e) {
            crate::ui::view::attach_component(
                world,
                e,
                ScrollConfig {
                    direction: ScrollAxis::Both,
                    elastic: false,
                    keyboard: false,
                    ..ScrollConfig::default()
                },
            );
        }
        if !world.has::<ScrollOffset>(e) {
            world.insert(e, ScrollOffset::default());
        }
        if !world.has::<crate::input::event::scroll::VirtualScrollMetrics>(e) {
            world.insert(
                e,
                crate::input::event::scroll::VirtualScrollMetrics(super::geometry::scroll_metrics),
            );
        }
        if !world.has::<crate::ui::HitTarget>(e) {
            world.insert(e, crate::ui::HitTarget);
        }
        Ok(())
    });
}

#[crate::system(expect = CodeEditor)]
pub(super) fn sync_caret_and_blink(
    editors: query!(Entity, CodeEditor, mut TextInputCaret, mut ScrollOffset),
    focus: res!(optional FocusState),
    clock: res!(optional MonoClock),
    phase: res!(optional CursorBlinkPhase),
    commands: commands!(),
) {
    let world_id = crate::core::reactive::current_world_id();
    let focused_entity = focus.as_deref().and_then(|f| f.focused);
    let next_phase = clock
        .as_deref()
        .is_none_or(|c| (c.now_ns() / 500_000_000) % 2 == 0);
    let phase_changed = phase.as_deref().is_none_or(|p| p.0 != next_phase);
    if phase_changed {
        commands.insert_resource(CursorBlinkPhase(next_phase));
    }
    for (entity, editor, mut caret, mut scroll) in editors {
        if !editor.usable_by(world_id) {
            continue;
        }
        editor.sync_runtime();
        let mut rt = editor.runtime.borrow_mut();
        let is_focused = focused_entity == Some(entity);
        let blink_dirty = is_focused && caret.blinking && phase_changed;
        if rt.focused != is_focused || blink_dirty {
            rt.focused = is_focused;
            commands.insert(entity, Dirty);
        }
        if rt.scroll_extents_dirty {
            rt.scroll_extents_dirty = false;
            commands.insert(entity, Dirty);
        }

        // Apply pending reveal-primary-cursor or wrap-resize anchor scroll.
        if let Some(pending) = rt.pending_scroll.take() {
            if *scroll != pending {
                *scroll = pending;
                rt.last_scroll = pending;
                commands.insert(entity, Dirty);
            }
        } else if rt.pending_reveal {
            rt.pending_reveal = false;
            let next_scroll = compute_reveal_scroll(editor, &rt, *scroll);
            if next_scroll != *scroll {
                *scroll = next_scroll;
                rt.last_scroll = next_scroll;
                commands.insert(entity, Dirty);
            }
        }

        if caret.rect != rt.last_caret_rect {
            caret.rect = rt.last_caret_rect;
        }
    }
}

#[inline]
fn now_ms(clock: Option<&MonoClock>) -> Option<u64> {
    clock.map(|c| c.now_ns() / 1_000_000)
}

#[inline]
fn is_primary_mod(mods: KeyModifiers) -> bool {
    mods.control || mods.meta
}

#[inline]
fn clear_preedit(rt: &mut super::EditorRuntime) {
    if rt.preedit.take().is_some() {
        rt.preedit_gen = rt.preedit_gen.wrapping_add(1);
    }
}

#[crate::event]
pub(super) fn select_all_request(
    node: entity!(),
    _ev: event!(SelectAll),
    editors: query!(mut CodeEditor),
    commands: commands!(),
) -> Result<(), RequestError> {
    let mut editor = editors.get(node).ok_or(RequestError::Unavailable)?;
    if !editor.usable_by(crate::core::reactive::current_world_id()) {
        return Err(RequestError::Unavailable);
    }
    editor.sync_runtime();
    select_all(&mut editor);
    finish_editor_mutation(node, &editor, false, true, &mut commands);
    Ok(())
}

#[crate::event]
pub(super) fn key(
    node: entity!(),
    ev: event!(Key),
    editors: query!(mut CodeEditor),
    focus: res!(optional FocusState),
    clock: res!(optional MonoClock),
    commands: commands!(),
) -> bool {
    if focus.as_deref().and_then(|f| f.focused) != Some(node) {
        return false;
    }
    let Some(mut editor) = editors.get(node) else {
        return false;
    };
    if !editor.usable_by(crate::core::reactive::current_world_id()) {
        return false;
    }
    if editor.config.input_mode == EditorInputMode::Custom {
        return false;
    }

    let read_only = editor.config.input_mode == EditorInputMode::ReadOnly;
    let mods = ev.modifiers.unwrap_or_default();
    let primary_mod = is_primary_mod(mods);
    let shift = mods.shift;
    let alt = mods.alt;
    let text_entry = ev.physical.is_some_and(PhysicalKey::is_text_entry);

    if !ev.pressed {
        let is_nav = matches!(
            (ev.physical, ev.code),
            (
                Some(
                    PhysicalKey::ArrowLeft
                        | PhysicalKey::ArrowRight
                        | PhysicalKey::ArrowUp
                        | PhysicalKey::ArrowDown
                        | PhysicalKey::Home
                        | PhysicalKey::End
                        | PhysicalKey::PageUp
                        | PhysicalKey::PageDown
                ),
                _
            ) | (_, KEY_LEFT | KEY_RIGHT | KEY_HOME | KEY_END)
        );
        let is_edit = !read_only
            && (matches!(
                (ev.physical, ev.code),
                (Some(PhysicalKey::Backspace | PhysicalKey::Delete), _)
                    | (_, KEY_BACKSPACE | KEY_DELETE)
            ) || (!primary_mod
                && !alt
                && matches!(
                    (ev.physical, ev.code),
                    (Some(PhysicalKey::Enter), _) | (_, KEY_RETURN)
                ))
                || (!primary_mod
                    && !alt
                    && matches!(
                        (ev.physical, ev.code),
                        (Some(PhysicalKey::Tab), _) | (_, KEY_TAB)
                    ))
                || (text_entry && !primary_mod && !alt));
        let is_shortcut = primary_mod
            && !alt
            && matches!(
                (ev.physical, ev.code),
                (Some(PhysicalKey::KeyA | PhysicalKey::KeyD), _) | (_, KEY_A)
            )
            || (!read_only
                && primary_mod
                && !alt
                && matches!(
                    ev.physical,
                    Some(PhysicalKey::KeyZ | PhysicalKey::KeyY | PhysicalKey::Slash)
                ));
        return is_nav || is_edit || is_shortcut;
    }

    editor.sync_runtime();
    let ts = now_ms(clock.as_deref());

    let mut handled = false;
    let mut doc_changed = false;
    let mut cursor_changed = false;

    if primary_mod && !alt {
        match (ev.physical, ev.code) {
            (Some(PhysicalKey::KeyA), _) | (_, KEY_A) => {
                select_all(&mut editor);
                handled = true;
                cursor_changed = true;
            }
            (Some(PhysicalKey::KeyZ), _) if !read_only => {
                if shift {
                    doc_changed = run_redo(&mut editor);
                } else {
                    doc_changed = run_undo(&mut editor);
                }
                cursor_changed = doc_changed;
                handled = true;
            }
            (Some(PhysicalKey::KeyY), _) if !read_only => {
                doc_changed = run_redo(&mut editor);
                cursor_changed = doc_changed;
                handled = true;
            }
            (Some(PhysicalKey::KeyD), _) => {
                cursor_changed = select_next_occurrence(&mut editor);
                handled = true;
            }
            (Some(PhysicalKey::Slash), _) if !read_only => {
                doc_changed = toggle_line_comment(&mut editor, ts);
                cursor_changed = doc_changed;
                handled = true;
            }
            _ => {}
        }
    }

    if !handled {
        match (ev.physical, ev.code) {
            (Some(PhysicalKey::ArrowLeft), _) | (_, KEY_LEFT) => {
                move_horizontal(&mut editor, false, primary_mod || alt, shift);
                handled = true;
                cursor_changed = true;
            }
            (Some(PhysicalKey::ArrowRight), _) | (_, KEY_RIGHT) => {
                move_horizontal(&mut editor, true, primary_mod || alt, shift);
                handled = true;
                cursor_changed = true;
            }
            (Some(PhysicalKey::ArrowUp), _) => {
                if alt && shift {
                    cursor_changed = add_cursor_vertical(&mut editor, false);
                } else if alt && !read_only {
                    doc_changed = move_selected_lines(&mut editor, false, ts);
                    cursor_changed = doc_changed;
                } else {
                    move_vertical(&mut editor, -1, shift);
                    cursor_changed = true;
                }
                handled = true;
            }
            (Some(PhysicalKey::ArrowDown), _) => {
                if alt && shift {
                    cursor_changed = add_cursor_vertical(&mut editor, true);
                } else if alt && !read_only {
                    doc_changed = move_selected_lines(&mut editor, true, ts);
                    cursor_changed = doc_changed;
                } else {
                    move_vertical(&mut editor, 1, shift);
                    cursor_changed = true;
                }
                handled = true;
            }
            (Some(PhysicalKey::Home), _) | (_, KEY_HOME) => {
                move_home_end(&mut editor, true, primary_mod, shift);
                handled = true;
                cursor_changed = true;
            }
            (Some(PhysicalKey::End), _) | (_, KEY_END) => {
                move_home_end(&mut editor, false, primary_mod, shift);
                handled = true;
                cursor_changed = true;
            }
            (Some(PhysicalKey::PageUp), _) => {
                let page = page_rows(&editor);
                move_vertical(&mut editor, -page, shift);
                handled = true;
                cursor_changed = true;
            }
            (Some(PhysicalKey::PageDown), _) => {
                let page = page_rows(&editor);
                move_vertical(&mut editor, page, shift);
                handled = true;
                cursor_changed = true;
            }
            (Some(PhysicalKey::Backspace), _) | (_, KEY_BACKSPACE) if !read_only => {
                doc_changed = delete_backward(&mut editor, primary_mod || alt, ts);
                cursor_changed = doc_changed;
                handled = true;
            }
            (Some(PhysicalKey::Delete), _) | (_, KEY_DELETE) if !read_only => {
                doc_changed = delete_forward(&mut editor, primary_mod || alt, ts);
                cursor_changed = doc_changed;
                handled = true;
            }
            (Some(PhysicalKey::Enter), _) | (_, KEY_RETURN)
                if !read_only && !primary_mod && !alt =>
            {
                doc_changed = insert_newline_auto_indent(&mut editor, ts);
                cursor_changed = doc_changed;
                handled = true;
            }
            (Some(PhysicalKey::Tab), _) | (_, KEY_TAB) if !read_only && !primary_mod && !alt => {
                if shift {
                    doc_changed = indent_or_outdent(&mut editor, false, ts);
                } else {
                    doc_changed = indent_or_outdent(&mut editor, true, ts);
                }
                cursor_changed = doc_changed;
                handled = true;
            }
            (Some(PhysicalKey::Escape), _) | (_, KEY_ESCAPE)
                if editor.runtime.borrow().selections.is_multi() =>
            {
                editor.runtime.borrow_mut().selections.collapse_to_primary();
                handled = true;
                cursor_changed = true;
            }
            _ => {
                // Consume unmodified text-entry keys in Standard mode (matching `TextEditing`) so
                // typing never leaks into `KeymapPlugin` chords or global single-key shortcuts.
                if !read_only && text_entry && !primary_mod && !alt {
                    return true;
                }
            }
        }
    }

    if handled {
        commands.insert_resource(CursorBlinkPhase(true));
        {
            let mut rt = editor.runtime.borrow_mut();
            clear_preedit(&mut rt);
            rt.pending_reveal = true;
        }
        finish_editor_mutation(node, &editor, doc_changed, cursor_changed, &mut commands);
    }
    handled
}

#[crate::event]
pub(super) fn committed(
    node: entity!(),
    ev: event!(TextCommitted),
    editors: query!(mut CodeEditor),
    focus: res!(optional FocusState),
    clock: res!(optional MonoClock),
    commands: commands!(),
) -> bool {
    if focus.as_deref().and_then(|f| f.focused) != Some(node) {
        return false;
    }
    let Some(mut editor) = editors.get(node) else {
        return false;
    };
    if !editor.usable_by(crate::core::reactive::current_world_id()) {
        return false;
    }
    if editor.config.input_mode != EditorInputMode::Standard {
        return false;
    }
    let text = ev.text();
    if text.is_empty() {
        return false;
    }
    editor.sync_runtime();
    clear_preedit(&mut editor.runtime.borrow_mut());
    let ts = now_ms(clock.as_deref());
    let changed = insert_text_at_cursors(&mut editor, text, ts);
    commands.insert_resource(CursorBlinkPhase(true));
    editor.runtime.borrow_mut().pending_reveal = true;
    finish_editor_mutation(node, &editor, changed, changed, &mut commands);
    true
}

#[crate::event]
pub(super) fn preedit(
    node: entity!(),
    ev: event!(CompositionUpdated),
    editors: query!(CodeEditor),
    commands: commands!(),
) {
    let Some(editor) = editors.get(node) else {
        return;
    };
    if !editor.usable_by(crate::core::reactive::current_world_id()) {
        return;
    }
    if editor.config.input_mode != EditorInputMode::Standard {
        return;
    }
    let mut rt = editor.runtime.borrow_mut();
    rt.preedit = Some(PreeditState {
        text: String::from(ev.text()),
    });
    rt.preedit_gen = rt.preedit_gen.wrapping_add(1);
    commands.insert(node, Dirty);
}

#[crate::event]
pub(super) fn composition_ended(
    node: entity!(),
    _ev: event!(CompositionEnded),
    editors: query!(CodeEditor),
    commands: commands!(),
) {
    let Some(editor) = editors.get(node) else {
        return;
    };
    if !editor.usable_by(crate::core::reactive::current_world_id()) {
        return;
    }
    let mut rt = editor.runtime.borrow_mut();
    if rt.preedit.take().is_some() {
        rt.preedit_gen = rt.preedit_gen.wrapping_add(1);
        commands.insert(node, Dirty);
    }
}

#[crate::event]
pub(super) fn tap(
    node: entity!(),
    ev: event!(Tap),
    editors: query!(mut CodeEditor, optional ComputedRect),
    parents: query!(Parent),
    scrolls: query!(ScrollOffset),
    clock: res!(optional MonoClock),
    commands: commands!(),
) -> bool {
    let Some((mut editor, rect_opt)) = editors.get(node) else {
        return false;
    };
    if !editor.usable_by(crate::core::reactive::current_world_id()) {
        return false;
    }
    let Some(rect) = rect_opt.map(|r| r.0) else {
        return false;
    };
    editor.sync_runtime();
    let (local_x, local_y) = super::super::cell_helpers::tap_local_point(
        node,
        rect,
        ev.x,
        ev.y,
        &|e| parents.get(e).map(|p| p.0),
        &|e| scrolls.get(e).copied(),
    );
    let abs_pt = Point::new(rect.x + local_x, rect.y + local_y);
    let Some(offset) = hit_test_point(&editor, abs_pt) else {
        return false;
    };

    // Detect double-click (word) and triple-click (line) when a monotonic clock is available.
    let click_count = {
        let mut rt = editor.runtime.borrow_mut();
        clear_preedit(&mut rt);
        if let Some(now) = now_ms(clock.as_deref()) {
            let next = match rt.last_tap_ms {
                Some((prev_off, prev_ms))
                    if prev_off == offset && now.saturating_sub(prev_ms) <= 450 =>
                {
                    (rt.last_tap_count % 3) + 1
                }
                _ => 1,
            };
            rt.last_tap_ms = Some((offset, now));
            rt.last_tap_count = next;
            next
        } else {
            rt.last_tap_ms = None;
            rt.last_tap_count = 1;
            1
        }
    };

    let next_cursor = match click_count {
        2 => {
            let range = editor.read(|doc| word_range_at(doc, offset));
            EditorCursor::new(range.start, range.end)
        }
        3 => {
            let range = editor.read(|doc| {
                let l = doc.byte_to_line(offset);
                doc.line_range(l).unwrap_or(offset..offset)
            });
            EditorCursor::new(range.start, range.end)
        }
        _ => EditorCursor::caret(offset),
    };

    editor.mutate_document(TextDocument::seal_history);
    editor
        .runtime
        .borrow_mut()
        .selections
        .set_single(next_cursor);
    finish_editor_mutation(node, &editor, false, true, &mut commands);
    true
}

#[crate::event]
pub(super) fn drag_start(
    node: entity!(),
    ev: event!(DragStart),
    editors: query!(mut CodeEditor, optional ComputedRect),
    parents: query!(Parent),
    scrolls: query!(ScrollOffset),
    commands: commands!(),
) -> bool {
    let Some((mut editor, rect_opt)) = editors.get(node) else {
        return false;
    };
    if !editor.usable_by(crate::core::reactive::current_world_id()) {
        return false;
    }
    let Some(rect) = rect_opt.map(|r| r.0) else {
        return false;
    };
    editor.sync_runtime();
    let (local_x, local_y) = super::super::cell_helpers::tap_local_point(
        node,
        rect,
        ev.x,
        ev.y,
        &|e| parents.get(e).map(|p| p.0),
        &|e| scrolls.get(e).copied(),
    );
    let abs_pt = Point::new(rect.x + local_x, rect.y + local_y);
    let Some(offset) = hit_test_point(&editor, abs_pt) else {
        return false;
    };
    editor.mutate_document(TextDocument::seal_history);
    {
        let mut rt = editor.runtime.borrow_mut();
        clear_preedit(&mut rt);
        rt.dragging = true;
        rt.selections.set_single(EditorCursor::caret(offset));
    }
    finish_editor_mutation(node, &editor, false, true, &mut commands);
    true
}

#[crate::event]
pub(super) fn drag_move(
    node: entity!(),
    ev: event!(DragMove),
    editors: query!(CodeEditor, optional ComputedRect),
    parents: query!(Parent),
    scrolls: query!(ScrollOffset),
    commands: commands!(),
) -> bool {
    let Some((editor, rect_opt)) = editors.get(node) else {
        return false;
    };
    if !editor.usable_by(crate::core::reactive::current_world_id()) {
        return false;
    }
    if !editor.runtime.borrow().dragging {
        return false;
    }
    let Some(rect) = rect_opt.map(|r| r.0) else {
        return false;
    };
    editor.sync_runtime();
    let (local_x, local_y) = super::super::cell_helpers::tap_local_point(
        node,
        rect,
        ev.x,
        ev.y,
        &|e| parents.get(e).map(|p| p.0),
        &|e| scrolls.get(e).copied(),
    );
    let abs_pt = Point::new(rect.x + local_x, rect.y + local_y);
    let Some(offset) = hit_test_point(editor, abs_pt) else {
        return false;
    };
    {
        let mut rt = editor.runtime.borrow_mut();
        rt.selections.primary_mut().cursor = offset;
        rt.selections.primary_mut().preferred_x = None;
        rt.pending_reveal = true;
    }
    finish_editor_mutation(node, editor, false, true, &mut commands);
    true
}

#[crate::event]
pub(super) fn drag_end(node: entity!(), _ev: event!(DragEnd), editors: query!(CodeEditor)) -> bool {
    let Some(editor) = editors.get(node) else {
        return false;
    };
    let mut rt = editor.runtime.borrow_mut();
    let was = rt.dragging;
    rt.dragging = false;
    was
}

#[crate::event]
pub(super) fn drag_cancel(
    node: entity!(),
    _ev: event!(DragCancel),
    editors: query!(CodeEditor),
) -> bool {
    let Some(editor) = editors.get(node) else {
        return false;
    };
    let mut rt = editor.runtime.borrow_mut();
    let was = rt.dragging;
    rt.dragging = false;
    was
}

// --- Clipboard integration (`InspectSelection`, `CopySelection`, `CutSelection`, `PasteSelection`) ---

#[crate::event]
pub(super) fn inspect_selection(
    node: entity!(),
    _ev: event!(InspectSelection),
    editors: query!(CodeEditor),
) -> Result<SelectionState, ClipboardError> {
    let editor = editors.get(node).ok_or(ClipboardError::Unavailable)?;
    if !editor.usable_by(crate::core::reactive::current_world_id()) {
        return Err(ClipboardError::Unavailable);
    }
    editor.sync_runtime();
    let rt = editor.runtime.borrow();
    let doc_non_empty = editor.read(|doc| !doc.is_empty());
    let has_sel = rt.selections.as_slice().iter().any(|c| !c.is_empty())
        || (editor.config.copy_line_on_empty_selection && doc_non_empty);
    let ctx = ClipboardContext {
        document: editor.document_handle(),
        content_rev: editor.read_document(TextDocument::revision),
        selections: rt.selections.to_pairs(),
        preedit_gen: rt.preedit_gen,
    };
    Ok(SelectionState::new(has_sel, ctx))
}

#[crate::event]
pub(super) fn copy_selection(
    node: entity!(),
    _ev: event!(CopySelection),
    editors: query!(CodeEditor),
) -> Result<ClipboardData, ClipboardError> {
    let editor = editors.get(node).ok_or(ClipboardError::Unavailable)?;
    if !editor.usable_by(crate::core::reactive::current_world_id()) {
        return Err(ClipboardError::Unavailable);
    }
    editor.sync_runtime();
    let text = collect_selected_text(editor);
    ClipboardData::text(&text)
}

#[crate::event]
pub(super) fn cut_selection(
    node: entity!(),
    _ev: event!(CutSelection),
    editors: query!(mut CodeEditor),
    clock: res!(optional MonoClock),
    commands: commands!(),
) -> Result<(), ClipboardError> {
    let mut editor = editors.get(node).ok_or(ClipboardError::Unavailable)?;
    if !editor.usable_by(crate::core::reactive::current_world_id()) {
        return Err(ClipboardError::Unavailable);
    }
    if editor.config.input_mode == EditorInputMode::ReadOnly {
        return Err(ClipboardError::Unavailable);
    }
    editor.sync_runtime();
    clear_preedit(&mut editor.runtime.borrow_mut());
    let ts = now_ms(clock.as_deref());
    let changed = delete_selected_or_lines(&mut editor, ts);
    if changed {
        editor.runtime.borrow_mut().pending_reveal = true;
    }
    finish_editor_mutation(node, &editor, changed, changed, &mut commands);
    Ok(())
}

#[crate::event]
pub(super) fn paste_selection(
    node: entity!(),
    ev: event!(PasteSelection),
    editors: query!(mut CodeEditor),
    clock: res!(optional MonoClock),
    commands: commands!(),
) -> Result<(), ClipboardError> {
    let mut editor = editors.get(node).ok_or(ClipboardError::Unavailable)?;
    if !editor.usable_by(crate::core::reactive::current_world_id()) {
        return Err(ClipboardError::Unavailable);
    }
    if editor.config.input_mode == EditorInputMode::ReadOnly {
        return Err(ClipboardError::Unavailable);
    }
    let [item] = ev.data().items() else {
        return Err(ClipboardError::Unsupported);
    };
    let format = item
        .formats()
        .iter()
        .find(|f| f.mime().eq_ignore_ascii_case("text/plain"))
        .ok_or(ClipboardError::Unsupported)?;
    let data = core::str::from_utf8(format.bytes()).map_err(|_| ClipboardError::InvalidData)?;
    editor.sync_runtime();
    clear_preedit(&mut editor.runtime.borrow_mut());
    let ts = now_ms(clock.as_deref());
    editor.mutate_document(TextDocument::seal_history);
    let changed = paste_text_at_cursors(&mut editor, data, ts);
    if changed {
        editor.runtime.borrow_mut().pending_reveal = true;
    }
    finish_editor_mutation(node, &editor, changed, changed, &mut commands);
    Ok(())
}

// --- Core Editing Operations ---

fn finish_editor_mutation(
    node: Entity,
    editor: &CodeEditor,
    doc_changed: bool,
    cursor_changed: bool,
    commands: &mut crate::ecs::commands::DeferredCommands,
) {
    if doc_changed {
        let rev = editor.read_document(TextDocument::revision);
        let lines = editor.read(|doc| doc.line_count().max(1)) as u32;
        commands.insert(node, Dirty);
        commands.emit(
            node,
            Changed {
                revision: rev,
                line_count: lines,
            },
        );
    } else if cursor_changed {
        commands.insert(node, Dirty);
    }
    if cursor_changed {
        let (line, col) = editor.primary_line_col();
        let cursors = editor.runtime.borrow().selections.len() as u16;
        commands.emit(
            node,
            CursorMoved {
                line: line as u32,
                column: col as u32,
                cursors,
            },
        );
    }
}
