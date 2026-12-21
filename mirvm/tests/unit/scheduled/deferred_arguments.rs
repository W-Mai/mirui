use super::*;
use crate::format::ModuleBuilder;

#[test]
fn uninvoked_handle_arguments_follow_reloads_and_unpin_on_drop() {
    let make = |text: &str| {
        let mut b = ModuleBuilder::new();
        let index = b.add_str(text);
        (
            Module::from_mrvm(b.encode()).unwrap(),
            Val::const_str(index),
        )
    };
    let (first, val) = make("warm");
    let mut world = World::new();
    let id = VmRuntime::instantiate_module(&mut world, &first).unwrap();
    let handle = ModuleHandle::for_world(&world, id).unwrap();
    let args = [val, Val::enum_payload(7, val).unwrap()];
    let installer = InstallSpec::from((&handle, "setup", args.as_slice()));
    let deferred = handle.mount_with("later", &args);
    for text in ["cold", "cool", "warm", "hot"] {
        let (next, _) = make(text);
        VmRuntime::reload_module(&mut world, id, &next).unwrap();
        let vm = world.resource::<VmRuntime>().unwrap();
        let loaded = vm.get_module(id).unwrap();
        let captured = installer.clone().mount.into_spec();
        for value in captured.args() {
            assert_eq!(
                loaded.view().get_str(value.literal_index().unwrap()),
                Some("warm")
            );
        }
        assert_eq!(
            loaded.module.retained_bytes(),
            if text == "warm" { 0 } else { 8 }
        );
    }
    drop((deferred, installer));
    VmRuntime::reload_module(&mut world, id, &make("cold").0).unwrap();
    let vm = world.resource::<VmRuntime>().unwrap();
    assert_eq!(vm.get_module(id).unwrap().module.retained_bytes(), 0);
}
