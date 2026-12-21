use alloc::rc::Rc;

use crate::app::plugin::{Plugin, PluginContext};
use crate::audio::{AudioBank, AudioBus, AudioOutputState, AudioSink, SharedAudioCore};
use crate::ecs::World;
use crate::surface::InputEvent;

/// Routes a fixed-capacity [`AudioBus`] into one platform audio sink.
///
/// **Inserts**
/// - resource: `AudioHandle`, `AudioStateSignal`
/// - system:   none
/// - view:     none
/// - entity:   none
/// - hooks:    `build`, `on_event`, `on_host_interaction`, `pre_render`, `on_suspend`, `on_resume`, `on_quit`
pub struct AudioPlugin<S: AudioSink, const N: usize = 32> {
    sink: S,
    bank: &'static AudioBank,
    core: Option<Rc<SharedAudioCore<N>>>,
    failed: bool,
}

impl<S: AudioSink> AudioPlugin<S, 32> {
    pub const fn new(sink: S, bank: &'static AudioBank) -> Self {
        Self {
            sink,
            bank,
            core: None,
            failed: false,
        }
    }
}

impl<S: AudioSink, const N: usize> AudioPlugin<S, N> {
    pub const fn with_capacity(sink: S, bank: &'static AudioBank) -> Self {
        Self {
            sink,
            bank,
            core: None,
            failed: false,
        }
    }

    fn mark_failure(&mut self) {
        self.failed = true;
        if let Some(core) = &self.core {
            core.record_failure();
        }
    }

    fn sync_state(&self) {
        if !self.failed
            && let Some(core) = &self.core
        {
            core.set_output_state(self.sink.state());
        }
    }

    fn unlock_if_needed(&mut self) {
        if matches!(
            self.sink.state(),
            AudioOutputState::Starting | AudioOutputState::Locked
        ) {
            if self.sink.unlock().is_err() {
                self.mark_failure();
            } else {
                self.failed = false;
                self.sync_state();
            }
        }
    }
}

impl<S, const N: usize> Plugin for AudioPlugin<S, N>
where
    S: AudioSink + 'static,
{
    fn build(&mut self, app: &mut PluginContext<'_>) {
        assert!(
            app.audio().is_none(),
            "only one audio output plugin can be installed"
        );
        let mut bus = AudioBus::<N>::new();
        if self.sink.start(self.bank).is_err() {
            self.failed = true;
            bus.record_failure();
        } else {
            bus.set_state(self.sink.state());
        }
        let core = SharedAudioCore::new(bus);
        app.world.insert_resource(SharedAudioCore::handle(&core));
        app.world.insert_resource(core.state_signal());
        self.core = Some(core);
    }

    fn on_event(&mut self, _world: &mut World, event: &InputEvent) -> bool {
        let unlock = matches!(
            event,
            InputEvent::PointerDown { .. }
                | InputEvent::PointerUp { .. }
                | InputEvent::Key { pressed: true, .. }
        );
        if unlock {
            self.unlock_if_needed();
        }
        false
    }

    fn on_host_interaction(&mut self, _world: &mut World) {
        self.unlock_if_needed();
    }

    fn pre_render(&mut self, _world: &mut World) {
        if self.failed {
            return;
        }
        if self.sink.update().is_err() {
            self.mark_failure();
            return;
        }
        self.sync_state();
        if self.sink.state() != AudioOutputState::Ready {
            return;
        }
        loop {
            let command = self.core.as_ref().and_then(|core| core.pop());
            let Some(command) = command else { break };
            if self.sink.submit(command).is_err() {
                self.mark_failure();
                break;
            }
        }
    }

    fn on_suspend(&mut self, _world: &mut World) {
        self.sink.suspend();
        self.sync_state();
    }

    fn on_resume(&mut self, _world: &mut World) {
        if self.sink.resume().is_err() {
            self.mark_failure();
        } else {
            self.failed = false;
            self.sync_state();
        }
    }

    fn on_quit(&mut self, _world: &mut World) {
        self.sink.stop();
        self.failed = false;
        self.sync_state();
    }
}

impl<S: AudioSink, const N: usize> Drop for AudioPlugin<S, N> {
    fn drop(&mut self) {
        self.sink.stop();
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/app/plugins/audio.rs"]
mod tests;
