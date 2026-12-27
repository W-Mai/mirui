//! Streaming system and typed `#[crate::event]` callbacks for `tui_agent`.

use alloc::string::String;

use crate::app::plugins::KeymapTriggered;
use crate::ecs::DeltaTimeMs;
use crate::input::event::input::{KEY_ESCAPE, KEY_RETURN, KEY_TAB, Key, PhysicalKey};
use crate::input::event::scroll::ScrollOffset;
use crate::prelude::*;
use crate::ui::widgets::{TextDocument, TextEditing};

use super::data::{ComposerInputMarker, SlashAction, TranscriptScrollMarker};
use super::state::AgentState;

const SCROLL_BOTTOM_Y: i32 = 100_000;

#[crate::system(order = Animation)]
pub(super) fn tick_agent_stream(
    state: model!(AgentState),
    dt: res!(optional DeltaTimeMs),
    scrolls: query!(Entity; with TranscriptScrollMarker;),
    commands: commands!(),
) {
    if !state.streaming() {
        return;
    }
    let step_ms = u32::from(dt.map_or(16, |d| d.0).max(1));
    let before_rev = state.transcript_rev();
    state.advance_stream(step_ms);
    if state.transcript_rev() != before_rev {
        for entity in scrolls {
            commands.scroll_to(
                entity,
                ScrollOffset {
                    x: Fixed::ZERO,
                    y: Fixed::from_int(SCROLL_BOTTOM_Y),
                },
            );
        }
    }
}

#[crate::event]
pub(super) fn on_composer_changed(state: model!(AgentState), composer_doc: model!(TextDocument)) {
    let text = composer_doc.read_str(|s| String::from(s));
    let trimmed = text.trim_start();
    if trimmed.starts_with('/') && !trimmed.contains('\n') && !trimmed.contains(' ') {
        state.open_slash_with_query(trimmed);
    } else {
        state.close_slash();
    }
}

#[crate::event]
pub(super) fn on_composer_key(
    ev: event!(Key),
    state: model!(AgentState),
    composer_doc: model!(TextDocument),
    editors: query!(mut TextEditing; with ComposerInputMarker;),
    scrolls: query!(Entity; with TranscriptScrollMarker;),
    commands: commands!(),
) -> bool {
    let mods = ev.modifiers.unwrap_or_default();
    let no_mod = !mods.shift && !mods.control && !mods.alt && !mods.meta;
    let is_enter = ev.code == KEY_RETURN
        || matches!(
            ev.physical,
            Some(PhysicalKey::Enter | PhysicalKey::NumpadEnter)
        );
    let is_tab = ev.code == KEY_TAB || ev.physical == Some(PhysicalKey::Tab);
    let is_esc = ev.code == KEY_ESCAPE || ev.physical == Some(PhysicalKey::Escape);
    let is_up = ev.physical == Some(PhysicalKey::ArrowUp);
    let is_down = ev.physical == Some(PhysicalKey::ArrowDown);

    if state.slash_open() {
        if !ev.pressed {
            return is_up || is_down || (no_mod && (is_tab || is_enter)) || is_esc;
        }
        if is_down {
            state.step_slash_selected(1);
            return true;
        }
        if is_up {
            state.step_slash_selected(-1);
            return true;
        }
        if is_esc {
            state.close_slash();
            return true;
        }
        if no_mod && is_tab {
            let selected = state.slash_selected();
            if let Some((name, _)) = state.slash_command_at(selected) {
                for mut editing in editors {
                    let _ = editing.set_text(name.as_ref());
                }
                state.open_slash_with_query(name.as_ref());
            }
            return true;
        }
        if no_mod && is_enter {
            let selected = state.slash_selected();
            if let Some((_, action)) = state.slash_command_at(selected) {
                for mut editing in editors {
                    let _ = editing.set_text("");
                }
                state.run_slash_action(action);
                for entity in scrolls {
                    commands.scroll_to(
                        entity,
                        ScrollOffset {
                            x: Fixed::ZERO,
                            y: Fixed::from_int(SCROLL_BOTTOM_Y),
                        },
                    );
                }
                return true;
            }
        }
    }

    // Plain Enter submits the prompt; Shift+Enter falls through to TextEditing for multiline wrap.
    if no_mod && is_enter {
        if !ev.pressed {
            return true;
        }
        let text = composer_doc.read_str(|s| String::from(s));
        if !text.trim().is_empty() {
            state.submit_input(&text);
            for mut editing in editors {
                let _ = editing.set_text("");
            }
            for entity in scrolls {
                commands.scroll_to(
                    entity,
                    ScrollOffset {
                        x: Fixed::ZERO,
                        y: Fixed::from_int(SCROLL_BOTTOM_Y),
                    },
                );
            }
        }
        return true;
    }

    false
}

#[crate::event]
pub(super) fn on_composer_submit(
    state: model!(AgentState),
    composer_doc: model!(TextDocument),
    editors: query!(mut TextEditing; with ComposerInputMarker;),
    scrolls: query!(Entity; with TranscriptScrollMarker;),
    commands: commands!(),
) {
    let text = composer_doc.read_str(|s| String::from(s));
    if !text.trim().is_empty() {
        state.submit_input(&text);
        for mut editing in editors {
            let _ = editing.set_text("");
        }
        for entity in scrolls {
            commands.scroll_to(
                entity,
                ScrollOffset {
                    x: Fixed::ZERO,
                    y: Fixed::from_int(SCROLL_BOTTOM_Y),
                },
            );
        }
    }
}

#[crate::event]
pub(super) fn on_quick_slash_action(
    action: SlashAction,
    state: model!(AgentState),
    editors: query!(mut TextEditing; with ComposerInputMarker;),
    scrolls: query!(Entity; with TranscriptScrollMarker;),
    commands: commands!(),
) {
    state.run_slash_action(action);
    if matches!(action, SlashAction::Clear) {
        for mut editing in editors {
            let _ = editing.set_text("");
        }
        for entity in scrolls {
            commands.scroll_to(entity, ScrollOffset::default());
        }
        return;
    }
    for entity in scrolls {
        commands.scroll_to(
            entity,
            ScrollOffset {
                x: Fixed::ZERO,
                y: Fixed::from_int(SCROLL_BOTTOM_Y),
            },
        );
    }
}

#[crate::event]
pub(super) fn on_open_slash_button(
    state: model!(AgentState),
    editors: query!(Entity, mut TextEditing; with ComposerInputMarker;),
    commands: commands!(),
) {
    if state.slash_open() {
        state.close_slash();
        return;
    }
    for (entity, mut editing) in editors {
        let _ = editing.set_text("/");
        commands.focus(entity);
    }
    state.open_slash_with_query("/");
}

#[crate::event]
pub(super) fn on_slash_row_tap(
    visible_idx: usize,
    state: model!(AgentState),
    editors: query!(mut TextEditing; with ComposerInputMarker;),
    scrolls: query!(Entity; with TranscriptScrollMarker;),
    commands: commands!(),
) -> bool {
    if let Some((_, action)) = state.slash_command_at(visible_idx) {
        for mut editing in editors {
            let _ = editing.set_text("");
        }
        state.run_slash_action(action);
        for entity in scrolls {
            commands.scroll_to(
                entity,
                ScrollOffset {
                    x: Fixed::ZERO,
                    y: Fixed::from_int(SCROLL_BOTTOM_Y),
                },
            );
        }
    } else {
        state.close_slash();
    }
    true
}

#[crate::event]
pub(super) fn on_agent_keymap(
    ev: event!(KeymapTriggered),
    state: model!(AgentState),
    composer_doc: model!(TextDocument),
    editors: query!(Entity, mut TextEditing; with ComposerInputMarker;),
    scrolls: query!(Entity; with TranscriptScrollMarker;),
    commands: commands!(),
) {
    match ev.action {
        "agent.model" => state.cycle_model(),
        "agent.clear" => {
            state.clear_session();
            for (_, mut editing) in editors {
                let _ = editing.set_text("");
            }
            for entity in scrolls {
                commands.scroll_to(entity, ScrollOffset::default());
            }
        }
        "agent.plan" => {
            state.run_slash_action(SlashAction::Plan);
            for entity in scrolls {
                commands.scroll_to(
                    entity,
                    ScrollOffset {
                        x: Fixed::ZERO,
                        y: Fixed::from_int(SCROLL_BOTTOM_Y),
                    },
                );
            }
        }
        "agent.slash" => {
            let mut any_focused = false;
            let mut target = None;
            for (entity, mut editing) in editors {
                if editing.focused() {
                    any_focused = true;
                    break;
                }
                let _ = editing.set_text("/");
                target = Some(entity);
            }
            if !any_focused {
                if let Some(entity) = target {
                    commands.focus(entity);
                }
                state.open_slash_with_query("/");
            }
        }
        "agent.send" => {
            let text = composer_doc.read_str(|s| String::from(s));
            if !text.trim().is_empty() {
                state.submit_input(&text);
                for (_, mut editing) in editors {
                    let _ = editing.set_text("");
                }
                for entity in scrolls {
                    commands.scroll_to(
                        entity,
                        ScrollOffset {
                            x: Fixed::ZERO,
                            y: Fixed::from_int(SCROLL_BOTTOM_Y),
                        },
                    );
                }
            } else if let Some((entity, _)) = editors.into_iter().next() {
                commands.focus(entity);
            }
        }
        _ => {}
    }
}
