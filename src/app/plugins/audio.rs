use alloc::rc::Rc;

use crate::app::plugin::{Plugin, PluginContext};
use crate::audio::clip::ClipOp;
use crate::audio::{AudioBank, AudioBus, AudioOutputState, AudioSink, SharedAudioCore};
use crate::ecs::World;
use crate::surface::InputEvent;

#[derive(Clone, Copy, Eq, PartialEq)]
enum SinkPhase {
    Uninitialized,
    Running,
    RuntimeFailed,
    PermanentlyFailed,
    Stopped,
}

/// Routes a fixed-capacity [`AudioBus`] into one platform audio sink.
///
/// **Inserts**
/// - resource: `AudioHandle`, `AudioStateSignal`, `AudioSpectrumSignal`
/// - system:   none
/// - view:     none
/// - entity:   none
/// - hooks:    `build`, `on_tick`, `on_event`, `on_host_interaction`, `pre_render`, `on_suspend`, `on_resume`, `on_quit`
pub struct AudioPlugin<S: AudioSink, const N: usize = 32> {
    sink: S,
    bank: &'static AudioBank,
    core: Option<Rc<SharedAudioCore<N>>>,
    started: bool,
    phase: SinkPhase,
}

impl<S: AudioSink> AudioPlugin<S, 32> {
    pub const fn new(sink: S, bank: &'static AudioBank) -> Self {
        Self {
            sink,
            bank,
            core: None,
            started: false,
            phase: SinkPhase::Uninitialized,
        }
    }
}

impl<S: AudioSink, const N: usize> AudioPlugin<S, N> {
    pub const fn with_capacity(sink: S, bank: &'static AudioBank) -> Self {
        Self {
            sink,
            bank,
            core: None,
            started: false,
            phase: SinkPhase::Uninitialized,
        }
    }

    fn mark_failure(&mut self, phase: SinkPhase) {
        self.phase = phase;
        if let Some(core) = &self.core {
            core.record_failure();
        }
    }

    fn sync_state(&self) {
        if self.phase == SinkPhase::Running
            && let Some(core) = &self.core
        {
            core.set_output_state(self.sink.state());
        }
    }

    fn unlock_if_needed(&mut self) {
        if self.phase != SinkPhase::Running {
            return;
        }
        if matches!(
            self.sink.state(),
            AudioOutputState::Starting | AudioOutputState::Locked
        ) {
            if self.sink.unlock().is_err() {
                self.mark_failure(SinkPhase::PermanentlyFailed);
            } else {
                self.sync_state();
            }
        }
    }

    fn stop_if_running(&mut self, publish_state: bool) {
        let prev = self.phase;
        if matches!(prev, SinkPhase::Uninitialized | SinkPhase::Stopped) {
            self.phase = SinkPhase::Stopped;
            return;
        }
        self.phase = SinkPhase::Stopped;
        if !self.started {
            return;
        }
        self.sink.stop();
        if publish_state
            && prev == SinkPhase::Running
            && let Some(core) = &self.core
        {
            core.set_output_state(self.sink.state());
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
            self.started = false;
            self.phase = SinkPhase::PermanentlyFailed;
            bus.record_failure();
        } else {
            self.started = true;
            self.phase = SinkPhase::Running;
            bus.set_state(self.sink.state());
        }
        let core = SharedAudioCore::new(bus);
        app.world.insert_resource(SharedAudioCore::handle(&core));
        app.world.insert_resource(core.state_signal());
        app.world.insert_resource(core.spectrum_signal());
        self.core = Some(core);
    }

    fn on_tick(&mut self, _world: &mut World) {
        if self.phase != SinkPhase::Running {
            return;
        }
        if let Some(core) = &self.core {
            core.publish_spectrum(self.sink.spectrum_packed());
        }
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
        if self.phase != SinkPhase::Running {
            return;
        }
        if self.sink.update().is_err() {
            self.mark_failure(SinkPhase::RuntimeFailed);
            return;
        }
        self.sync_state();
        if let Some(core) = &self.core {
            core.publish_spectrum(self.sink.spectrum_packed());
        }
        // Flush clip loads/unloads before commands even while locked so clips are
        // ready the moment audio unlocks.
        let mut clip_failed = false;
        if let Some(core) = self.core.clone() {
            core.drain_clip_ops(|op| {
                if clip_failed {
                    return;
                }
                let res = match op {
                    ClipOp::Load { id, clip } => self.sink.load_clip(id, clip),
                    ClipOp::Unload { id } => self.sink.unload_clip(id),
                };
                if res.is_err() {
                    clip_failed = true;
                }
            });
        }
        if clip_failed {
            self.mark_failure(SinkPhase::RuntimeFailed);
            return;
        }
        if self.sink.state() != AudioOutputState::Ready {
            return;
        }
        loop {
            let command = self.core.as_ref().and_then(|core| core.pop());
            let Some(command) = command else { break };
            if self.sink.submit(command).is_err() {
                self.mark_failure(SinkPhase::RuntimeFailed);
                break;
            }
        }
    }

    fn on_suspend(&mut self, _world: &mut World) {
        if self.phase != SinkPhase::Running {
            return;
        }
        self.sink.suspend();
        self.sync_state();
    }

    fn on_resume(&mut self, _world: &mut World) {
        if !matches!(self.phase, SinkPhase::Running | SinkPhase::RuntimeFailed) {
            return;
        }
        if self.sink.resume().is_err() {
            self.mark_failure(SinkPhase::RuntimeFailed);
        } else {
            self.phase = SinkPhase::Running;
            self.sync_state();
        }
    }

    fn on_quit(&mut self, _world: &mut World) {
        self.stop_if_running(true);
    }
}

impl<S: AudioSink, const N: usize> Drop for AudioPlugin<S, N> {
    fn drop(&mut self) {
        self.stop_if_running(false);
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/app/plugins/audio.rs"]
mod tests;
