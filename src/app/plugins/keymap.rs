//! Scoped multi-key chord recognizer plugin (`g g`, `Space f f`, `Ctrl+K Ctrl+S`, etc.)
//! exposing active keybindings for automatic [`HelpBar`](crate::ui::widgets::HelpBar) rendering.
//!
//! Installs on `mirui`'s native App input-fallback `Key` channel (running *after* focused
//! widgets like `TextInput` and `Slider`), keeping zero heap allocations on the hot
//! key-press path.

use crate::app::plugin::{Plugin, PluginContext};
use crate::ecs::MonoClock;
use crate::input::event::contract::Event;
use crate::input::event::input::Key;

pub use crate::input::event::keymap::{
    KeyBinding, KeyChord, KeyStroke, KeymapState, KeymapTriggered, MAX_CHORD_KEYS,
};

struct KeymapBarSync {
    last_revision: u64,
}

fn invalidate_help_bars(world: &mut crate::ecs::World) {
    let mut index = 0usize;
    while let Some(entity) = world
        .storage::<crate::ui::widgets::HelpBar>()
        .and_then(|storage| storage.entities().get(index))
        .copied()
    {
        index += 1;
        world.invalidate_visual(entity);
    }
}

fn emit_keymap_notices(world: &mut crate::ecs::World, events: [Option<KeymapTriggered>; 2]) {
    for ev in events.into_iter().flatten() {
        let _ = crate::input::event::emission::enqueue_app_notice(world, ev);
    }
    invalidate_help_bars(world);
}

/// Plugin installing scoped multi-key chord recognition (`g g`, `Space f f`, etc.) on the
/// App fallback `Key` channel and publishing [`KeymapState`] for [`HelpBar`](crate::ui::widgets::HelpBar).
///
/// **Inserts**
/// - resource: `KeymapState`, `KeymapBarSync` (chord state and HelpBar revision tracker)
/// - system:   `keymap_tick_expiry` (`PreRender` chord timeout & HelpBar invalidation)
/// - view:     none
/// - entity:   none
/// - hooks:    App input-fallback `Key` listener (`keymap_fallback_key`, runs after focused widgets)
#[derive(Clone, Debug)]
#[must_use]
pub struct KeymapPlugin {
    state: KeymapState,
}

impl Default for KeymapPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl KeymapPlugin {
    pub const fn new() -> Self {
        Self {
            state: KeymapState::new(),
        }
    }

    pub fn bind(mut self, binding: KeyBinding) -> Self {
        self.state.add_binding(binding);
        self
    }

    pub fn with_scope(mut self, scope: &'static str) -> Self {
        self.state.set_scope(scope);
        self
    }

    pub const fn with_timeout_ms(mut self, timeout_ms: u32) -> Self {
        self.state.set_timeout_ms(timeout_ms);
        self
    }
}

#[crate::event]
fn keymap_fallback_key(
    key: event!(Key),
    state: res!(mut KeymapState),
    focus: res!(optional crate::input::event::focus::FocusState),
    editors: query!(crate::ui::widgets::TextEditing),
    clock: res!(optional MonoClock),
    commands: commands!(),
) -> bool {
    let in_text_input = focus
        .as_deref()
        .and_then(|f| f.focused)
        .is_some_and(|e| editors.get(e).is_some());
    let now_ms = clock.as_deref().map_or(0, MonoClock::now_ms);
    let prev_rev = state.revision();
    let (consumed, triggered) = state.process_key_all_with_text_input(key, now_ms, in_text_input);
    if triggered[0].is_some() || triggered[1].is_some() || state.revision() != prev_rev {
        commands.apply_resource(triggered, emit_keymap_notices);
    }
    consumed
}

#[crate::system(order = PreRender)]
fn keymap_tick_expiry(
    state: res!(mut KeymapState),
    sync: res!(mut KeymapBarSync),
    focus: res!(optional crate::input::event::focus::FocusState),
    editors: query!(crate::ui::widgets::TextEditing),
    clock: res!(optional MonoClock),
    commands: commands!(),
) {
    let in_text_input = focus
        .as_deref()
        .and_then(|f| f.focused)
        .is_some_and(|e| editors.get(e).is_some());
    state.set_text_input_focused(in_text_input);
    let now_ms = clock.as_deref().map_or(0, MonoClock::now_ms);
    let expired = state.expire_pending(now_ms);
    let rev = state.revision();
    if expired.is_some() || rev != sync.last_revision {
        sync.last_revision = rev;
        commands.apply_resource([expired, None], emit_keymap_notices);
    }
}

impl Plugin for KeymapPlugin {
    fn build(&mut self, app: &mut PluginContext<'_>) {
        let initial_rev = self.state.revision();
        app.add_resource(core::mem::take(&mut self.state));
        app.add_resource(KeymapBarSync {
            last_revision: initial_rev,
        });
        app.add_system(keymap_tick_expiry::system());
        if let Err(error) = crate::input::event::runtime::install_app(
            app.world,
            Key::EVENT,
            keymap_fallback_key::callback(),
        ) {
            crate::warn!(
                target: "mirui::event::keymap",
                "KeymapPlugin fallback binding skipped: {:?}",
                error
            );
        }
    }
}
