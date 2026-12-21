use super::*;

#[test]
fn the_buffer_clears_when_the_last_carrier_drops() {
    let payloads = Rc::new(EventPayloads::default());
    let a = ModuleNotification::new(&payloads, 1, &[Val::i32(1), Val::i32(2)]);
    let b = ModuleNotification::new(&payloads, 2, &[Val::i32(3)]);
    assert_eq!(b.slot(0), Some(Val::i32(3)));
    assert_eq!(a.slot(1), Some(Val::i32(2)));
    assert_eq!(a.slot(2), None);
    drop(a);
    assert_eq!(payloads.slots.borrow().len(), 3);
    drop(b);
    assert!(payloads.slots.borrow().is_empty());
    assert!(payloads.slots.borrow().capacity() >= 3);
}
