//! Shared cross-backend keyboard focus navigation plugin.
//!
//! Installs on `mirui`'s native App input-fallback `Key` channel (never `Plugin::on_event`),
//! so focused widgets (`TextInput` with `TabKey::Insert`, `Slider`, `TabBar`, `Scroll`,
//! custom editors) always see keyboard events first and only unconsumed keys drive focus
//! traversal (`Tab` / `Shift+Tab`, directional arrows, optional `Escape` blur).

use crate::app::plugin::{Plugin, PluginContext};
use crate::ecs::World;
use crate::input::event::BubbleControl;
use crate::input::event::contract::Event;
use crate::input::event::focus::{
    FocusDirection, FocusState, blur_focus, focus_next, focus_prev, move_focus,
};
use crate::input::event::input::{KEY_ESCAPE, KEY_LEFT, KEY_RIGHT, KEY_TAB, Key, PhysicalKey};

/// Controls whether unconsumed arrow keys drive 2D spatial focus movement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArrowFocus {
    /// Unconsumed arrow keys move focus spatially in their direction (default).
    #[default]
    Fallback,
    /// Only `Alt + Arrow` moves spatial focus.
    AltOnly,
    /// Arrow keys never move focus; only `Tab` / `Shift+Tab` cycle focus.
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct KeyboardFocusConfig {
    arrows: ArrowFocus,
    escape_blur: bool,
}

/// Cross-backend keyboard focus navigation (`Tab` / `Shift+Tab`, optional spatial arrows and
/// `Escape` blur) installed on the App input-fallback channel.
///
/// **Inserts**
/// - resource: `KeyboardFocusConfig` (internal configuration resource)
/// - system:   none
/// - view:     none
/// - entity:   none
/// - hooks:    App input-fallback `Key` listener (runs *after* focused widget handlers)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub struct KeyboardFocusPlugin {
    arrows: ArrowFocus,
    escape_blur: bool,
}

impl KeyboardFocusPlugin {
    /// Create a keyboard focus plugin with `Tab`/`Shift+Tab` cycling and fallback arrow navigation.
    pub const fn new() -> Self {
        Self {
            arrows: ArrowFocus::Fallback,
            escape_blur: false,
        }
    }

    /// Configure how arrow keys drive spatial 2D focus traversal.
    pub const fn with_arrows(mut self, mode: ArrowFocus) -> Self {
        self.arrows = mode;
        self
    }

    /// Configure whether an unconsumed `Escape` key blurs keyboard focus.
    pub const fn with_escape_blur(mut self, enabled: bool) -> Self {
        self.escape_blur = enabled;
        self
    }
}

impl Default for KeyboardFocusPlugin {
    fn default() -> Self {
        Self::new()
    }
}

fn keyboard_focus_fallback(world: &mut World, key: &Key, (): ()) -> BubbleControl {
    if !key.pressed {
        return BubbleControl::Allow;
    }
    let Some(config) = world.resource::<KeyboardFocusConfig>().copied() else {
        return BubbleControl::Allow;
    };
    let mods = key.modifiers.unwrap_or_default();

    // Tab / Shift+Tab focus cycling (ignoring Ctrl/Alt/Meta combos).
    if !mods.control
        && !mods.alt
        && !mods.meta
        && (key.code == KEY_TAB || key.physical == Some(PhysicalKey::Tab))
    {
        let moved = if mods.shift {
            focus_prev(world).is_some()
        } else {
            focus_next(world).is_some()
        };
        return if moved {
            BubbleControl::Prevent
        } else {
            BubbleControl::Allow
        };
    }

    // Optional Escape blur — defer to open dismissible popovers first so Escape
    // dismisses the topmost popover before blurring keyboard focus.
    if config.escape_blur
        && !mods.control
        && !mods.alt
        && !mods.meta
        && (key.code == KEY_ESCAPE || key.physical == Some(PhysicalKey::Escape))
    {
        if world
            .resource::<crate::ui::widgets::popover::PopoverRuntime>()
            .is_some_and(|rt| (rt.0.has_escape_dismissible)(world))
        {
            return BubbleControl::Allow;
        }
        let had_focus = world
            .resource::<FocusState>()
            .and_then(|state| state.focused)
            .is_some();
        if had_focus {
            blur_focus(world);
            return BubbleControl::Prevent;
        }
        return BubbleControl::Allow;
    }

    // Spatial arrow navigation — ignore Shift+Arrow (text/list range selection)
    // and only consume the key when focus actually moves to a candidate.
    let dir = match key.physical {
        Some(PhysicalKey::ArrowUp) => Some(FocusDirection::Up),
        Some(PhysicalKey::ArrowDown) => Some(FocusDirection::Down),
        Some(PhysicalKey::ArrowLeft) => Some(FocusDirection::Left),
        Some(PhysicalKey::ArrowRight) => Some(FocusDirection::Right),
        _ => match key.code {
            KEY_LEFT => Some(FocusDirection::Left),
            KEY_RIGHT => Some(FocusDirection::Right),
            _ => None,
        },
    };
    if let Some(direction) = dir {
        let allowed = match config.arrows {
            ArrowFocus::Fallback => !mods.shift && !mods.control && !mods.alt && !mods.meta,
            ArrowFocus::AltOnly => mods.alt && !mods.shift && !mods.control && !mods.meta,
            ArrowFocus::Off => false,
        };
        if allowed && move_focus(world, direction).is_some() {
            return BubbleControl::Prevent;
        }
    }
    BubbleControl::Allow
}

impl Plugin for KeyboardFocusPlugin {
    fn build(&mut self, app: &mut PluginContext<'_>) {
        app.add_resource(KeyboardFocusConfig {
            arrows: self.arrows,
            escape_blur: self.escape_blur,
        });
        if let Err(error) = crate::input::event::runtime::install_app(
            app.world,
            Key::EVENT,
            Key::EVENT.__bind_world_decision("keyboard_focus_fallback", keyboard_focus_fallback),
        ) {
            crate::warn!(
                target: "mirui::event::focus",
                "KeyboardFocusPlugin fallback binding skipped: {:?}",
                error
            );
        }
    }
}
