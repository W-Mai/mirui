use super::*;
use crate::core::model::BindType;
use crate::prelude::*;
use crate::ui::widgets::{TextDocument, TextSelection};

#[derive(Default)]
struct AppKeys(u32);

#[cfg(feature = "perf")]
#[test]
fn native_state_trace_keeps_lifecycle_work_separate_from_editor_reconciliation() {
    use crate::core::perf::{Capture, DEFAULT_TRACE_BUDGET};

    let _serial = crate::core::perf::tests::SERIAL.lock().unwrap();
    let (mut app, _, _, _) = fixture();
    app.with_input_method(InputMethod::native());
    let expected = native_state(&mut app.world, 0).unwrap();
    let mut capture = Capture::new(DEFAULT_TRACE_BUDGET).unwrap();
    assert_eq!(native_state(&mut app.world, 0).unwrap(), expected);
    let mut spans: alloc::vec::Vec<crate::core::perf::PerfEvent> = alloc::vec::Vec::new();
    let mut registered_drops = 0;
    capture.drain_events(|info, records| {
        if records.is_empty() && info.track != 0 {
            registered_drops += info.status.dropped;
        }
        spans.extend(records.iter().filter_map(|record| record.span()).copied());
    });
    let outer = spans
        .iter()
        .find(|span| span.name == "text_input.native_state")
        .unwrap();
    let flush = spans
        .iter()
        .find(|span| span.name == "text_input.flush")
        .unwrap();
    let editor = spans
        .iter()
        .find(|span| span.name == "text_input.reconcile")
        .unwrap();
    assert!(outer.start_ns <= flush.start_ns && flush.end_ns <= outer.end_ns);
    assert!(flush.start_ns <= editor.start_ns && editor.end_ns <= flush.end_ns);
    assert!(editor.depth > flush.depth);
    assert!(spans.iter().any(|span| {
        span.name == "lifecycle.prepare"
            && flush.start_ns <= span.start_ns
            && span.end_ns <= editor.start_ns
    }));
    assert_eq!(registered_drops, 0);
    assert_eq!(capture.status().invalid, 0);
    assert_eq!(capture.status().open_scopes, 0);
}

#[crate::event]
fn app_key(_event: event!(Key), count: res!(mut AppKeys)) {
    count.0 += 1;
}

#[test]
fn focused_editors_consume_positions_without_inserting_text_or_leaking_game_input() {
    use crate::input::event::input::{InputEvent, KEY_UNKNOWN, PhysicalKey};
    let (mut app, editor, _, _) = fixture();
    app.add_resource(AppKeys::default());
    app.on_event(Key::EVENT, app_key::callback());
    app.with_input_method(InputMethod::native());
    let session = native_state(&mut app.world, 0).unwrap().session;
    for pressed in [true, false] {
        for modifiers in [
            KeyModifiers::default(),
            KeyModifiers {
                control: true,
                alt: true,
                ..Default::default()
            },
        ] {
            native(
                &mut app,
                InputEvent::Key {
                    code: KEY_UNKNOWN,
                    physical: Some(PhysicalKey::KeyW),
                    pressed,
                    modifiers: Some(modifiers),
                    repeat: Some(false),
                },
            );
        }
    }
    assert_eq!(app.world.resource::<AppKeys>().unwrap().0, 0);
    assert!(
        app.world
            .get::<TextEditing>(editor)
            .unwrap()
            .read(|text| text.is_empty())
    );
    native(&mut app, session.preedit("ni", Some(2..2)));
    native(
        &mut app,
        InputEvent::Key {
            code: KEY_UNKNOWN,
            physical: Some(PhysicalKey::F1),
            pressed: true,
            modifiers: None,
            repeat: None,
        },
    );
    assert_eq!(app.world.resource::<AppKeys>().unwrap().0, 0);
    native(&mut app, session.commit("你"));
    assert!(
        app.world
            .get::<TextEditing>(editor)
            .unwrap()
            .read(|text| text == "你")
    );
    app.world.resource_mut::<FocusState>().unwrap().focused = None;
    super::super::delivery::flush(&mut app.world).unwrap();
    native(
        &mut app,
        InputEvent::Key {
            code: KEY_UNKNOWN,
            physical: Some(PhysicalKey::KeyW),
            pressed: true,
            modifiers: None,
            repeat: None,
        },
    );
    assert_eq!(app.world.resource::<AppKeys>().unwrap().0, 1);
}

#[crate::model]
#[derive(Default)]
struct Provider {
    session: Option<TextInputSession>,
    calls: u32,
}
#[crate::model]
impl Provider {
    fn update(&mut self, state: Option<TextInputState>) {
        self.session = state.map(|state| state.session);
        self.calls += 1;
    }
    fn session(&self) -> Option<TextInputSession> {
        self.session
    }
}
#[crate::event]
fn changed(event: event!(TextInputChanged), provider: model!(Provider)) {
    provider.update(event.state);
}

#[crate::event]
fn spelling(provider: model!(Provider), commands: commands!()) {
    if let Some(session) = provider.session() {
        commands.text_input().preedit(session, "ni", Some(2..2));
    }
}

#[crate::compose]
fn panel(provider: model!(Provider)) -> (Entity, Entity) {
    let editor = ui! {
        TextInput (width: 160, height: 36, capacity: 32, preedit_capacity: 8)
    };
    let key = ui! {
        View (width: 24, height: 24) [
            PointerFocus::Preserve,
        ] on Tap(spelling::callback(provider))
    };
    (editor, key)
}

type TestApp = App<crate::surface::framebuf::FramebufSurface<fn(&[u8], PhysicalRect)>>;
type ProviderModel = <Provider as BindType>::Shared;
fn fixture() -> (TestApp, Entity, Entity, ProviderModel) {
    let mut app = App::headless(200, 100);
    let provider = app.add_model(Provider::default()).finish();
    app.with_input_method(InputMethod::software(
        (changed::callback(provider.clone()),),
    ));
    let root = app.spawn_root().id();
    let (editor, key) = app.compose(root, panel(provider.clone()));
    app.world.resource_mut::<FocusState>().unwrap().focused = Some(editor);
    super::super::delivery::flush(&mut app.world).unwrap();
    (app, editor, key, provider)
}
fn run(app: &mut TestApp, request: Request) {
    enqueue(&mut app.world, request);
    flush(&mut app.world);
}
fn preview(session: TextInputSession, text: &'static str) -> Request {
    Request::Preedit(
        session,
        CompositionUpdated {
            text: text.into(),
            selection: Some(text.len()..text.len()),
        },
    )
}

fn native(app: &mut TestApp, event: crate::surface::InputEvent) {
    crate::input::event::deliver_input(&mut app.world, None, &event, 0, 200, 100);
}

#[crate::event]
fn software_select_and_copy(
    event: event!(Key),
    provider: model!(Provider),
    commands: commands!(),
) -> bool {
    use crate::input::event::input::{KEY_A, KEY_C, KeyModifiers};
    if event.code != crate::input::event::input::KEY_RETURN || !event.pressed {
        return false;
    }
    if let Some(session) = provider.session() {
        for code in [KEY_A, KEY_C] {
            commands.text_input().key(
                session,
                Key {
                    physical: None,
                    code,
                    pressed: true,
                    modifiers: Some(KeyModifiers {
                        control: true,
                        ..Default::default()
                    }),
                    repeat: Some(false),
                },
            );
        }
    }
    true
}

#[test]
fn software_keys_use_selection_defaults_without_reentering_the_input_method() {
    use crate::input::event::input::{InputEvent, KEY_RETURN};
    use crate::ui::clipboard;
    let (mut app, editor, _, provider) = fixture();
    app.with_input_method(InputMethod::software((
        changed::callback(provider.clone()),
        software_select_and_copy::callback(provider.clone()),
    )));
    super::super::delivery::flush(&mut app.world).unwrap();
    let session = provider.session().unwrap();
    run(
        &mut app,
        Request::Commit(session, TextCommitted::new("software")),
    );
    native(
        &mut app,
        InputEvent::Key {
            physical: None,
            code: KEY_RETURN,
            pressed: true,
            modifiers: None,
            repeat: Some(false),
        },
    );
    assert_eq!(
        app.world.get::<TextEditing>(editor).unwrap().selection(),
        TextSelection {
            anchor: 0,
            cursor: 8
        }
    );
    let write = clipboard::tests::take_write(&mut app.world).unwrap();
    assert_eq!(write.data().plain_text(), Ok("software"));
    assert!(
        service(&app.world)
            .unwrap()
            .state
            .borrow()
            .pending
            .is_empty()
    );
}

#[test]
fn copy_shortcut_uses_formal_selection_without_ending_composition() {
    use crate::input::event::input::{InputEvent, KEY_A, KEY_C, KeyModifiers};
    use crate::ui::clipboard;

    let (mut app, editor, _, _) = fixture();
    app.with_input_method(InputMethod::native());
    let session = native_state(&mut app.world, 0).unwrap().session;
    native(&mut app, session.commit("A中🙂"));
    let shortcut = |code| InputEvent::Key {
        physical: None,
        code,
        pressed: true,
        modifiers: Some(KeyModifiers {
            meta: true,
            ..Default::default()
        }),
        repeat: Some(false),
    };
    native(&mut app, shortcut(KEY_A));
    let selection = app.world.get::<TextEditing>(editor).unwrap().selection();
    assert_eq!(
        selection,
        TextSelection {
            anchor: 0,
            cursor: 8
        }
    );
    native(&mut app, session.preedit("ni", Some(2..2)));
    native(&mut app, shortcut(KEY_C));
    let write = clipboard::tests::take_write(&mut app.world).unwrap();
    assert_eq!(write.data().plain_text(), Ok("A中🙂"));
    let input = app.world.get::<TextEditing>(editor).unwrap();
    assert_eq!(input.selection(), selection);
    assert!(input.read(|text| text == "A中🙂"));
    assert!(
        service(&app.world)
            .unwrap()
            .state
            .borrow()
            .active
            .as_ref()
            .unwrap()
            .composition
            .is_some()
    );
    native(&mut app, session.commit("你"));
    assert!(
        app.world
            .get::<TextEditing>(editor)
            .unwrap()
            .read(|text| text == "你")
    );
}

#[derive(Default)]
struct CutObserved(alloc::vec::Vec<alloc::string::String>);

#[crate::event]
fn observe_cut_end(
    node: entity!(),
    event: event!(CompositionEnded),
    editors: query!(TextEditing),
    seen: res!(mut CutObserved),
) {
    assert_eq!(event.reason, CompositionEndReason::Interrupted);
    editors
        .get(node)
        .unwrap()
        .read(|text| seen.0.push(text.into()));
}

#[test]
fn clipboard_cut_ends_composition_after_editing_and_rejects_late_session_input() {
    use crate::ui::clipboard;
    let (mut app, editor, _, _) = fixture();
    app.add_resource(CutObserved::default());
    crate::input::event::runtime::install_entity(
        &mut app.world,
        editor,
        CompositionEnded::EVENT,
        observe_cut_end::callback::<crate::input::event::callback::NodeContext>(),
    )
    .unwrap();
    app.with_input_method(InputMethod::native());
    let session = native_state(&mut app.world, 0).unwrap().session;
    native(&mut app, session.commit("A中🙂Z"));
    app.world
        .get_mut::<TextEditing>(editor)
        .unwrap()
        .set_selection(TextSelection {
            anchor: 8,
            cursor: 1,
        })
        .unwrap();
    native(&mut app, session.preedit("ni", Some(2..2)));
    let mut queue = crate::ecs::commands::CommandQueue::bounded(
        crate::ecs::CommandCapacity::new().clipboard(1),
    )
    .unwrap();
    let mut batch = queue.begin();
    batch.commands().clipboard().cut(editor);
    batch.finish(&mut app.world).unwrap();
    let write = clipboard::tests::take_write(&mut app.world).unwrap();
    assert_eq!(write.data().plain_text(), Ok("中🙂"));
    assert!(app.world.resource::<CutObserved>().unwrap().0.is_empty());
    clipboard::complete(&mut app.world, &write.complete(Ok(())));
    assert_eq!(&app.world.resource::<CutObserved>().unwrap().0[..], &["AZ"]);
    app.world
        .get::<TextEditing>(editor)
        .unwrap()
        .read_display(|text| assert_eq!(text, "AZ"));
    native(&mut app, session.commit("stale"));
    app.world
        .get::<TextEditing>(editor)
        .unwrap()
        .read(|text| assert_eq!(text, "AZ"));
    let next = native_state(&mut app.world, 0).unwrap().session;
    assert_ne!(next, session);
    native(&mut app, next.commit("新"));
    app.world
        .get::<TextEditing>(editor)
        .unwrap()
        .read(|text| assert_eq!(text, "A新Z"));
}

#[test]
fn native_composition_borrows_payload_and_keeps_empty_preview_until_commit() {
    let (mut app, editor, _, _) = fixture();
    app.with_input_method(InputMethod::native());
    let session = native_state(&mut app.world, 0).unwrap().session;
    let text = alloc::string::String::from("A中🙂");
    let pointer = text.as_ptr();
    let event = session.commit(text);
    let crate::surface::InputEvent::TextInput(TextInputEvent(Request::Commit(_, text))) = &event
    else {
        panic!("native commit")
    };
    assert_eq!(text.text().as_ptr(), pointer);
    native(&mut app, event);
    let allocations = crate::test_support::tracked_allocations(|| {
        native(&mut app, session.preedit("ni", Some(2..2)));
        native(&mut app, session.preedit("", Some(0..0)));
        assert!(
            service(&app.world)
                .unwrap()
                .state
                .borrow()
                .active
                .as_ref()
                .unwrap()
                .composition
                .is_some()
        );
        native(&mut app, session.commit("你"));
        assert_eq!(native_state(&mut app.world, 0).unwrap().session, session);
    });
    assert_eq!(allocations, 0);
    app.world
        .get::<TextEditing>(editor)
        .unwrap()
        .read_display(|text| assert_eq!(text, "A中🙂你"));
    let state = service(&app.world).unwrap();
    let state = state.state.borrow();
    assert!(state.active.as_ref().unwrap().composition.is_none());
    assert_eq!(state.pending.capacity(), 0);
}

#[test]
fn native_sessions_reject_retired_targets_foreign_apps_and_software_tokens() {
    let (mut app, editor, _, provider) = fixture();
    let software = provider.session().unwrap();
    app.with_input_method(InputMethod::native());
    let first = native_state(&mut app.world, 0).unwrap().session;
    native(&mut app, software.commit("old"));
    app.world.resource_mut::<FocusState>().unwrap().focused = None;
    assert!(native_state(&mut app.world, 0).is_none());
    app.world.resource_mut::<FocusState>().unwrap().focused = Some(editor);
    let next = native_state(&mut app.world, 0).unwrap().session;
    assert_ne!(first, next);
    native(&mut app, first.commit("old"));
    let (mut other, _, _, _) = fixture();
    other.with_input_method(InputMethod::native());
    let foreign = native_state(&mut other.world, 0).unwrap().session;
    native(&mut app, foreign.commit("foreign"));
    native(&mut app, next.preedit("ni", Some(2..2)));
    native(&mut app, next.cancel());
    app.world
        .get::<TextEditing>(editor)
        .unwrap()
        .read_display(|text| assert_eq!(text, ""));
    native(&mut app, next.commit("OK"));
    app.world
        .get::<TextEditing>(editor)
        .unwrap()
        .read_display(|text| assert_eq!(text, "OK"));
}

#[test]
fn native_service_is_lazy_and_native_mode_does_not_notify_the_software_provider() {
    let mut empty = App::headless(200, 100);
    assert!(native_state(&mut empty.world, 0).is_none());
    assert!(service(&empty.world).is_none());
    let (mut app, _, _, provider) = fixture();
    run(&mut app, Request::Mode(TextInputMode::Native));
    assert_eq!(provider.session(), None);
    let state = native_state(&mut app.world, 0).unwrap();
    native(&mut app, state.session.commit("OK"));
    assert_eq!(provider.session(), None);
    run(&mut app, Request::Mode(TextInputMode::Software));
    let software = provider.session().unwrap();
    assert!(native_state(&mut app.world, 0).is_none());
    native(&mut app, software.commit("wrong producer"));
    assert_eq!(provider.session(), Some(software));
}

#[test]
fn composition_is_display_only_and_confirmed_text_replaces_the_original_selection() {
    let (mut app, editor, _, provider) = fixture();
    let document = app.add_model(TextDocument::new()).finish();
    document.set_text("A🙂Z").unwrap();
    let mut editing = TextEditing::new(document.clone());
    editing
        .set_selection(TextSelection {
            anchor: 1,
            cursor: 5,
        })
        .unwrap();
    app.world.insert(editor, editing);
    super::super::delivery::flush(&mut app.world).unwrap();
    let session = provider.session().unwrap();
    let allocations = crate::test_support::tracked_allocations(|| {
        run(&mut app, preview(session, "ni"));
        document.read(|text| assert_eq!(text, "A🙂Z"));
        app.world
            .get::<TextEditing>(editor)
            .unwrap()
            .read_display(|text| assert_eq!(text, "AniZ"));
        run(&mut app, Request::Commit(session, TextCommitted::new("你")));
        document.read(|text| assert_eq!(text, "A你Z"));
        assert_eq!(app.world.get::<TextEditing>(editor).unwrap().cursor(), 4);
    });
    assert_eq!(allocations, 0);
    assert_eq!(provider.session(), Some(session));
}

#[test]
fn event_commands_keep_focus_and_deliver_after_the_outer_snapshot_is_released() {
    let (mut app, editor, key, _) = fixture();
    super::super::delivery::dispatch_gesture(
        &mut app.world,
        &crate::input::event::gesture::GestureEvent::Tap {
            target: key,
            x: Fixed::ZERO,
            y: Fixed::ZERO,
        },
        1,
    )
    .unwrap();
    super::super::delivery::flush(&mut app.world).unwrap();
    assert_eq!(
        app.world.resource::<FocusState>().unwrap().focused,
        Some(editor)
    );
    app.world
        .get::<TextEditing>(editor)
        .unwrap()
        .read_display(|text| assert_eq!(text, "ni"));
}

#[test]
fn external_edits_focus_and_component_replacement_retire_old_sessions() {
    let (mut app, editor, _, provider) = fixture();
    let document = app.add_model(TextDocument::new()).finish();
    app.world.insert(editor, TextEditing::new(document.clone()));
    super::super::delivery::flush(&mut app.world).unwrap();
    let old = provider.session().unwrap();
    run(&mut app, preview(old, "ni"));
    document.set_text("external").unwrap();
    run(&mut app, Request::Commit(old, TextCommitted::new("wrong")));
    document.read(|text| assert_eq!(text, "external"));
    assert_ne!(provider.session(), Some(old));
    app.world
        .get::<TextEditing>(editor)
        .unwrap()
        .read_display(|text| assert_eq!(text, "external"));
    let old = provider.session().unwrap();
    app.world.resource_mut::<FocusState>().unwrap().focused = None;
    flush(&mut app.world);
    app.world.resource_mut::<FocusState>().unwrap().focused = Some(editor);
    run(&mut app, Request::Commit(old, TextCommitted::new("wrong")));
    document.read(|text| assert_eq!(text, "external"));
    let old = provider.session().unwrap();
    app.world.insert(editor, TextEditing::default());
    run(&mut app, Request::Commit(old, TextCommitted::new("wrong")));
    assert!(app.world.get::<TextEditing>(editor).unwrap().is_empty());
}

#[test]
fn oversized_preview_clears_display_but_later_valid_updates_recover() {
    let (mut app, editor, _, provider) = fixture();
    let session = provider.session().unwrap();
    run(&mut app, preview(session, "ni"));
    run(&mut app, preview(session, "too long to fit"));
    app.world
        .get::<TextEditing>(editor)
        .unwrap()
        .read_display(|text| assert_eq!(text, ""));
    assert_eq!(provider.session(), Some(session));
    run(&mut app, preview(session, "n"));
    app.world
        .get::<TextEditing>(editor)
        .unwrap()
        .read_display(|text| assert_eq!(text, "n"));
    run(&mut app, Request::Cancel(session));
    assert!(app.world.get::<TextEditing>(editor).unwrap().is_empty());
    app.world
        .get::<TextEditing>(editor)
        .unwrap()
        .read_display(|text| assert_eq!(text, ""));
}

#[test]
fn rejected_commit_still_ends_composition_and_modes_do_not_reuse_tokens() {
    #[crate::compose]
    fn reject() -> Entity {
        ui! {
            TextInput () on TextCommitted(|_| true)
        }
    }
    let (mut app, _, _, provider) = fixture();
    let root = app.spawn_root().id();
    let editor = app.compose(root, reject());
    app.world.resource_mut::<FocusState>().unwrap().focused = Some(editor);
    flush(&mut app.world);
    let session = provider.session().unwrap();
    run(&mut app, preview(session, "ni"));
    run(&mut app, Request::Commit(session, TextCommitted::new("你")));
    app.world
        .get::<TextEditing>(editor)
        .unwrap()
        .read_display(|text| assert_eq!(text, ""));
    assert!(
        service(&app.world)
            .unwrap()
            .state
            .borrow()
            .active
            .as_ref()
            .unwrap()
            .composition
            .is_none()
    );
    run(&mut app, Request::Mode(TextInputMode::Native));
    assert!(provider.session().is_none());
    run(&mut app, Request::Mode(TextInputMode::Software));
    assert_ne!(provider.session(), Some(session));
    run(
        &mut app,
        Request::Commit(session, TextCommitted::new("wrong")),
    );
    assert!(app.world.get::<TextEditing>(editor).unwrap().is_empty());
}

#[test]
fn host_unavailability_cancels_without_dropping_the_editors_focus() {
    let (mut app, editor, _, provider) = fixture();
    let session = provider.session().unwrap();
    run(&mut app, preview(session, "ni"));
    app.suspend();
    assert!(provider.session().is_none());
    app.world
        .get::<TextEditing>(editor)
        .unwrap()
        .read_display(|text| assert_eq!(text, ""));
    app.resume();
    assert_ne!(provider.session(), Some(session));
    assert!(provider.session().is_some());
}

#[derive(Default)]
struct Trace {
    updated: usize,
    changed: usize,
    keys: usize,
}
#[crate::event]
fn updated(
    entity: entity!(),
    event: event!(CompositionUpdated),
    editors: query!(TextEditing),
    trace: res!(mut Trace),
) {
    let editor = editors.get(entity).unwrap();
    assert!(editor.is_empty());
    editor.read_display(|display| assert_eq!(display, event.text()));
    trace.updated += 1;
}
#[crate::event]
fn document_changed(
    _event: event!(crate::ui::widgets::text_editing::Changed),
    trace: res!(mut Trace),
) {
    trace.changed += 1;
}

#[test]
fn composition_facts_use_all_callback_forms() {
    #[crate::compose]
    fn observed(started: Rc<Cell<usize>>, ended: Rc<Cell<usize>>) -> Entity {
        ui! {
            TextInput () on CompositionStarted { started.set(started.get() + 1); } on CompositionUpdated(updated::callback()) on CompositionEnded(move |event: &CompositionEnded| {
                assert_eq!(event.reason, CompositionEndReason::Committed);
                ended.set(ended.get() + 1);
            }) on TextEditing::Changed(document_changed::callback())
        }
    }
    let (mut app, _, _, provider) = fixture();
    app.add_resource(Trace::default());
    let started = Rc::new(Cell::new(0));
    let ended = Rc::new(Cell::new(0));
    let root = app.spawn_root().id();
    let editor = app.compose(root, observed(started.clone(), ended.clone()));
    app.world.resource_mut::<FocusState>().unwrap().focused = Some(editor);
    flush(&mut app.world);
    let session = provider.session().unwrap();
    run(&mut app, preview(session, "ni"));
    run(&mut app, Request::Commit(session, TextCommitted::new("你")));
    assert_eq!(started.get(), 1);
    assert_eq!(ended.get(), 1);
    let trace = app.world.resource::<Trace>().unwrap();
    assert_eq!(trace.updated, 1);
    assert_eq!(trace.changed, 1);
}

#[crate::event]
fn move_selection(
    entity: entity!(),
    _event: event!(TextCommitted),
    editors: query!(mut TextEditing),
) -> bool {
    editors
        .get(entity)
        .unwrap()
        .set_selection(TextSelection {
            anchor: 0,
            cursor: 0,
        })
        .unwrap();
    false
}
#[test]
fn a_commit_listener_cannot_redirect_a_frozen_composition_to_another_selection() {
    #[crate::compose]
    fn observed() -> Entity {
        ui! {
            TextInput () [
                TextEditing::default().with_text("AB").unwrap(),
            ] on TextCommitted(move_selection::callback())
        }
    }
    let (mut app, _, _, provider) = fixture();
    let root = app.spawn_root().id();
    let editor = app.compose(root, observed());
    app.world.resource_mut::<FocusState>().unwrap().focused = Some(editor);
    flush(&mut app.world);
    let session = provider.session().unwrap();
    run(&mut app, preview(session, "ni"));
    run(&mut app, Request::Commit(session, TextCommitted::new("你")));
    app.world
        .get::<TextEditing>(editor)
        .unwrap()
        .read_display(|text| assert_eq!(text, "AB"));
}

#[test]
fn requests_are_ordered_bounded_and_not_replayed_after_a_capacity_failure() {
    let (mut app, editor, _, provider) = fixture();
    let session = provider.session().unwrap();
    let capacity = service(&app.world).unwrap().state.borrow().capacity;
    for _ in 0..capacity + 2 {
        enqueue(
            &mut app.world,
            Request::Commit(session, TextCommitted::new("a")),
        );
    }
    flush(&mut app.world);
    assert_eq!(
        app.world.get::<TextEditing>(editor).unwrap().len(),
        capacity
    );
    flush(&mut app.world);
    assert_eq!(
        app.world.get::<TextEditing>(editor).unwrap().len(),
        capacity
    );
    enqueue(&mut app.world, Request::Mode(TextInputMode::Native));
    enqueue(
        &mut app.world,
        Request::Commit(session, TextCommitted::new("wrong")),
    );
    enqueue(&mut app.world, Request::Mode(TextInputMode::Software));
    flush(&mut app.world);
    assert_eq!(
        app.world.get::<TextEditing>(editor).unwrap().len(),
        capacity
    );
    assert_ne!(provider.session(), Some(session));
}

#[test]
fn a_failed_provider_replacement_keeps_the_current_session_and_callbacks() {
    let (mut app, _, _, provider) = fixture();
    let session = provider.session();
    app.with_input_method(InputMethod::software((
        changed::callback(provider.clone()),
        changed::callback(provider.clone()),
    )));
    assert_eq!(provider.session(), session);
    assert_eq!(
        service(&app.world)
            .unwrap()
            .state
            .borrow()
            .active
            .as_ref()
            .unwrap()
            .state
            .session,
        session.unwrap()
    );
}

#[crate::event]
fn provider_key(event: event!(Key), trace: res!(mut Trace)) -> bool {
    trace.keys += 1;
    event.code == crate::input::event::input::KEY_BACKSPACE
}

#[test]
fn software_keys_intercept_platform_input_but_do_not_reenter_for_provider_output() {
    use crate::input::event::input::{InputEvent, KEY_BACKSPACE, KEY_LEFT};
    let (mut app, editor, _, provider) = fixture();
    app.add_resource(Trace::default());
    app.with_input_method(InputMethod::software((
        changed::callback(provider.clone()),
        provider_key::callback(),
    )));
    let session = provider.session().unwrap();
    run(&mut app, Request::Commit(session, TextCommitted::new("ab")));
    let key = Key {
        physical: None,
        code: KEY_BACKSPACE,
        pressed: true,
        modifiers: None,
        repeat: None,
    };
    for code in [KEY_BACKSPACE, KEY_LEFT] {
        let root = app.root();
        crate::input::event::deliver_input(
            &mut app.world,
            root,
            &InputEvent::Key {
                physical: None,
                code,
                pressed: true,
                modifiers: None,
                repeat: None,
            },
            1,
            200,
            100,
        );
    }
    assert_eq!(app.world.resource::<Trace>().unwrap().keys, 2);
    assert_eq!(app.world.get::<TextEditing>(editor).unwrap().cursor(), 1);
    run(&mut app, Request::Key(session, key));
    app.world
        .get::<TextEditing>(editor)
        .unwrap()
        .read(|text| assert_eq!(text, "b"));
    assert_eq!(app.world.resource::<Trace>().unwrap().keys, 2);
    let root = app.root();
    crate::input::event::deliver_input(
        &mut app.world,
        root,
        &TextCommitted::new("ignored").into(),
        2,
        200,
        100,
    );
    assert_eq!(app.world.get::<TextEditing>(editor).unwrap().len(), 1);
}

#[test]
fn preedit_partial_and_full_frames_match_and_caret_tracks_display_layout() {
    use crate::surface::FramebufferAccess;
    let (mut app, editor, _, provider) = fixture();
    app.tick();
    app.render().unwrap();
    let session = provider.session().unwrap();
    for text in ["n", "ni", "n", ""] {
        run(&mut app, preview(session, text));
        app.tick();
        app.render_dirty().unwrap();
        let dirty = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        app.render().unwrap();
        assert_eq!(
            dirty.as_slice(),
            app.backend.framebuffer().read_pixels().unwrap().bytes()
        );
        assert!(
            super::super::widgets::text_editing::geometry::caret_rect(&app.world, editor).is_some()
        );
    }
}

#[test]
fn text_input_service_stays_absent_until_focused_and_preserves_pre_mount_unavailability() {
    use crate::input::event::input::InputEvent;

    let mut app = App::headless(160, 64);
    let root = app.spawn_root().id();

    // Bare app without editors never installs the text-input service.
    host_input(&app.world, &InputEvent::HostFocus { focused: false });
    observe(&app.world);
    flush(&mut app.world);
    assert!(!software_selected(&app.world));
    assert!(native_state(&mut app.world, 1).is_none());
    assert!(service_ref(&app.world).is_none());

    // Mounting an editor does not eagerly create the service, so host focus
    // lost before mount is still honored when the editor is later focused.
    #[crate::compose]
    fn bare_input() -> Entity {
        ui! {
            TextInput (width: 120)
        }
    }
    let editor = app.compose(root, bare_input());
    assert!(service_ref(&app.world).is_none());
    app.render().unwrap();
    // Auto-height intrinsic sizing still runs through the editor's hook.
    assert!(
        app.world
            .get::<crate::ui::ComputedRect>(editor)
            .unwrap()
            .0
            .h
            > Fixed::ZERO,
        "TextInput auto height should be sized through TextEditing"
    );

    app.world.resource_mut::<FocusState>().unwrap().focused = Some(editor);
    // Still unavailable (host focus bit = 1): service is lazily created with
    // unavailable = 1, so no native session activates until host focus returns.
    assert!(native_state(&mut app.world, 1).is_none());
    assert!(service_ref(&app.world).is_some());

    host_input(&app.world, &InputEvent::HostFocus { focused: true });
    assert!(native_state(&mut app.world, 0).is_some());
}

#[test]
fn raw_text_editing_component_lazily_activates_native_state_via_driver() {
    let mut app = App::headless(120, 48);
    let root = app.spawn_root().id();
    app.world.insert(root, TextEditing::default());
    assert!(service_ref(&app.world).is_none());

    app.world.resource_mut::<FocusState>().unwrap().focused = Some(root);
    let state = native_state(&mut app.world, 0);
    assert!(state.is_some());
    assert!(service_ref(&app.world).is_some());
}

#[test]
fn unified_caret_supports_builtin_shape_preservation_and_custom_editors() {
    use crate::input::event::focus::Focusable;

    // 1. Built-in TextEditing preserves custom CursorShape/blinking/ime_enabled while syncing rect.
    let (mut app, editor, _, _) = fixture();
    run(&mut app, Request::Mode(TextInputMode::Native));
    app.world.insert(
        editor,
        TextInputCaret::new()
            .with_shape(CursorShape::Block)
            .with_blinking(false)
            .with_ime(false),
    );
    app.tick();
    app.render().unwrap();
    let state = native_state(&mut app.world, 0).expect("builtin editor stays active");
    assert_eq!(state.cursor_shape, CursorShape::Block);
    assert!(!state.blinking);
    assert!(!state.ime_enabled);
    assert!(state.caret.is_some());
    assert_eq!(
        app.world.get::<TextInputCaret>(editor).unwrap().rect,
        state.caret
    );

    // 2. Custom `[Focusable, TextInputCaret]` editor (no TextEditing) drives native_state & composition.
    let mut custom_app = App::headless(200, 100);
    let root = custom_app.spawn_root().id();
    let custom_rect = Rect::new(10, 20, 1, 16);
    let mut custom_caret = TextInputCaret::new().with_shape(CursorShape::Underline);
    custom_caret.rect = Some(custom_rect);
    let custom = custom_app.compose(root, |cx| cx.spawn((Focusable, custom_caret)));
    assert!(has_active_or_possible(&custom_app.world));
    custom_app
        .world
        .resource_mut::<FocusState>()
        .unwrap()
        .focused = Some(custom);

    let custom_state = native_state(&mut custom_app.world, 0)
        .expect("custom TextInputCaret entity activates native text input");
    assert_eq!(custom_state.caret, Some(custom_rect));
    assert_eq!(custom_state.cursor_shape, CursorShape::Underline);
    assert!(custom_state.blinking);
    assert!(custom_state.ime_enabled);

    // Updating the caret component dynamically reflects on the next reconciliation.
    custom_app
        .world
        .get_mut::<TextInputCaret>(custom)
        .unwrap()
        .shape = CursorShape::Block;
    let updated = native_state(&mut custom_app.world, 0).unwrap();
    assert_eq!(updated.session, custom_state.session);
    assert_eq!(updated.cursor_shape, CursorShape::Block);

    // 3. `LiveCaretProvider` supplies a live caret rect when `TextInputCaret.rect` is `None`.
    fn live_rect(_world: &World, _entity: Entity) -> Option<Rect> {
        Some(Rect::new(42, 84, 1, 16))
    }
    custom_app
        .world
        .get_mut::<TextInputCaret>(custom)
        .unwrap()
        .rect = None;
    custom_app
        .world
        .insert(custom, LiveCaretProvider(live_rect));
    let live_state = native_state(&mut custom_app.world, 0).unwrap();
    assert_eq!(live_state.caret, Some(Rect::new(42, 84, 1, 16)));
}
