use super::*;
use crate::app::App;
use crate::test_support::tracked_allocations;
use crate::ui::widgets::TextDocument;

type TestApp =
    App<crate::surface::framebuf::FramebufSurface<fn(&[u8], crate::types::PhysicalRect)>>;

fn fixture() -> (TestApp, Entity) {
    let mut app = App::headless(32, 32);
    app.with_widget(super::super::view());
    let root = app.spawn_root().id();
    app.world.insert(root, TextEditing::default());
    crate::ui::lifecycle::prepare(&mut app.world);
    (app, root)
}

#[test]
fn crlf_navigation_selection_and_deletion_keep_the_pair_intact() {
    const TEXT: &str = "A\r\nB";
    for shared in [false, true] {
        for (edit, cursor) in [(Edit::Backspace, 3), (Edit::Delete, 1)] {
            let (mut app, node) = fixture();
            let mut editor = if shared {
                let document = app.add_model(TextDocument::new()).finish();
                document.set_text(TEXT).unwrap();
                TextEditing::new(document)
            } else {
                TextEditing::default().with_text(TEXT).unwrap()
            };
            editor
                .set_selection(TextSelection {
                    anchor: cursor,
                    cursor,
                })
                .unwrap();
            app.world.insert(node, editor);
            apply(&mut app.world, node, edit).unwrap();
            let editor = app.world.get::<TextEditing>(node).unwrap();
            assert_eq!(editor.cursor(), 1);
            editor.read(|text| assert_eq!(text, "AB"));
        }

        let (mut app, node) = fixture();
        let mut editor = if shared {
            let document = app.add_model(TextDocument::new()).finish();
            document.set_text(TEXT).unwrap();
            TextEditing::new(document)
        } else {
            TextEditing::default().with_text(TEXT).unwrap()
        };
        editor
            .set_selection(TextSelection {
                anchor: 1,
                cursor: 1,
            })
            .unwrap();
        app.world.insert(node, editor);
        apply(
            &mut app.world,
            node,
            Edit::Navigate(Navigation::Right, true),
        )
        .unwrap();
        let editor = app.world.get::<TextEditing>(node).unwrap();
        assert_eq!(
            editor.selection(),
            TextSelection {
                anchor: 1,
                cursor: 3
            }
        );
        editor.read(|text| assert_eq!(text.slice(editor.selection().range()), "\r\n"));
        apply(&mut app.world, node, Edit::Navigate(Navigation::Left, true)).unwrap();
        assert_eq!(app.world.get::<TextEditing>(node).unwrap().cursor(), 1);
        apply(
            &mut app.world,
            node,
            Edit::Navigate(Navigation::Right, false),
        )
        .unwrap();
        assert_eq!(app.world.get::<TextEditing>(node).unwrap().cursor(), 3);
        apply(
            &mut app.world,
            node,
            Edit::Navigate(Navigation::Left, false),
        )
        .unwrap();
        assert_eq!(app.world.get::<TextEditing>(node).unwrap().cursor(), 1);
    }
}

#[test]
fn editing_systems_follow_component_presence_without_reinstallation() {
    use crate::ecs::{MonoClock, SystemScheduler};
    use crate::ui::widgets::text_editing::CursorBlinkPhase;

    let (mut app, node) = fixture();
    app.world.remove::<TextEditing>(node);
    app.world.insert_resource(MonoClock::new(|| 750_000_000));
    let mut scheduler = SystemScheduler::new();
    scheduler.add(normalize_selections::system());
    scheduler.add(cursor_blink::system());
    assert_eq!(
        tracked_allocations(|| scheduler.run_all(&mut app.world).unwrap()),
        0
    );
    assert!(scheduler.iter().all(|system| system.call_count == 0));
    assert!(app.world.resource::<CursorBlinkPhase>().is_none());

    let document = app.add_model(TextDocument::new()).finish();
    document.set_text("A中").unwrap();
    let mut editor = TextEditing::new(document.clone());
    editor
        .set_selection(TextSelection {
            anchor: 0,
            cursor: 4,
        })
        .unwrap();
    app.world.insert(node, editor);
    document.set_text("A").unwrap();
    scheduler.run_all(&mut app.world).unwrap();
    assert!(scheduler.iter().all(|system| system.call_count == 1));
    assert_eq!(
        app.world.get::<TextEditing>(node).unwrap().selection.cursor,
        1
    );
    assert!(!app.world.resource::<CursorBlinkPhase>().unwrap().0);

    app.world.remove::<TextEditing>(node);
    app.world.insert_resource(MonoClock::new(|| 1_000_000_000));
    scheduler.run_all(&mut app.world).unwrap();
    assert!(scheduler.iter().all(|system| system.call_count == 1));
    assert!(!app.world.resource::<CursorBlinkPhase>().unwrap().0);
    app.world.insert(node, TextEditing::new(document));
    scheduler.run_all(&mut app.world).unwrap();
    assert!(scheduler.iter().all(|system| system.call_count == 2));
    assert!(app.world.resource::<CursorBlinkPhase>().unwrap().0);
}

#[test]
fn local_and_shared_inputs_apply_the_same_unicode_editing_rules() {
    for shared in [false, true] {
        let (mut app, node) = fixture();
        if shared {
            let document = app.add_model(TextDocument::new()).finish();
            app.world.insert(node, TextEditing::new(document));
        }
        apply(&mut app.world, node, Edit::Replace("A中🙂Z")).unwrap();
        app.world
            .get_mut::<TextEditing>(node)
            .unwrap()
            .set_selection(TextSelection {
                anchor: 8,
                cursor: 1,
            })
            .unwrap();
        apply(&mut app.world, node, Edit::Replace("é")).unwrap();
        let editor = app.world.get::<TextEditing>(node).unwrap();
        editor.read(|text| assert_eq!(text, "AéZ"));
        assert_eq!(editor.cursor(), 3);
        apply(&mut app.world, node, Edit::Navigate(Navigation::Left, true)).unwrap();
        assert_eq!(
            app.world.get::<TextEditing>(node).unwrap().selection(),
            TextSelection {
                anchor: 3,
                cursor: 1
            }
        );
        apply(&mut app.world, node, Edit::Backspace).unwrap();
        apply(&mut app.world, node, Edit::Delete).unwrap();
        app.world
            .get::<TextEditing>(node)
            .unwrap()
            .read(|text| assert_eq!(text, "A"));
    }
}

#[test]
fn invalid_replacements_leave_content_selection_and_revision_unchanged() {
    let (mut app, node) = fixture();
    app.world.insert(
        node,
        TextEditing::default()
            .with_capacity(4)
            .unwrap()
            .with_text("中")
            .unwrap(),
    );
    for text in ["🙂", "\n", "\0"] {
        apply(&mut app.world, node, Edit::Replace(text)).unwrap();
        let editor = app.world.get::<TextEditing>(node).unwrap();
        editor.read(|text| assert_eq!(text, "中"));
        assert_eq!(editor.cursor(), 3);
    }
    app.world
        .get_mut::<TextEditing>(node)
        .unwrap()
        .selection_revision = u64::MAX;
    apply(&mut app.world, node, Edit::Backspace).unwrap();
    app.world
        .get::<TextEditing>(node)
        .unwrap()
        .read(|text| assert_eq!(text, "中"));
}

#[test]
fn checked_edit_reports_rejection_without_changing_document_or_selection() {
    let (mut app, node) = fixture();
    app.world.insert(
        node,
        TextEditing::default()
            .with_capacity(4)
            .unwrap()
            .with_text("中")
            .unwrap(),
    );
    for (text, error) in [
        (
            "🙂",
            TextEditError::Capacity {
                required: 7,
                capacity: 4,
            },
        ),
        ("\n", TextEditError::ControlCharacter),
    ] {
        assert_eq!(
            apply_checked(&mut app.world, node, Edit::Replace(text)),
            Err(EditFailure::Rejected(error))
        );
        let editor = app.world.get::<TextEditing>(node).unwrap();
        editor.read(|text| assert_eq!(text, "中"));
        assert_eq!(editor.cursor(), 3);
    }
    app.world
        .get_mut::<TextEditing>(node)
        .unwrap()
        .selection_revision = u64::MAX;
    assert_eq!(
        apply_checked(&mut app.world, node, Edit::Backspace),
        Err(EditFailure::Rejected(TextEditError::RevisionExhausted))
    );
    app.world.despawn(node);
    assert_eq!(
        apply_checked(&mut app.world, node, Edit::Replace("A")),
        Err(EditFailure::Unavailable)
    );
}

#[test]
fn checked_edit_separates_committed_content_from_failed_notification_delivery() {
    use crate::input::event::{EventCapacity, runtime};
    use crate::prelude::*;
    let mut app = App::builder(FramebufSurface::headless(32, 32))
        .config(AppConfig::default().event_capacity(EventCapacity::new()))
        .build();
    app.world.insert_resource(Notices::default());
    let root = app.spawn_root().id();
    let node = app.compose(root, |cx| {
        crate::ui! {
            View () [
                TextEditing::default(),
            ] on TextEditing::Changed(changed::callback())
        }
    });
    assert!(matches!(
        apply_checked(&mut app.world, node, Edit::Replace("A")),
        Ok(EditOutcome::NotificationFailed(_))
    ));
    let editor = app.world.get::<TextEditing>(node).unwrap();
    editor.read(|text| assert_eq!(text, "A"));
    assert_eq!(editor.cursor(), 1);
    assert_eq!(
        apply_checked(&mut app.world, node, Edit::Replace("")),
        Ok(EditOutcome::Complete)
    );
    assert_eq!(
        runtime::flush(&mut app.world, crate::ui::lifecycle::prepare).unwrap(),
        0
    );
    assert!(app.world.resource::<Notices>().unwrap().0.is_empty());
}

#[test]
fn clipboard_edit_does_not_retry_when_only_notifications_exhaust_their_budget() {
    use crate::input::event::EventCapacity;
    use crate::prelude::*;
    let mut app = App::builder(FramebufSurface::headless(32, 32))
        .config(AppConfig::default().event_capacity(EventCapacity::new()))
        .build();
    app.add_resource(Notices::default());
    let root = app.spawn_root().id();
    let node = app.compose(root, |cx| {
        crate::ui! {
            View () [
                TextEditing::default().with_text("ABC").unwrap(),
            ] on TextEditing::Changed(changed::callback())
        }
    });
    app.world
        .get_mut::<TextEditing>(node)
        .unwrap()
        .set_selection(TextSelection {
            anchor: 1,
            cursor: 2,
        })
        .unwrap();
    assert_eq!(replace_from_clipboard(&mut app.world, node, ""), Ok(()));
    let editor = app.world.get::<TextEditing>(node).unwrap();
    editor.read(|text| assert_eq!(text, "AC"));
    assert_eq!(editor.cursor(), 1);
    assert!(app.world.resource::<Notices>().unwrap().0.is_empty());
}

#[test]
fn external_shrink_normalization_persists_before_later_growth() {
    let (mut app, node) = fixture();
    let document = app.add_model(TextDocument::new()).finish();
    app.world.insert(
        node,
        TextEditing::new(document.clone())
            .with_text("A中🙂Z")
            .unwrap(),
    );
    document.set_text("中").unwrap();
    normalize_selections::system()
        .run_once(&mut app.world)
        .unwrap();
    document.set_text("longer text").unwrap();
    assert_eq!(app.world.get::<TextEditing>(node).unwrap().cursor(), 3);
}

#[test]
fn expired_and_foreign_documents_are_not_edited() {
    let (mut app, node) = fixture();
    let mut other = App::headless(32, 32);
    let document = other.add_model(TextDocument::new()).finish();
    app.world.insert(node, TextEditing::new(document.clone()));
    apply(&mut app.world, node, Edit::Replace("foreign")).unwrap();
    assert!(document.is_empty());
    drop(other);
    apply(&mut app.world, node, Edit::Replace("expired")).unwrap();
}

#[test]
fn prepared_input_edits_reuse_component_and_document_storage() {
    for shared in [false, true] {
        let (mut app, node) = fixture();
        if shared {
            let document = app.add_model(TextDocument::new()).finish();
            app.world.insert(node, TextEditing::new(document));
        }
        apply(&mut app.world, node, Edit::Replace("中")).unwrap();
        apply(&mut app.world, node, Edit::Backspace).unwrap();
        assert_eq!(
            tracked_allocations(|| {
                for _ in 0..8 {
                    apply(&mut app.world, node, Edit::Replace("中")).unwrap();
                    apply(&mut app.world, node, Edit::Backspace).unwrap();
                }
            }),
            0
        );
    }
}

#[derive(Default)]
struct Notices(alloc::vec::Vec<&'static str>);

#[crate::event]
fn changed(_event: event!(Changed), notices: res!(mut Notices)) {
    notices.0.push("content");
}

#[crate::event]
fn selected(_event: event!(SelectionChanged), notices: res!(mut Notices)) {
    notices.0.push("selection");
}

#[crate::event]
fn submitted(_event: event!(Submitted), notices: res!(mut Notices)) {
    notices.0.push("submit");
}

#[test]
fn capability_view_accepts_fragments_and_keys_without_an_appearance_component() {
    use crate::input::event::{runtime, view_input};
    let (mut app, node) = fixture();
    app.world
        .insert_resource(Notices(alloc::vec::Vec::with_capacity(8)));
    crate::ui::lifecycle::attach_handlers_for(&mut app.world, node);
    assert!(app.world.has::<Focusable>(node));
    assert!(app.world.has::<TextEditing>(node));
    runtime::install_entity(
        &mut app.world,
        node,
        TextEditing::Changed,
        changed::callback::<crate::__macro_support::NodeContext>(),
    )
    .unwrap();
    runtime::install_entity(
        &mut app.world,
        node,
        TextEditing::SelectionChanged,
        selected::callback::<crate::__macro_support::NodeContext>(),
    )
    .unwrap();
    runtime::install_entity(
        &mut app.world,
        node,
        TextEditing::Submitted,
        submitted::callback::<crate::__macro_support::NodeContext>(),
    )
    .unwrap();
    assert!(
        view_input::invoke_payload(
            super::super::view(),
            &mut app.world,
            node,
            &TextCommitted::new("中🙂"),
            None
        )
        .unwrap()
    );
    crate::ui::delivery::flush(&mut app.world).unwrap();
    app.world
        .get::<TextEditing>(node)
        .unwrap()
        .read(|text| assert_eq!(text, "中🙂"));
    assert_eq!(
        app.world.resource::<Notices>().unwrap().0,
        ["content", "selection"]
    );
    let enter = Key {
        physical: None,
        code: KEY_RETURN,
        pressed: true,
        modifiers: None,
        repeat: None,
    };
    assert!(
        view_input::invoke_payload(super::super::view(), &mut app.world, node, &enter, None)
            .unwrap()
    );
    crate::ui::delivery::flush(&mut app.world).unwrap();
    assert_eq!(
        app.world.resource::<Notices>().unwrap().0,
        ["content", "selection", "submit"]
    );
}

#[test]
fn prepared_typed_callback_and_notifications_allocate_nothing() {
    use crate::input::event::{runtime, view_input};
    let (mut app, node) = fixture();
    app.world
        .insert_resource(Notices(alloc::vec::Vec::with_capacity(8)));
    runtime::install_entity(
        &mut app.world,
        node,
        TextEditing::Changed,
        changed::callback::<crate::__macro_support::NodeContext>(),
    )
    .unwrap();
    runtime::install_entity(
        &mut app.world,
        node,
        TextEditing::SelectionChanged,
        selected::callback::<crate::__macro_support::NodeContext>(),
    )
    .unwrap();
    let callback = committed::callback::<crate::__macro_support::NodeContext>()
        .prepare(&mut app.world, view_input::fixture_capacity())
        .unwrap();
    callback
        .invoke(&mut app.world, &TextCommitted::new("warm"), node)
        .unwrap();
    crate::ui::delivery::flush(&mut app.world).unwrap();
    app.world
        .get_mut::<TextEditing>(node)
        .unwrap()
        .set_selection(TextSelection {
            anchor: 0,
            cursor: 4,
        })
        .unwrap();
    assert_eq!(
        tracked_allocations(|| {
            callback
                .invoke(&mut app.world, &TextCommitted::new("中🙂"), node)
                .unwrap();
            crate::ui::delivery::flush(&mut app.world).unwrap();
        }),
        0
    );
}

#[crate::model]
struct Draft {
    document: model!(owned TextDocument),
    seen: u64,
    rewrite: bool,
}

#[crate::model]
impl Draft {
    #[effects]
    fn take_revision(&mut self) -> Option<u64> {
        let revision = self.document.revision();
        if revision == self.seen {
            return None;
        }
        if self.rewrite {
            self.document.set_text("revised").unwrap();
        }
        self.seen = self.document.revision();
        Some(self.seen)
    }
}

#[test]
fn nested_effects_read_committed_content_and_do_not_receive_stale_selection() {
    use alloc::rc::Rc;
    use core::cell::Cell;
    for rewrite in [false, true] {
        let (mut app, node) = fixture();
        let draft = app
            .add_model(Draft {
                document: TextDocument::new().into(),
                seen: 0,
                rewrite,
            })
            .finish();
        let document = draft.document();
        let seen = Rc::new(Cell::new(0));
        let output = seen.clone();
        let source = document.clone();
        draft
            .on_effect(move |revision: &u64| {
                assert_eq!(source.revision(), *revision);
                source.read(|text| assert_eq!(text, if rewrite { "revised" } else { "A" }));
                output.set(*revision);
            })
            .unwrap();
        app.world.insert(node, TextEditing::new(document));
        apply(&mut app.world, node, Edit::Replace("A")).unwrap();
        assert_eq!(seen.get(), if rewrite { 2 } else { 1 });
        assert_eq!(
            app.world.get::<TextEditing>(node).unwrap().cursor(),
            if rewrite { 0 } else { 1 }
        );
    }
}

#[test]
fn document_effect_retiring_the_bound_item_does_not_publish_stale_editor_state() {
    use crate::input::event::runtime;
    use crate::ui::retained::RetainedEffects;
    use alloc::rc::Rc;
    use core::cell::Cell;

    struct BindingValid(Rc<Cell<bool>>);

    let (mut app, node) = fixture();
    let draft = app
        .add_model(Draft {
            document: TextDocument::new().into(),
            seen: 0,
            rewrite: false,
        })
        .finish();
    let document = draft.document();
    let valid = Rc::new(Cell::new(true));
    app.world.insert_resource(BindingValid(valid.clone()));
    let gate = RetainedEffects::new(&mut app.world, |world, _| {
        world.resource::<BindingValid>().unwrap().0.get()
    });
    app.world.insert(node, gate);
    app.world.insert(node, TextEditing::new(document.clone()));
    app.world
        .insert_resource(Notices(alloc::vec::Vec::with_capacity(4)));
    runtime::install_entity(
        &mut app.world,
        node,
        TextEditing::Changed,
        changed::callback::<crate::__macro_support::NodeContext>(),
    )
    .unwrap();
    runtime::install_entity(
        &mut app.world,
        node,
        TextEditing::SelectionChanged,
        selected::callback::<crate::__macro_support::NodeContext>(),
    )
    .unwrap();
    draft.on_effect(move |_: &u64| valid.set(false)).unwrap();

    apply(&mut app.world, node, Edit::Replace("A")).unwrap();
    document.read(|text| assert_eq!(text, "A"));
    assert_eq!(app.world.get::<TextEditing>(node).unwrap().cursor(), 0);
    assert_eq!(crate::ui::delivery::flush(&mut app.world).unwrap(), 0);
    assert!(app.world.resource::<Notices>().unwrap().0.is_empty());
}

#[derive(Default)]
struct FallbackKeyCount(u32);

#[crate::event]
fn on_fallback_key(_ev: event!(Key), count: res!(mut FallbackKeyCount)) {
    count.0 += 1;
}

#[test]
fn primary_undo_and_redo_shortcuts_restore_text_and_selection_when_history_enabled() {
    use crate::core::history::HistoryLimits;
    use crate::ecs::MonoClock;
    use crate::input::event::contract::Event;
    use crate::input::event::input::{InputEvent, Key, KeyModifiers, PhysicalKey};

    let (mut app, node) = fixture();
    app.world.insert_resource(MonoClock::manual(0));
    app.world.insert_resource(FallbackKeyCount::default());
    app.on_event(Key::EVENT, on_fallback_key::callback());
    app.world.resource_mut::<FocusState>().unwrap().focused = Some(node);

    // Without history enabled, Primary+Z does not consume the shortcut so app-level undo receives it.
    let key_z = |pressed: bool, shift: bool| Key {
        code: b'z' as u32,
        physical: Some(PhysicalKey::KeyZ),
        pressed,
        modifiers: Some(KeyModifiers {
            meta: true,
            shift,
            ..KeyModifiers::default()
        }),
        repeat: None,
    };
    let key_y = |pressed: bool| Key {
        code: b'y' as u32,
        physical: Some(PhysicalKey::KeyY),
        pressed,
        modifiers: Some(KeyModifiers {
            control: true,
            ..KeyModifiers::default()
        }),
        repeat: None,
    };
    app.send_input(InputEvent::from(key_z(true, false)));
    app.step();
    assert_eq!(
        app.world.resource::<FallbackKeyCount>().unwrap().0,
        1,
        "without history enabled, Primary+Z must bubble to app-level handlers"
    );

    // Enable bounded Undo/Redo history on the editor and record two distinct edits separated in time.
    app.world
        .get_mut::<TextEditing>(node)
        .unwrap()
        .enable_history(HistoryLimits::EDITOR_DEFAULT);
    apply(&mut app.world, node, Edit::Replace("hello")).unwrap();
    app.advance_clock_ns(2_000_000_000);
    apply(&mut app.world, node, Edit::Replace(" world")).unwrap();
    app.world
        .get::<TextEditing>(node)
        .unwrap()
        .read(|t| assert_eq!(t, "hello world"));
    assert_eq!(app.world.get::<TextEditing>(node).unwrap().cursor(), 11);

    // Primary+Z consumes the shortcut (fallback count stays 1), undoes " world", restores cursor to 5.
    app.send_input(InputEvent::from(key_z(true, false)));
    app.send_input(InputEvent::from(key_z(false, false)));
    app.step();
    assert_eq!(app.world.resource::<FallbackKeyCount>().unwrap().0, 1);
    app.world
        .get::<TextEditing>(node)
        .unwrap()
        .read(|t| assert_eq!(t, "hello"));
    assert_eq!(app.world.get::<TextEditing>(node).unwrap().cursor(), 5);

    // Primary+Shift+Z redoes " world" and restores cursor to 11.
    app.send_input(InputEvent::from(key_z(true, true)));
    app.send_input(InputEvent::from(key_z(false, true)));
    app.step();
    assert_eq!(app.world.resource::<FallbackKeyCount>().unwrap().0, 1);
    app.world
        .get::<TextEditing>(node)
        .unwrap()
        .read(|t| assert_eq!(t, "hello world"));
    assert_eq!(app.world.get::<TextEditing>(node).unwrap().cursor(), 11);

    // Primary+Z then Ctrl+Y also redoes cleanly without bubbling.
    app.send_input(InputEvent::from(key_z(true, false)));
    app.step();
    app.world
        .get::<TextEditing>(node)
        .unwrap()
        .read(|t| assert_eq!(t, "hello"));
    app.send_input(InputEvent::from(key_y(true)));
    app.step();
    assert_eq!(app.world.resource::<FallbackKeyCount>().unwrap().0, 1);
    app.world
        .get::<TextEditing>(node)
        .unwrap()
        .read(|t| assert_eq!(t, "hello world"));
    assert_eq!(app.world.get::<TextEditing>(node).unwrap().cursor(), 11);
}

#[test]
fn primary_undo_guards_foreign_model_and_skips_mutation_on_empty_history() {
    use crate::core::history::HistoryLimits;
    use crate::input::event::focus::FocusState;
    use crate::input::event::input::{InputEvent, Key, KeyModifiers, PhysicalKey};

    // 1. Foreign / detached ModelHandle<TextDocument> MUST NOT panic on Primary+Z key dispatch.
    let mut other_app = App::headless(160, 80);
    let foreign_doc = other_app.add_model(TextDocument::new()).finish();
    drop(other_app); // retire the owning World so `foreign_doc` registration is dead

    let mut app = App::headless(240, 100);
    let root = app.spawn_root().id();
    let detached_node = app.compose(root, |cx| {
        cx.spawn((
            crate::ui::widgets::TextInput::new(),
            TextEditing::default(),
            crate::input::event::focus::Focusable,
        ))
    });
    app.step();
    *app.world.get_mut::<TextEditing>(detached_node).unwrap() = TextEditing::new(foreign_doc);
    app.world.resource_mut::<FocusState>().unwrap().focused = Some(detached_node);
    let primary_z = Key {
        code: b'z' as u32,
        physical: Some(PhysicalKey::KeyZ),
        pressed: true,
        modifiers: Some(KeyModifiers::PRIMARY),
        repeat: None,
    };
    let _ = crate::input::event::runtime::keyboard(&mut app.world, Some(detached_node), &primary_z);
    app.world.despawn(detached_node);

    // 2. Empty undo stack must not mutably borrow TextEditing or bump its component revision.
    let live_doc = app.add_model(TextDocument::new()).finish();
    let live_node = app.compose(root, |cx| {
        cx.spawn((
            crate::ui::widgets::TextInput::new(),
            TextEditing::new(live_doc).with_history(HistoryLimits::EDITOR_DEFAULT),
            crate::input::event::focus::Focusable,
        ))
    });
    app.step();
    app.world.resource_mut::<FocusState>().unwrap().focused = Some(live_node);
    app.step(); // settle FocusState -> editor.focused = true before measuring revision
    let rev_before = app.world.component_revision::<TextEditing>();
    app.send_input(InputEvent::from(Key {
        code: b'z' as u32,
        physical: Some(PhysicalKey::KeyZ),
        pressed: true,
        modifiers: Some(KeyModifiers::PRIMARY),
        repeat: None,
    }));
    app.step();
    assert_eq!(
        app.world.component_revision::<TextEditing>(),
        rev_before,
        "no-op Primary+Z on empty history must not bump TextEditing revision"
    );
}

#[test]
fn primary_undo_restores_selection_across_multi_patch_batch() {
    use crate::core::history::HistoryLimits;
    use crate::input::event::focus::FocusState;
    use crate::input::event::input::{InputEvent, Key, KeyModifiers, PhysicalKey};

    let mut app = App::headless(240, 100);
    let doc = app
        .add_model(TextDocument::indexed_from("alpha beta"))
        .finish();
    doc.enable_history(HistoryLimits::EDITOR_DEFAULT);

    let root = app.spawn_root().id();
    let editor_node = app.compose(root, |cx| {
        cx.spawn((
            crate::ui::widgets::TextInput::new(),
            TextEditing::new(doc.clone()),
            crate::input::event::focus::Focusable,
        ))
    });
    app.step();
    app.world.resource_mut::<FocusState>().unwrap().focused = Some(editor_node);
    app.step();

    // Record a single transaction containing two distinct patches (advances revision by 2).
    doc.apply_batch(
        &[(6..10, "gamma"), (0..5, "delta")],
        alloc::vec![(0, 5)],
        alloc::vec![(3, 3)],
        None,
    )
    .expect("multi-patch batch succeeds");
    doc.read(|s| assert_eq!(s, "delta gamma"));

    // Primary+Z must undo both patches AND restore the pre-batch selection (0..5).
    app.send_input(InputEvent::from(Key {
        code: b'z' as u32,
        physical: Some(PhysicalKey::KeyZ),
        pressed: true,
        modifiers: Some(KeyModifiers::PRIMARY),
        repeat: None,
    }));
    app.step();
    doc.read(|s| assert_eq!(s, "alpha beta"));
    assert_eq!(
        app.world
            .get::<TextEditing>(editor_node)
            .unwrap()
            .selection(),
        TextSelection {
            anchor: 0,
            cursor: 5
        }
    );

    // Primary+Y must redo both patches AND restore the post-batch selection (3..3).
    app.send_input(InputEvent::from(Key {
        code: b'y' as u32,
        physical: Some(PhysicalKey::KeyY),
        pressed: true,
        modifiers: Some(KeyModifiers::PRIMARY),
        repeat: None,
    }));
    app.step();
    doc.read(|s| assert_eq!(s, "delta gamma"));
    assert_eq!(
        app.world
            .get::<TextEditing>(editor_node)
            .unwrap()
            .selection(),
        TextSelection {
            anchor: 3,
            cursor: 3
        }
    );
}
