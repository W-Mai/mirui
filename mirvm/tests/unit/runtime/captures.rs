use super::*;

const MODULE: ModuleId = ModuleId(1);

fn scoped_handle(rt: &mut VmRuntime) -> Val {
    let value = rt.native_handles.lend(MODULE, Rc::new(())).unwrap();
    rt.string_scope.push(VmRuntime::scope_entry(value).unwrap());
    value
}

#[test]
fn sibling_roots_keep_forwarded_handles_until_the_last_despawn() {
    let mut world = World::new();
    let mut rt = VmRuntime::new();
    let parent = world.spawn_empty();
    let existing = world.spawn_empty();
    let a = world.spawn_empty();
    let b = world.spawn_empty();
    world.insert(parent, Children(alloc::vec![existing]));
    let mut args = [Val::UNIT; 8];
    args[7] = scoped_handle(&mut rt);
    args[0] = args[7];
    let outer = rt.claim_captures(&world, MODULE, parent, &args).unwrap();
    assert!(rt.claim_captures(&world, MODULE, parent, &args).is_none());

    // A nested compose owns another value on the first root.
    let mut nested = args;
    nested[1] = scoped_handle(&mut rt);
    let inner = rt.claim_captures(&world, MODULE, parent, &nested).unwrap();
    world.get_mut::<Children>(parent).unwrap().0.push(a);
    inner.finish(&mut rt, &mut world, Some(a), &nested);
    world.get_mut::<Children>(parent).unwrap().0.push(b);
    outer.finish(&mut rt, &mut world, Some(a), &args);
    world.despawn(a);
    rt.drain_dropped_values(&mut world);
    assert_eq!(rt.native_handle_counts().0, 1);
    assert!(rt.native_handles.value_of(MODULE, args[7]).is_some());
    world.insert_resource(rt);
    world.despawn(b);
    assert_eq!(
        world
            .resource::<VmRuntime>()
            .unwrap()
            .native_handle_counts()
            .0,
        0
    );
    assert!(world.is_alive(existing));
}

#[test]
fn a_failed_mount_releases_only_its_own_handles() {
    let mut world = World::new();
    let mut rt = VmRuntime::new();
    let parent = world.spawn_empty();
    let mut args = [Val::UNIT; 8];
    args[0] = rt.native_handles.lend(MODULE, Rc::new(())).unwrap();
    for value in &mut args[1..] {
        *value = scoped_handle(&mut rt);
    }
    let pending = rt.claim_captures(&world, MODULE, parent, &args).unwrap();
    pending.finish(&mut rt, &mut world, None, &args);
    assert_eq!(rt.native_handle_counts().0, 1);
    assert!(rt.native_handles.value_of(MODULE, args[0]).is_some());
}
