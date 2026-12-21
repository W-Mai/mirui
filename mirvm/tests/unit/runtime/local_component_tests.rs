use super::*;
use crate::format::{ComponentFieldSchema, FunctionFlags, Inst, ModuleBuilder, Op};
use alloc::vec;

fn component(builder: &mut ModuleBuilder, name: &str, fields: &[(&str, ValTag, Val)]) -> u16 {
    let fields = fields
        .iter()
        .map(|&(name, tag, default_val)| ComponentFieldSchema {
            name_str_idx: builder.add_str(name),
            ty_tag: tag as u8,
            enum_hash: 0,
            default_val,
        })
        .collect();
    builder.add_component(name, fields)
}

#[test]
fn exhausted_module_ids_never_alias_another_instance() {
    let mut world = World::new();
    let module = Module::from_mrvm(ModuleBuilder::new().encode()).unwrap();
    let id = VmRuntime::instantiate_module(&mut world, &module).unwrap();
    world.resource_mut::<VmRuntime>().unwrap().next_module_id = u32::MAX;
    assert_eq!(
        VmRuntime::instantiate_module(&mut world, &module),
        Err(VmError::ResourceLimitExceeded)
    );
    let vm = world.resource::<VmRuntime>().unwrap();
    assert_eq!(vm.modules.len(), 1);
    assert!(vm.get_module(id).is_some());
}

#[test]
fn native_constants_follow_only_their_own_loaded_revision() {
    let mut world = World::new();
    let module = Module::from_mrvm(ModuleBuilder::new().encode()).unwrap();
    let other = VmRuntime::instantiate_module(&mut world, &module).unwrap();
    world.resource_mut::<VmRuntime>().unwrap().next_module_id = 8192;
    let id = VmRuntime::instantiate_module(&mut world, &module).unwrap();
    let vm = world.resource_mut::<VmRuntime>().unwrap();
    assert_eq!(vm.static_str(id, 8191, "run"), "run");
    assert_eq!(vm.static_str(other, 8191, "rest"), "rest");
    vm.keep_const_slice(id, 60_000, &1234u32);
    vm.keep_const_slice(id, 16, &12u32);
    vm.keep_const_slice(id, 16, &13u32);
    let pool = &vm.get_module(id).unwrap().const_statics;
    assert_eq!(pool.strs.len(), 1);
    assert_eq!(pool.slices.len(), 2);
    assert_eq!(
        vm.const_slice(id, 16).unwrap().downcast_ref::<u32>(),
        Some(&13)
    );
    assert_eq!(
        vm.const_slice_offset(id, &|x| x.downcast_ref::<u32>() == Some(&1234)),
        Some(60_000)
    );
    assert!(vm.const_slice(other, 60_000).is_none());
    VmRuntime::reload_module(&mut world, id, &module).unwrap();
    let vm = world.resource_mut::<VmRuntime>().unwrap();
    assert!(vm.const_slice(id, 60_000).is_none());
    assert_eq!(vm.static_str(id, 8191, "bike"), "bike");
    assert_eq!(vm.static_str(other, 8191, "rest"), "rest");
    assert!(VmRuntime::unload(&mut world, id));
    let vm = world.resource::<VmRuntime>().unwrap();
    assert_eq!(vm.modules.len(), 1);
    assert!(vm.get_module(id).is_none());
}

#[test]
fn item_literals_follow_their_text_across_revisions_and_rejoin_the_pool() {
    let make = |name: &str, text: &str, extra: bool| {
        let mut builder = ModuleBuilder::new();
        if extra {
            builder.add_str("different index");
        }
        builder.add_str("default");
        let literal = Val::const_str(builder.add_str(text));
        builder.add_model(name, true, &[("label", 0, literal)]);
        Module::from_mrvm(builder.encode()).unwrap()
    };
    let mut builder = ModuleBuilder::new();
    let default = Val::const_str(builder.add_str("default"));
    let original = Val::const_str(builder.add_str("桨"));
    builder.add_model("Item", true, &[("label", 0, default)]);
    let first = Module::from_mrvm(builder.encode()).unwrap();
    let mut world = World::new();
    let id = VmRuntime::instantiate_module(&mut world, &first).unwrap();
    let mut slot = DynamicModelSlot::new(id, "Item", &[("label", original, 0)]);
    slot.item = true;
    let vm = world.resource_mut::<VmRuntime>().unwrap();
    let item = vm.alloc_model_slot(slot);
    let root = vm.find_model_slot(id, "Item").unwrap();
    vm.vm_limits.string_bytes = 7;
    for (text, extra, expected) in [
        ("absent", false, 7),
        ("still absent", true, 7),
        ("桨", false, 0),
    ] {
        let next = make("Item", text, extra);
        VmRuntime::reload_module(&mut world, id, &next).unwrap();
        let vm = world.resource::<VmRuntime>().unwrap();
        let module = vm.get_module(id).unwrap();
        assert_eq!(module.module.retained_bytes(), expected);
        for (sid, wanted) in [(root, "default"), (item, "桨")] {
            let field = vm.get_model_slot(sid).unwrap().fields[0].value;
            assert_eq!(module.view().get_str(field.flags), Some(wanted));
        }
        assert_eq!(vm.check_string_budget(id, 0, 1).is_ok(), expected == 0);
    }
    let new = make("Other", "unrelated", false);
    VmRuntime::reload_module(&mut world, id, &new).unwrap();
    let vm = world.resource::<VmRuntime>().unwrap();
    let slot = vm.find_model_slot(id, "Other").unwrap();
    let field = vm.get_model_slot(slot).unwrap().fields[0].value;
    let loaded = vm.get_module(id).unwrap();
    assert_eq!(loaded.view().get_str(field.flags), Some("unrelated"));
    assert_eq!(loaded.module.retained_bytes(), 0);
}

#[test]
fn reload_migrates_surviving_components_and_retains_referenced_handles() {
    let mut builder = ModuleBuilder::new();
    let literal = Val::const_str(builder.add_str("old literal"));
    let state = component(
        &mut builder,
        "State",
        &[
            ("count", ValTag::I32, Val::i32(0)),
            ("name", ValTag::ConstStr, literal),
            ("literal", ValTag::ConstStr, literal),
        ],
    );
    let dropped = component(&mut builder, "Dropped", &[]);
    let first = Module::from_mrvm(builder.encode()).unwrap();
    let mut world = World::new();
    let id = VmRuntime::instantiate_module(&mut world, &first).unwrap();
    let entity = world.spawn_empty();
    let discarded = world.spawn_empty();
    VmRuntime::attach_local_component(&mut world, id, entity, state).unwrap();
    VmRuntime::attach_local_component(&mut world, id, entity, dropped).unwrap();
    VmRuntime::attach_local_component(&mut world, id, discarded, dropped).unwrap();

    let (string, unused) = {
        let rt = world.resource_mut::<VmRuntime>().unwrap();
        assert_eq!(rt.module_revision(id), Some(1));
        let string = rt.alloc_string_slot(id, "retained").unwrap();
        let unused = rt.alloc_string_slot(id, "retired").unwrap();
        (string, unused)
    };
    let fields = local_component_mut(&mut world, entity, id, state)
        .unwrap()
        .fields
        .as_mut_slice();
    fields[..2].copy_from_slice(&[Val::i32(7), Val::string_slot(string)]);

    let mut builder = ModuleBuilder::new();
    component(&mut builder, "Added", &[]);
    let default_literal = Val::const_str(builder.add_str("new literal"));
    let state = component(
        &mut builder,
        "State",
        &[
            ("new", ValTag::Bool, Val::bool(true)),
            ("literal", ValTag::ConstStr, default_literal),
            ("count", ValTag::I32, Val::i32(0)),
            ("name", ValTag::ConstStr, default_literal),
        ],
    );
    let read = builder.add_function(
        "read_count",
        FunctionFlags::EFFECT,
        1,
        1,
        1,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::LocalCompLoadField, 2, state),
            Inst::op(Op::ReturnVal),
        ],
    );
    let bytes = crate::ModulePackage::new(builder.encode())
        .encode_mirx()
        .unwrap();
    let second = Module::from_mirx(bytes).unwrap();
    let vm = world.resource_mut::<VmRuntime>().unwrap();
    let budget = vm.vm_limits.string_bytes;
    vm.vm_limits.string_bytes = vm.dynamic_string_bytes(id) as u32 + "old literal".len() as u32 + 3;
    assert_eq!(
        VmRuntime::reload_module(&mut world, id, &second),
        Err(VmError::ResourceLimitExceeded)
    );
    let vm = world.resource_mut::<VmRuntime>().unwrap();
    assert_eq!(vm.module_revision(id), Some(1));
    assert_eq!(vm.read_string_slot(string), Some("retained"));
    vm.vm_limits.string_bytes = budget;
    VmRuntime::reload_module(&mut world, id, &second).unwrap();
    let rt = world.resource::<VmRuntime>().unwrap();
    assert_eq!(rt.module_revision(id), Some(2));
    let loaded = &rt.get_module(id).unwrap().module;
    assert!(loaded.is_container());
    assert_eq!(loaded.raw_bytes().as_ptr(), second.raw_bytes().as_ptr());
    assert_eq!(loaded.raw_bytes(), second.raw_bytes());
    assert_eq!(loaded.retained_bytes(), "old literal".len() + 4);
    assert_eq!(rt.read_string_slot(string), Some("retained"));
    assert_eq!(rt.read_string_slot(unused), None);
    assert!(!has_module_component(&world, discarded, id));
    let fields = VmRuntime::local_component_fields(&world, entity, id, state).unwrap();
    assert_eq!(fields[0], Val::bool(true));
    assert_eq!(fields[2..], [Val::i32(7), Val::string_slot(string)]);
    assert_eq!(
        rt.get_module(id).unwrap().view().get_str(fields[1].flags),
        Some("old literal")
    );
    assert_eq!(
        VmRuntime::call(&mut world, id, FnId(read), &[Val::from_entity(entity)]).unwrap(),
        Val::i32(7)
    );
    assert_eq!(local_component_entities(&world, id, state), &[entity]);
    assert!(local_component_entities(&world, id, 0).is_empty());

    // Unloading one module must leave the other module's attachment intact.
    let other = VmRuntime::instantiate_module(&mut world, &first).unwrap();
    VmRuntime::attach_local_component(&mut world, other, entity, 0).unwrap();
    assert!(VmRuntime::unload(&mut world, id));
    assert!(local_component(&world, entity, other, 0).is_some());
    assert!(local_component_entities(&world, id, state).is_empty());
    let other_key = world
        .resource::<VmComponentKeys>()
        .unwrap()
        .key(other, 0)
        .unwrap();
    assert!(VmRuntime::unload(&mut world, other));
    // The unloaded module's types are released with their rows.
    assert!(!world.has_type(entity, other_key));
    assert!(world.component_entities(other_key).is_empty());
    assert_eq!(
        world
            .resource::<VmRuntime>()
            .unwrap()
            .read_string_slot(string),
        None
    );
}

#[test]
fn local_comp_store_field_accepts_handle_tag_and_rejects_non_model_handle() {
    let mut builder = ModuleBuilder::new();
    builder
        .set_capabilities(crate::CapabilityMask::UI_TREE.union(crate::CapabilityMask::ECS_SYSTEMS));
    let field_name = builder.add_str("model_ref");
    let comp = builder.add_component(
        "Holder",
        vec![ComponentFieldSchema {
            name_str_idx: field_name,
            ty_tag: ValTag::Handle as u8,
            enum_hash: 0,
            default_val: Val::NONE,
        }],
    );
    let h1 = ModelSlotId(1).handle(0);
    let h2 = ModelSlotId(2).handle(7);
    let bad = Val::handle(crate::val::HandleKind::StringSlot, 0);
    let store_and_load = builder.add_function(
        "store_and_load",
        FunctionFlags::EFFECT,
        2,
        2,
        4,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::LoadLocal, 1, 0),
            Inst::new(Op::LocalCompStoreField, 0, comp),
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::LocalCompLoadField, 0, comp),
            Inst::op(Op::ReturnVal),
        ],
    );
    let module = Module::from_mrvm(builder.encode()).unwrap();
    let mut world = World::new();
    let id = VmRuntime::instantiate_module(&mut world, &module).unwrap();
    let entity = world.spawn_empty();
    VmRuntime::attach_local_component(&mut world, id, entity, comp).unwrap();

    let got1 = VmRuntime::call(
        &mut world,
        id,
        FnId(store_and_load),
        &[Val::from_entity(entity), h1],
    )
    .unwrap();
    assert_eq!(got1, h1);

    let got2 = VmRuntime::call(
        &mut world,
        id,
        FnId(store_and_load),
        &[Val::from_entity(entity), h2],
    )
    .unwrap();
    assert_eq!(got2, h2);

    let err = VmRuntime::call(
        &mut world,
        id,
        FnId(store_and_load),
        &[Val::from_entity(entity), bad],
    )
    .expect_err("non-ModelSlot handle must still be rejected by schema.accepts");
    assert!(matches!(err, VmError::TypeMismatch), "got: {err:?}");
}
