use super::*;

/// A taken value leaves its entry allocated: still counted live and
/// freed by the usual release, but unreadable. A shared value is
/// neither taken nor changed until the call sharing it lets go.
#[test]
fn taken_entries_stay_allocated_until_released() {
    let module = ModuleId(1);
    let mut handles = VmHandles::default();
    let call = handles.begin_call(module);
    let slot = handles.put(Rc::new(7u32)).unwrap();
    handles.end_call(call, &[slot], true);
    handles.finish_call(call);

    let call = handles.begin_call(module);
    let shared = handles.share(slot).unwrap();
    assert_eq!(handles.take(slot).err(), Some(Trap::InvalidHandle));
    assert_eq!(handles.get_mut(slot).err(), Some(Trap::InvalidHandle));
    assert_eq!(handles.get(slot).unwrap().downcast_ref(), Some(&7u32));
    drop(shared);
    assert!(handles.get_mut(slot).is_ok());

    let value = handles.take(slot).unwrap();
    assert_eq!(value.downcast_ref(), Some(&7u32));
    assert_eq!(handles.get(slot).err(), Some(Trap::InvalidHandle));
    assert_eq!(handles.take(slot).err(), Some(Trap::InvalidHandle));
    assert_eq!(handles.live_count(), 1);
    assert!(handles.live_handle(0).is_some());
    assert!(handles.free(module, slot));
    assert_eq!(handles.live_count(), 0);
    handles.finish_call(call);
}
