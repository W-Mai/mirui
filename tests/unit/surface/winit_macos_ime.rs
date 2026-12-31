use super::*;

#[test]
fn hook_state_captures_paired_brackets_only_when_active_and_clears_on_session_change() {
    let mut state = HookState::default();
    let view = 0x1000usize;
    state.register_view(view);

    // Inactive view ignores insertText payloads.
    state.record(view, "[]");
    assert_eq!(state.take(view), None);

    // Active view captures multi-character auto-paired brackets and concatenates split calls.
    state.set_active(view, true);
    state.record(view, "【");
    state.record(view, "】");
    assert_eq!(state.take(view).as_deref(), Some("【】"));
    assert_eq!(state.take(view), None);

    // Control characters (e.g. CR/LF/DEL) are never captured as committed text.
    state.record(view, "\r");
    state.record(view, "\x7f");
    state.record(view, "");
    assert_eq!(state.take(view), None);

    // Emoji and accented characters pass through cleanly.
    state.record(view, "🎉");
    assert_eq!(state.take(view).as_deref(), Some("🎉"));

    // Session deactivation or explicit clear discards buffered text.
    state.record(view, "[]");
    state.set_active(view, false);
    assert_eq!(state.take(view), None);

    state.set_active(view, true);
    state.record(view, "()");
    state.clear(view);
    assert_eq!(state.take(view), None);

    state.unregister_view(view);
    state.record(view, "()");
    assert_eq!(state.take(view), None);
}

#[test]
fn hook_state_refcounts_reattach_and_walks_superclass_chain() {
    let mut state = HookState::default();
    let view = 0x2000usize;

    // Simulates re-attaching a ViewHook to the same NSView before dropping the old guard:
    // register_view increments ref_count, so dropping the old guard must NOT orphan the new one.
    state.register_view(view);
    state.set_active(view, true);
    state.register_view(view);
    state.unregister_view(view);
    state.record(view, "【】");
    assert_eq!(state.take(view).as_deref(), Some("【】"));

    // Final drop releases the registration cleanly.
    state.unregister_view(view);
    state.record(view, "[]");
    assert_eq!(state.take(view), None);

    // Superclass lookup resolves a dynamic KVO subclass (`0xdead`) back to its swizzled base (`0xbeef`).
    unsafe extern "C-unwind" fn dummy_imp(
        _this: *mut AnyObject,
        _cmd: Sel,
        _string: *mut AnyObject,
        _range: NSRange,
    ) {
    }
    let table = [(0xbeefusize, dummy_imp as InsertTextFn)];
    assert!(lookup_orig_in_chain(&table, [0xdeadusize, 0xbeefusize]).is_some());
    assert!(lookup_orig_in_chain(&table, [0xdeadusize, 0xcafeusize]).is_none());
}

#[test]
fn winit_keyboard_translation_replaces_truncated_bracket_with_captured_pair_and_orders_arrow_left()
{
    use alloc::collections::VecDeque;
    use winit::event::ElementState;
    use winit::keyboard::{Key, NamedKey};

    use crate::input::event::input::{InputEvent, KEY_LEFT, PhysicalKey};
    use crate::surface::winit_input::{NativeTextInput, translate_keyboard_input_with_captured};

    let mut ti = NativeTextInput::default();
    let mut queue = VecDeque::new();

    // 1. Auto-paired `【】` captured during `keyDown` for raw `[` replaces truncated `[` once.
    translate_keyboard_input_with_captured(
        &mut ti,
        None,
        &mut queue,
        &Key::Character("[".into()),
        ElementState::Pressed,
        Some("["),
        Some("【】"),
        false,
        Some(PhysicalKey::BracketLeft),
    );
    assert_eq!(queue.len(), 2);
    assert!(matches!(queue.pop_front(), Some(InputEvent::Key { .. })));
    match queue.pop_front() {
        Some(InputEvent::TextCommitted(tc)) => assert_eq!(tc.text(), "【】"),
        other => panic!("expected TextCommitted(\"【】\"), got {other:?}"),
    }

    // 2. Normal ASCII typing (`a` captured == `text: "a"`) commits ONCE (no duplication).
    translate_keyboard_input_with_captured(
        &mut ti,
        None,
        &mut queue,
        &Key::Character("a".into()),
        ElementState::Pressed,
        Some("a"),
        Some("a"),
        false,
        Some(PhysicalKey::KeyA),
    );
    assert_eq!(queue.len(), 2);
    assert!(matches!(queue.pop_front(), Some(InputEvent::Key { .. })));
    match queue.pop_front() {
        Some(InputEvent::TextCommitted(tc)) => assert_eq!(tc.text(), "a"),
        other => panic!("expected single TextCommitted(\"a\"), got {other:?}"),
    }

    // 3. Split closing bracket `]` captured right before synthetic Left Arrow commits BEFORE arrow.
    translate_keyboard_input_with_captured(
        &mut ti,
        None,
        &mut queue,
        &Key::Named(NamedKey::ArrowLeft),
        ElementState::Pressed,
        None,
        Some("]"),
        false,
        Some(PhysicalKey::ArrowLeft),
    );
    assert_eq!(queue.len(), 2);
    match queue.pop_front() {
        Some(InputEvent::TextCommitted(tc)) => assert_eq!(tc.text(), "]"),
        other => panic!("expected TextCommitted(\"]\") before ArrowLeft, got {other:?}"),
    }
    assert!(matches!(
        queue.pop_front(),
        Some(InputEvent::Key {
            code: KEY_LEFT,
            pressed: true,
            ..
        })
    ));
}
