use alloc::rc::Rc;
use core::cell::RefCell;
use core::convert::Infallible;

use super::*;
use crate::app::{App, SwRendererFactory};
use crate::audio::{AudioCommand, AudioCue, CueId, NoteEvent, Score, Waveform};
use crate::core::reactive::Effect;
use crate::surface::framebuf::FramebufSurface;
use crate::types::{Fixed, PhysicalRect};

const CUE: CueId = CueId::new(1);
static NOTES: [NoteEvent; 1] = [NoteEvent::new(0, 1, 60, 255, Waveform::Square)];
static CUES: [AudioCue; 1] = [AudioCue::new(CUE, Score::new(10, 1, false, &NOTES))];
static BANK: AudioBank = AudioBank::new(&CUES);

#[derive(Default)]
struct Trace {
    unlocks: u8,
    commands: u8,
    suspends: u8,
    resumes: u8,
    stops: u8,
    state: AudioOutputState,
}

struct MockSink(Rc<RefCell<Trace>>);

impl AudioSink for MockSink {
    type Error = Infallible;

    fn start(&mut self, _bank: &'static AudioBank) -> Result<(), Self::Error> {
        self.0.borrow_mut().state = AudioOutputState::Locked;
        Ok(())
    }

    fn unlock(&mut self) -> Result<(), Self::Error> {
        let mut trace = self.0.borrow_mut();
        trace.unlocks += 1;
        trace.state = AudioOutputState::Ready;
        Ok(())
    }

    fn submit(&mut self, _command: AudioCommand) -> Result<(), Self::Error> {
        self.0.borrow_mut().commands += 1;
        Ok(())
    }

    fn suspend(&mut self) {
        let mut trace = self.0.borrow_mut();
        trace.suspends += 1;
        trace.state = AudioOutputState::Suspended;
    }

    fn resume(&mut self) -> Result<(), Self::Error> {
        let mut trace = self.0.borrow_mut();
        trace.resumes += 1;
        trace.state = AudioOutputState::Ready;
        Ok(())
    }

    fn stop(&mut self) {
        let mut trace = self.0.borrow_mut();
        trace.stops += 1;
        trace.state = AudioOutputState::Stopped;
    }

    fn state(&self) -> AudioOutputState {
        self.0.borrow().state
    }
}

struct RejectSubmitSink(Rc<RefCell<Trace>>);

impl AudioSink for RejectSubmitSink {
    type Error = &'static str;

    fn start(&mut self, _bank: &'static AudioBank) -> Result<(), Self::Error> {
        self.0.borrow_mut().state = AudioOutputState::Ready;
        Ok(())
    }

    fn submit(&mut self, _command: AudioCommand) -> Result<(), Self::Error> {
        self.0.borrow_mut().commands += 1;
        Err("output rejected command")
    }

    fn state(&self) -> AudioOutputState {
        AudioOutputState::Ready
    }
}

fn app() -> App<FramebufSurface<impl FnMut(&[u8], PhysicalRect)>, SwRendererFactory> {
    let surface = FramebufSurface::new(16, 16, |_bytes, _area| {});
    App::builder(surface)
        .renderer(SwRendererFactory::projective())
        .build()
}

#[test]
fn plugin_unlocks_without_consuming_input_and_drains_commands() {
    let trace = Rc::new(RefCell::new(Trace::default()));
    let mut app = app();
    app.add_plugin(AudioPlugin::<_, 4>::with_capacity(
        MockSink(trace.clone()),
        &BANK,
    ));
    app.audio().unwrap().play(CUE);
    let mut plugins = core::mem::take(&mut app.plugins);
    assert!(!plugins[0].on_event(
        &mut app.world,
        &InputEvent::PointerDown {
            kind: crate::input::event::input::PointerKind::Mouse,
            id: 0,
            button: crate::input::event::input::PointerButton::Primary,
            x: Fixed::ZERO,
            y: Fixed::ZERO,
        },
    ));
    plugins[0].pre_render(&mut app.world);
    app.plugins = plugins;
    assert_eq!(trace.borrow().unlocks, 1);
    assert_eq!(trace.borrow().commands, 1);
}

#[test]
fn cloned_controls_expire_with_the_app() {
    let trace = Rc::new(RefCell::new(Trace::default()));
    let mut app = app();
    app.add_plugin(AudioPlugin::<_, 4>::with_capacity(MockSink(trace), &BANK));
    let audio = app.audio().unwrap();
    let clone = audio.clone();
    assert_eq!(clone.state().unwrap().output, AudioOutputState::Locked);
    assert_eq!(
        clone.state_signal().unwrap().get().output,
        AudioOutputState::Locked
    );
    assert!(clone.set_muted(true));
    assert!(audio.state().unwrap().muted);
    assert_eq!(audio.state().unwrap().output, AudioOutputState::Locked);
    drop(app);
    assert!(audio.state().is_none());
    assert!(audio.state_signal().is_none());
    assert!(!clone.play(CUE));
}

#[test]
fn shared_controls_report_locked_output_and_bidirectional_mute() {
    let trace = Rc::new(RefCell::new(Trace::default()));
    let mut app = app();
    app.add_plugin(AudioPlugin::<_, 4>::with_capacity(
        MockSink(trace.clone()),
        &BANK,
    ));
    let outside = app.audio().unwrap();
    let inside = app.audio().unwrap();
    assert_eq!(outside.state().unwrap().output, AudioOutputState::Locked);
    assert!(!outside.state().unwrap().muted);
    assert!(outside.set_muted(true));
    assert!(inside.state().unwrap().muted);
    assert!(inside.set_muted(false));
    assert!(!outside.state().unwrap().muted);
    assert_eq!(trace.borrow().commands, 0);

    app.notify_host_interaction();
    let mut plugins = core::mem::take(&mut app.plugins);
    plugins[0].pre_render(&mut app.world);
    app.plugins = plugins;
    assert_eq!(outside.state().unwrap().output, AudioOutputState::Ready);
    assert_eq!(trace.borrow().commands, 1);
}

#[test]
fn rejected_output_command_remains_failed_until_explicit_recovery() {
    let trace = Rc::new(RefCell::new(Trace::default()));
    let mut app = app();
    app.add_plugin(AudioPlugin::<_, 4>::with_capacity(
        RejectSubmitSink(trace.clone()),
        &BANK,
    ));
    let audio = app.audio().unwrap();
    assert!(audio.play(CUE));
    let mut plugins = core::mem::take(&mut app.plugins);
    plugins[0].pre_render(&mut app.world);
    assert_eq!(audio.state().unwrap().output, AudioOutputState::Failed);
    plugins[0].pre_render(&mut app.world);
    assert_eq!(audio.state().unwrap().output, AudioOutputState::Failed);
    assert_eq!(trace.borrow().commands, 1);
    app.plugins = plugins;

    app.suspend();
    app.resume();
    assert_eq!(audio.state().unwrap().output, AudioOutputState::Ready);
}

#[test]
#[should_panic(expected = "only one audio output plugin can be installed")]
fn rejects_a_second_audio_output() {
    let trace = Rc::new(RefCell::new(Trace::default()));
    let mut app = app();
    app.add_plugin(AudioPlugin::<_, 4>::with_capacity(
        MockSink(trace.clone()),
        &BANK,
    ));
    app.add_plugin(AudioPlugin::<_, 8>::with_capacity(MockSink(trace), &BANK));
}

#[test]
fn lifecycle_reaches_sink() {
    let trace = Rc::new(RefCell::new(Trace::default()));
    let mut app = app();
    app.add_plugin(AudioPlugin::<_, 4>::with_capacity(
        MockSink(trace.clone()),
        &BANK,
    ));
    app.suspend();
    app.resume();
    drop(app);
    let trace = trace.borrow();
    assert_eq!(trace.suspends, 1);
    assert_eq!(trace.resumes, 1);
    assert_eq!(trace.stops, 1);
}

#[test]
fn host_interaction_unlocks_without_dispatching_widget_input() {
    let trace = Rc::new(RefCell::new(Trace::default()));
    let mut app = app();
    app.add_plugin(AudioPlugin::<_, 4>::with_capacity(
        MockSink(trace.clone()),
        &BANK,
    ));
    app.notify_host_interaction();
    assert_eq!(trace.borrow().unlocks, 1);
    assert_eq!(trace.borrow().commands, 0);
}

#[test]
fn render_publishes_audio_state_before_layout() {
    let trace = Rc::new(RefCell::new(Trace::default()));
    let mut app = app();
    app.add_plugin(AudioPlugin::<_, 4>::with_capacity(MockSink(trace), &BANK));
    let audio = app.audio().unwrap();
    let state = audio.state_signal().unwrap();
    let observed = Rc::new(RefCell::new(AudioOutputState::Starting));
    let observed_for_effect = Rc::clone(&observed);
    let _effect = Effect::new(move || {
        let output = state.get().output;
        assert_eq!(audio.state().unwrap().output, output);
        *observed_for_effect.borrow_mut() = output;
    });

    let _root = app.spawn_root().id();
    app.notify_host_interaction();
    app.render().unwrap();

    assert_eq!(*observed.borrow(), AudioOutputState::Ready);
}

struct FailingStartSink(Rc<RefCell<Trace>>);

impl AudioSink for FailingStartSink {
    type Error = &'static str;

    fn start(&mut self, _bank: &'static AudioBank) -> Result<(), Self::Error> {
        // Mirrors hardware sinks (e.g. CPAL/SDL) whose state stays Starting when start fails.
        self.0.borrow_mut().state = AudioOutputState::Starting;
        Err("no audio output device")
    }

    fn unlock(&mut self) -> Result<(), Self::Error> {
        self.0.borrow_mut().unlocks += 1;
        Ok(())
    }

    fn submit(&mut self, _command: AudioCommand) -> Result<(), Self::Error> {
        self.0.borrow_mut().commands += 1;
        Ok(())
    }

    fn stop(&mut self) {
        self.0.borrow_mut().stops += 1;
    }

    fn state(&self) -> AudioOutputState {
        self.0.borrow().state
    }
}

struct FailingUnlockSink(Rc<RefCell<Trace>>);

impl AudioSink for FailingUnlockSink {
    type Error = &'static str;

    fn start(&mut self, _bank: &'static AudioBank) -> Result<(), Self::Error> {
        self.0.borrow_mut().state = AudioOutputState::Locked;
        Ok(())
    }

    fn unlock(&mut self) -> Result<(), Self::Error> {
        self.0.borrow_mut().unlocks += 1;
        Err("autoplay blocked permanently")
    }

    fn submit(&mut self, _command: AudioCommand) -> Result<(), Self::Error> {
        Ok(())
    }

    fn suspend(&mut self) {
        self.0.borrow_mut().suspends += 1;
        self.0.borrow_mut().state = AudioOutputState::Suspended;
    }

    fn resume(&mut self) -> Result<(), Self::Error> {
        self.0.borrow_mut().resumes += 1;
        self.0.borrow_mut().state = AudioOutputState::Ready;
        Ok(())
    }

    fn stop(&mut self) {
        self.0.borrow_mut().stops += 1;
        self.0.borrow_mut().state = AudioOutputState::Stopped;
    }

    fn state(&self) -> AudioOutputState {
        self.0.borrow().state
    }
}

#[test]
fn failed_start_never_clears_failure_or_retries_unlock_on_input() {
    let trace = Rc::new(RefCell::new(Trace::default()));
    let mut app = app();
    app.add_plugin(AudioPlugin::<_, 4>::with_capacity(
        FailingStartSink(trace.clone()),
        &BANK,
    ));
    let audio = app.audio().unwrap();
    assert_eq!(audio.state().unwrap().output, AudioOutputState::Failed);

    app.notify_host_interaction();
    let mut plugins = core::mem::take(&mut app.plugins);
    for _ in 0..3 {
        plugins[0].on_event(
            &mut app.world,
            &InputEvent::PointerDown {
                kind: crate::input::event::input::PointerKind::Mouse,
                id: 0,
                button: crate::input::event::input::PointerButton::Primary,
                x: Fixed::ZERO,
                y: Fixed::ZERO,
            },
        );
    }
    plugins[0].pre_render(&mut app.world);
    app.plugins = plugins;

    app.suspend();
    app.resume();
    assert_eq!(audio.state().unwrap().output, AudioOutputState::Failed);
    assert_eq!(trace.borrow().unlocks, 0);
    assert_eq!(trace.borrow().commands, 0);
    assert_eq!(trace.borrow().suspends, 0);
    assert_eq!(trace.borrow().resumes, 0);
    drop(app);
    assert_eq!(trace.borrow().stops, 0);
}

#[test]
fn failed_unlock_does_not_retry_or_reset_on_lifecycle_hooks() {
    let trace = Rc::new(RefCell::new(Trace::default()));
    let mut app = app();
    app.add_plugin(AudioPlugin::<_, 4>::with_capacity(
        FailingUnlockSink(trace.clone()),
        &BANK,
    ));
    let audio = app.audio().unwrap();
    assert_eq!(audio.state().unwrap().output, AudioOutputState::Locked);

    app.notify_host_interaction();
    assert_eq!(audio.state().unwrap().output, AudioOutputState::Failed);
    assert_eq!(trace.borrow().unlocks, 1);

    app.notify_host_interaction();
    app.suspend();
    app.resume();
    assert_eq!(audio.state().unwrap().output, AudioOutputState::Failed);
    assert_eq!(trace.borrow().unlocks, 1);
    assert_eq!(trace.borrow().suspends, 0);
    assert_eq!(trace.borrow().resumes, 0);

    // on_quit stops the started sink once while preserving Failed status.
    let mut plugins = core::mem::take(&mut app.plugins);
    plugins[0].on_quit(&mut app.world);
    app.plugins = plugins;
    assert_eq!(audio.state().unwrap().output, AudioOutputState::Failed);
    assert_eq!(trace.borrow().stops, 1);
    drop(app);
    assert_eq!(trace.borrow().stops, 1);
}

#[test]
fn on_quit_and_drop_only_stop_sink_once() {
    let trace = Rc::new(RefCell::new(Trace::default()));
    let mut app = app();
    app.add_plugin(AudioPlugin::<_, 4>::with_capacity(
        MockSink(trace.clone()),
        &BANK,
    ));
    let mut plugins = core::mem::take(&mut app.plugins);
    plugins[0].on_quit(&mut app.world);
    plugins[0].on_quit(&mut app.world);
    app.plugins = plugins;
    assert_eq!(trace.borrow().stops, 1);
    drop(app);
    assert_eq!(trace.borrow().stops, 1);
}

#[test]
fn bus_gains_propagate_reactively_through_audio_state_signal() {
    use crate::audio::MixBus;

    let trace = Rc::new(RefCell::new(Trace::default()));
    let mut app = app();
    app.add_plugin(AudioPlugin::<_, 4>::with_capacity(MockSink(trace), &BANK));
    let audio = app.audio().unwrap();
    let state = audio.state_signal().unwrap();
    let observed = Rc::new(RefCell::new(0_u8));
    let observed_for_effect = Rc::clone(&observed);
    let _effect = Effect::new(move || {
        *observed_for_effect.borrow_mut() = state.get().bus_gain(MixBus::MUSIC);
    });
    assert_eq!(*observed.borrow(), u8::MAX);

    // Warm up effect scheduling once, then verify steady-state bus_gain updates + flush allocate 0 bytes.
    assert!(audio.set_bus_gain(MixBus::MUSIC, 128));
    crate::core::reactive::flush_signal_dirty(&mut app.world);
    assert_eq!(*observed.borrow(), 128);

    let allocs = crate::test_support::tracked_allocations(|| {
        assert!(audio.set_bus_gain(MixBus::MUSIC, 96));
        crate::core::reactive::flush_signal_dirty(&mut app.world);
    });
    assert_eq!(allocs, 0);
    assert_eq!(audio.state().unwrap().bus_gain(MixBus::MUSIC), 96);
    assert_eq!(audio.state().unwrap().bus_gains[MixBus::MUSIC.index()], 96);
    assert_eq!(*observed.borrow(), 96);
}
