use super::*;

#[test]
fn component_keys_scale_with_active_modules_after_many_retirements() {
    let mut keys = VmComponentKeys::default();
    let mut world = World::new();
    let first = register(&mut world);
    let other = register(&mut world);
    keys.replace(ModuleId(4096), Some(Box::new([first])));
    keys.replace(ModuleId(17), Some(Box::new([other])));
    keys.replace(ModuleId(8192), Some(Box::default()));
    assert_eq!(keys.key(ModuleId(4096), 0), Some(first));
    assert_eq!(keys.key(ModuleId(17), 0), Some(other));
    assert_eq!(keys.modules.len(), 2);
    assert!(keys.modules.capacity() <= 4);
    assert_eq!(keys.replace(ModuleId(17), None).unwrap()[0], other);
    assert!(keys.key(ModuleId(17), 0).is_none());
    assert_eq!(keys.key(ModuleId(4096), 0), Some(first));
    keys.replace(ModuleId(4096), None);
    assert!(keys.modules.is_empty());
}
