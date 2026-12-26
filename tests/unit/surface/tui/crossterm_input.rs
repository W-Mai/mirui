use super::*;
use alloc::collections::VecDeque;

struct VecFeed(VecDeque<Event>);

impl ImmediateEventFeed for VecFeed {
    fn poll_immediate(&mut self) -> Option<Event> {
        self.0.pop_front()
    }
}

fn char_key(ch: char) -> Event {
    Event::Key(KeyEvent::new(KeyCode::Char(ch), CtModifiers::NONE))
}

fn drain_all(tr: &mut CrosstermInputTranslator, feed: &mut VecFeed) -> alloc::vec::Vec<InputEvent> {
    let mut out = alloc::vec::Vec::new();
    while let Some(ev) = tr.poll_from(feed) {
        out.push(ev);
    }
    out
}

#[test]
fn ascii_vim_chord_emits_per_key_dual_track_without_coalescing() {
    let mut tr = CrosstermInputTranslator::new(CellMetrics::Native, true, 0);
    let mut feed = VecFeed(VecDeque::from([char_key('g'), char_key('g')]));
    let events = drain_all(&mut tr, &mut feed);
    assert_eq!(
        events.len(),
        4,
        "expected Key('g'), Text('g'), Key('g'), Text('g')"
    );
    assert!(matches!(
        events[0],
        InputEvent::Key {
            code: 0x67,
            physical: Some(PhysicalKey::KeyG),
            pressed: true,
            ..
        }
    ));
    assert!(matches!(&events[1], InputEvent::TextCommitted(t) if t.text() == "g"));
    assert!(matches!(events[2], InputEvent::Key { code: 0x67, .. }));
    assert!(matches!(&events[3], InputEvent::TextCommitted(t) if t.text() == "g"));
}

#[test]
fn non_ascii_burst_coalesces_atomically_and_preserves_trailing_ctrl_shortcut() {
    let mut tr = CrosstermInputTranslator::new(CellMetrics::Native, true, 0);
    let mut events_in = VecDeque::new();
    for ch in "你好👨‍👩‍👧‍👦".chars() {
        events_in.push_back(char_key(ch));
    }
    events_in.push_back(Event::Key(KeyEvent::new(
        KeyCode::Char('s'),
        CtModifiers::CONTROL,
    )));
    let mut feed = VecFeed(events_in);
    let events = drain_all(&mut tr, &mut feed);
    assert_eq!(
        events.len(),
        2,
        "expected 1 atomic TextCommitted + 1 Ctrl+S Key"
    );
    assert!(matches!(&events[0], InputEvent::TextCommitted(t) if t.text() == "你好👨‍👩‍👧‍👦"));
    assert!(matches!(
        events[1],
        InputEvent::Key {
            code: 0x73,
            physical: Some(PhysicalKey::KeyS),
            modifiers: Some(KeyModifiers { control: true, .. }),
            ..
        }
    ));
}

#[test]
fn ascii_followed_by_grapheme_extender_coalesces_into_single_cluster() {
    let mut tr = CrosstermInputTranslator::new(CellMetrics::Native, true, 0);
    // Keycap 1️⃣ = '1' + U+FE0F + U+20E3, and é = 'e' + U+0301
    let mut feed = VecFeed(VecDeque::from([
        char_key('1'),
        char_key('\u{FE0F}'),
        char_key('\u{20E3}'),
    ]));
    let events = drain_all(&mut tr, &mut feed);
    assert_eq!(events.len(), 1);
    assert!(matches!(&events[0], InputEvent::TextCommitted(t) if t.text() == "1\u{FE0F}\u{20E3}"));
}

#[test]
fn backtab_ctrl_c_paste_mouse_drag_wheel_and_inline_origin() {
    let mut tr = CrosstermInputTranslator::new(CellMetrics::Native, true, 5);
    let mut feed = VecFeed(VecDeque::from([
        Event::Key(KeyEvent::new(KeyCode::BackTab, CtModifiers::NONE)),
        Event::Paste(String::from("a\r\nb\rc")),
        Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Middle),
            column: 10,
            row: 8,
            modifiers: CtModifiers::NONE,
        }),
        Event::Mouse(MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: 12,
            row: 9,
            modifiers: CtModifiers::NONE,
        }),
        Event::Mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 12,
            row: 9,
            modifiers: CtModifiers::NONE,
        }),
        Event::Key(KeyEvent::new(KeyCode::Char('c'), CtModifiers::CONTROL)),
    ]));
    let events = drain_all(&mut tr, &mut feed);
    assert_eq!(events.len(), 6);
    assert!(matches!(
        events[0],
        InputEvent::Key {
            code: KEY_TAB,
            physical: Some(PhysicalKey::Tab),
            modifiers: Some(KeyModifiers { shift: true, .. }),
            ..
        }
    ));
    assert!(matches!(&events[1], InputEvent::TextCommitted(t) if t.text() == "a\nb\nc"));
    // Row 8 - inline origin 5 = local y 3!
    assert!(matches!(
        events[2],
        InputEvent::PointerDown {
            button: PointerButton::Middle,
            x,
            y,
            ..
        } if x == Fixed::from_int(10) && y == Fixed::from_int(3)
    ));
    assert!(matches!(
        events[3],
        InputEvent::PointerMove { x, y, .. } if x == Fixed::from_int(12) && y == Fixed::from_int(4)
    ));
    assert!(matches!(events[4], InputEvent::Wheel { dy, .. } if dy < Fixed::ZERO));
    assert!(matches!(events[5], InputEvent::Quit));
}

#[test]
fn inline_mouse_drops_events_above_origin_or_below_viewport_height() {
    let mut tr = CrosstermInputTranslator::new(CellMetrics::Native, true, 5);
    tr.set_inline_region(5, Some(4)); // valid rows: 5, 6, 7, 8
    let mut feed = VecFeed(VecDeque::from([
        Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 3,
            row: 2, // above origin -> must drop, never spoof row 0!
            modifiers: CtModifiers::NONE,
        }),
        Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 3,
            row: 9, // below viewport -> must drop!
            modifiers: CtModifiers::NONE,
        }),
        Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 4,
            row: 7, // inside [5..9) -> local row 2
            modifiers: CtModifiers::NONE,
        }),
    ]));
    let events = drain_all(&mut tr, &mut feed);
    assert_eq!(events.len(), 1);
    assert!(matches!(
        events[0],
        InputEvent::PointerDown { x, y, .. } if x == Fixed::from_int(4) && y == Fixed::from_int(2)
    ));
}

#[test]
fn wheel_move_and_drag_bursts_coalesce_without_dropping_clicks_or_keys() {
    let mut tr = CrosstermInputTranslator::new(CellMetrics::Native, true, 0);
    let wheel = |kind, col, row| {
        Event::Mouse(MouseEvent {
            kind,
            column: col,
            row,
            modifiers: CtModifiers::NONE,
        })
    };
    let mut feed = VecFeed(VecDeque::from([
        // 4 wheel events with an interleaved same-cell hover move -> 1 coalesced Wheel(dy=-2)!
        wheel(MouseEventKind::ScrollDown, 10, 8),
        wheel(MouseEventKind::Moved, 10, 8),
        wheel(MouseEventKind::ScrollDown, 10, 8),
        wheel(MouseEventKind::ScrollDown, 10, 8),
        wheel(MouseEventKind::ScrollUp, 10, 8),
        // Click must NOT be merged into the wheel burst.
        wheel(MouseEventKind::Down(MouseButton::Left), 10, 8),
        // 3 consecutive left-drags -> 1 PointerMove at final coords (15, 11).
        wheel(MouseEventKind::Drag(MouseButton::Left), 11, 9),
        wheel(MouseEventKind::Drag(MouseButton::Left), 13, 10),
        wheel(MouseEventKind::Drag(MouseButton::Left), 15, 11),
        // 3 consecutive hover moves -> 1 PointerMove at final coords (20, 4).
        wheel(MouseEventKind::Moved, 16, 6),
        wheel(MouseEventKind::Moved, 18, 5),
        wheel(MouseEventKind::Moved, 20, 4),
        // Trailing key preserved cleanly.
        char_key('q'),
    ]));
    let events = drain_all(&mut tr, &mut feed);
    // Expected: Wheel(-2), Down, DragMove(15,11), HoverMove(20,4), Key('q'), Text('q')
    assert_eq!(events.len(), 6, "unexpected coalesced stream: {events:?}");
    assert!(matches!(
        events[0],
        InputEvent::Wheel { dx, dy, x, y }
            if dx == Fixed::ZERO
                && dy == Fixed::from_int(-2)
                && x == Fixed::from_int(10)
                && y == Fixed::from_int(8)
    ));
    assert!(matches!(events[1], InputEvent::PointerDown { .. }));
    assert!(matches!(
        events[2],
        InputEvent::PointerMove { x, y, .. } if x == Fixed::from_int(15) && y == Fixed::from_int(11)
    ));
    assert!(matches!(
        events[3],
        InputEvent::PointerMove { x, y, .. } if x == Fixed::from_int(20) && y == Fixed::from_int(4)
    ));
    assert!(matches!(events[4], InputEvent::Key { code: 0x71, .. }));
    assert!(matches!(&events[5], InputEvent::TextCommitted(t) if t.text() == "q"));
}
