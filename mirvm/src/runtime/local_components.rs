//! A module's `#[component]` types on native storage: each type is its own
//! dynamic component type of the World ([`World::register_dynamic_component`]),
//! so a change to one is recorded under that type alone, as for a native
//! component, and membership tests and query drivers are the type's own
//! sparse set. [`VmComponentKeys`] names each module type's key.
//!
//! A reload keeps the key of a type whose name stays, with its rows
//! migrated in place; a removed type's key is released when the reload
//! commits, and a failed reload puts the old keys and rows back.

use alloc::boxed::Box;
use alloc::vec::Vec;

use mirui::ecs::{DynComponentId, Entity, World};

use super::{ModuleId, VmComponentInstance, VmFieldStorage, VmRuntime};
use crate::error::VmError;
use crate::format::{ComponentView, ModuleView};
use crate::val::{Val, ValTag};

/// The World key of each component type of each loaded module.
#[derive(Default)]
#[doc(hidden)]
pub struct VmComponentKeys {
    // Ids are never recycled. Keep only active modules with local types.
    modules: Vec<(ModuleId, Box<[DynComponentId]>)>,
}

impl VmComponentKeys {
    /// The key of `module_id`'s component type `type_id`.
    pub fn key(&self, module_id: ModuleId, type_id: u16) -> Option<DynComponentId> {
        self.module(module_id).get(usize::from(type_id)).copied()
    }

    /// The keys of `module_id`'s component types, by type index.
    pub fn module(&self, module_id: ModuleId) -> &[DynComponentId] {
        self.position(module_id).map_or(&[], |i| &self.modules[i].1)
    }

    fn position(&self, id: ModuleId) -> Result<usize, usize> {
        self.modules.binary_search_by_key(&id.0, |(id, _)| id.0)
    }

    fn replace(
        &mut self,
        module_id: ModuleId,
        keys: Option<Box<[DynComponentId]>>,
    ) -> Option<Box<[DynComponentId]>> {
        match (
            self.position(module_id),
            keys.filter(|keys| !keys.is_empty()),
        ) {
            (Ok(i), Some(keys)) => Some(core::mem::replace(&mut self.modules[i].1, keys)),
            (Ok(i), None) => Some(self.modules.remove(i).1),
            (Err(i), Some(keys)) => {
                self.modules.insert(i, (module_id, keys));
                None
            }
            (Err(_), None) => None,
        }
    }
}

pub(super) fn key_of(world: &World, module_id: ModuleId, type_id: u16) -> Option<DynComponentId> {
    world.resource::<VmComponentKeys>()?.key(module_id, type_id)
}

fn module_keys(world: &World, module_id: ModuleId) -> Box<[DynComponentId]> {
    world
        .resource::<VmComponentKeys>()
        .map_or_else(Box::default, |keys| keys.module(module_id).into())
}

/// `entity`'s instance of `module_id`'s component type `type_id`.
pub fn local_component(
    world: &World,
    entity: Entity,
    module_id: ModuleId,
    type_id: u16,
) -> Option<&VmComponentInstance> {
    world.get_dynamic(entity, key_of(world, module_id, type_id)?)
}

/// `entity`'s instances of `module_id`'s component types, by type index.
pub fn local_components_of(
    world: &World,
    entity: Entity,
    module_id: ModuleId,
) -> impl Iterator<Item = &VmComponentInstance> {
    world
        .resource::<VmComponentKeys>()
        .map_or(&[][..], |keys| keys.module(module_id))
        .iter()
        .filter_map(move |&key| world.get_dynamic(entity, key))
}

/// [`local_component`], to change: records a change of that type.
pub(crate) fn local_component_mut(
    world: &mut World,
    entity: Entity,
    module_id: ModuleId,
    type_id: u16,
) -> Option<&mut VmComponentInstance> {
    let key = key_of(world, module_id, type_id)?;
    world.get_dynamic_mut(entity, key)
}

/// The entities that have `module_id`'s component type `type_id`.
pub fn local_component_entities(world: &World, module_id: ModuleId, type_id: u16) -> &[Entity] {
    key_of(world, module_id, type_id).map_or(&[], |key| world.component_entities(key))
}

/// Whether `entity` has any component type of `module_id`.
pub(crate) fn has_module_component(world: &World, entity: Entity, module_id: ModuleId) -> bool {
    world.resource::<VmComponentKeys>().is_some_and(|keys| {
        keys.module(module_id)
            .iter()
            .any(|&key| world.has_type(entity, key))
    })
}

/// Visit every component instance of `module_id`.
pub(super) fn for_each_module_instance(
    world: &World,
    module_id: ModuleId,
    mut visit: impl FnMut(&VmComponentInstance),
) {
    let Some(keys) = world.resource::<VmComponentKeys>() else {
        return;
    };
    for &key in keys.module(module_id) {
        for &entity in world.component_entities(key) {
            if let Some(instance) = world.get_dynamic::<VmComponentInstance>(entity, key) {
                visit(instance);
            }
        }
    }
}

fn on_local_component_despawn(world: &mut World, entity: Entity, id: DynComponentId) {
    let (module_id, inline, inline_len, spilled) = {
        let Some(instance) = world.get_dynamic::<VmComponentInstance>(entity, id) else {
            return;
        };
        let mut inline = [Val::UNIT; 16];
        let mut inline_len = 0usize;
        let mut spilled = Vec::new();
        for &val in instance.fields.as_slice() {
            if VmRuntime::needs_drop(val) {
                if inline_len < inline.len() {
                    inline[inline_len] = val;
                    inline_len += 1;
                } else {
                    spilled.push(val);
                }
            }
        }
        if inline_len == 0 && spilled.is_empty() {
            return;
        }
        (instance.module_id, inline, inline_len, spilled)
    };
    super::captures::release(world, module_id, &inline[..inline_len]);
    super::captures::release(world, module_id, &spilled);
}

fn register(world: &mut World) -> DynComponentId {
    world.register_dynamic_component::<VmComponentInstance>(Some(on_local_component_despawn))
}

/// Give each component type of a newly loaded module its key.
pub(super) fn register_module_components(
    world: &mut World,
    module_id: ModuleId,
    view: ModuleView<'_>,
) {
    let keys = (0..view.component_count())
        .map(|_| register(world))
        .collect();
    world
        .resource_mut::<VmComponentKeys>()
        .expect("installed component keys")
        .replace(module_id, Some(keys));
}

/// Give `entity` the defaults of `module_id`'s component type `type_id`,
/// replacing an instance it had and returning the replaced instance if any.
pub(super) fn attach_local_component(
    world: &mut World,
    entity: Entity,
    module_id: ModuleId,
    schema: ComponentView<'_>,
    type_id: u16,
) -> Result<Option<VmComponentInstance>, VmError> {
    if !world.is_alive(entity) {
        return Err(VmError::InvalidEntity);
    }
    let key = key_of(world, module_id, type_id).ok_or(VmError::TypeMismatch)?;
    let instance = VmComponentInstance {
        module_id,
        type_id,
        fields: VmFieldStorage::defaults(schema),
    };
    let previous = if let Some(existing) = world.get_dynamic_mut::<VmComponentInstance>(entity, key)
    {
        Some(core::mem::replace(existing, instance))
    } else {
        world.insert_dynamic(entity, key, instance);
        None
    };
    Ok(previous)
}

/// Take `entity`'s instance of `module_id`'s component type `type_id`.
pub(super) fn remove_local_component(
    world: &mut World,
    entity: Entity,
    module_id: ModuleId,
    type_id: u16,
) -> Option<VmComponentInstance> {
    let key = key_of(world, module_id, type_id)?;
    world.remove_dynamic(entity, key)
}

/// Remove every row of `key` (no despawn hooks: the rows' module owns what
/// they hold and releases it itself).
fn clear(world: &mut World, key: DynComponentId) {
    while let Some(&entity) = world.component_entities(key).last() {
        world.remove_dynamic::<VmComponentInstance>(entity, key);
    }
}

/// An unloaded module's component types: their rows go and their keys are
/// released.
pub(super) fn remove_module_local_components(world: &mut World, module_id: ModuleId) {
    let Some(keys) = world
        .resource_mut::<VmComponentKeys>()
        .and_then(|keys| keys.replace(module_id, None))
    else {
        return;
    };
    for &key in keys.iter() {
        clear(world, key);
        world.release_dynamic_component(key);
    }
}

/// What a reload changed in a module's component types, to commit or undo.
pub(super) struct LocalMigration {
    module_id: ModuleId,
    old_keys: Box<[DynComponentId]>,
    new_keys: Box<[DynComponentId]>,
    /// Each instance as it was before the reload.
    rows: Vec<(Entity, VmComponentInstance)>,
}

impl LocalMigration {
    /// The field values of the instances as they were before the reload.
    pub(super) fn values(&self) -> impl Iterator<Item = Val> + '_ {
        self.rows
            .iter()
            .flat_map(|(_, instance)| instance.fields.as_slice().iter().copied())
    }
}

/// Move a module's component instances to the reloaded module's types: a
/// type whose name stays keeps its key, and each instance its fields by
/// name, type and enum; a removed type loses its instances, and so does an
/// instance whose motion field no longer holds a motion.
pub(super) fn migrate_local_components(
    world: &mut World,
    module_id: ModuleId,
    old: ModuleView<'_>,
    new: ModuleView<'_>,
) -> LocalMigration {
    let old_keys = module_keys(world, module_id);
    let old_names: Vec<Option<&str>> = old
        .iter_components()
        .map(|schema| old.get_str(schema.name_str_idx))
        .collect();
    let new_keys: Box<[DynComponentId]> = new
        .iter_components()
        .map(|schema| {
            let name = new.get_str(schema.name_str_idx);
            match old_names.iter().position(|old| *old == name) {
                Some(old_id) if old_id < old_keys.len() => old_keys[old_id],
                _ => register(world),
            }
        })
        .collect();
    let mut rows = Vec::new();
    for &key in old_keys.iter() {
        for &entity in world.component_entities(key) {
            if let Some(instance) = world.get_dynamic::<VmComponentInstance>(entity, key) {
                rows.push((entity, instance.clone()));
            }
        }
    }
    for (entity, instance) in &rows {
        let key = old_keys[usize::from(instance.type_id)];
        match migrated(instance, old, new) {
            Some(migrated) => {
                if let Some(row) = world.get_dynamic_mut::<VmComponentInstance>(*entity, key) {
                    *row = migrated;
                }
            }
            None => {
                world.remove_dynamic::<VmComponentInstance>(*entity, key);
            }
        }
    }
    world
        .resource_mut::<VmComponentKeys>()
        .expect("installed component keys")
        .replace(module_id, Some(new_keys.clone()));
    LocalMigration {
        module_id,
        old_keys,
        new_keys,
        rows,
    }
}

/// `instance` as an instance of the new module's type of the same name.
fn migrated(
    instance: &VmComponentInstance,
    old: ModuleView<'_>,
    new: ModuleView<'_>,
) -> Option<VmComponentInstance> {
    let old_schema = old.get_component(instance.type_id)?;
    let name = old.get_str(old_schema.name_str_idx);
    let (new_type_id, new_schema) = new
        .iter_components()
        .enumerate()
        .find(|(_, schema)| new.get_str(schema.name_str_idx) == name)?;
    let mut fields = VmFieldStorage::defaults(new_schema);
    for (new_idx, dst) in fields.as_mut_slice().iter_mut().enumerate() {
        let new_field = new_schema.get_field(new_idx as u8).expect("verified field");
        let name = new.get_str(new_field.name_str_idx);
        let Some(old_idx) = (0..old_schema.field_count).find(|&idx| {
            old_schema.get_field(idx).is_some_and(|field| {
                field.ty_tag == new_field.ty_tag
                    && (field.enum_hash == 0
                        || new_field.enum_hash == 0
                        || field.enum_hash == new_field.enum_hash)
                    && old.get_str(field.name_str_idx) == name
            })
        }) else {
            continue;
        };
        let value = instance.fields.as_slice()[usize::from(old_idx)];
        if let Some(mut value) = value.remap_literal(old, new) {
            if value.tag == ValTag::Enum as u8 && new_field.default_val.tag == ValTag::Enum as u8 {
                value.flags = new_field.default_val.flags;
            }
            *dst = value;
        }
    }
    Some(VmComponentInstance {
        module_id: instance.module_id,
        type_id: new_type_id as u16,
        fields,
    })
}

/// The reload committed: the keys of removed types, whose instances are
/// gone, are released.
pub(super) fn commit_local_migration(world: &mut World, migration: LocalMigration) {
    for &key in migration.old_keys.iter() {
        if !migration.new_keys.contains(&key) {
            clear(world, key);
            world.release_dynamic_component(key);
        }
    }
}

/// The reload failed: the module's types get their old keys and the
/// instances their values from before it; the keys of new types are
/// released.
pub(super) fn restore_local_components(world: &mut World, migration: LocalMigration) {
    let LocalMigration {
        module_id,
        old_keys,
        new_keys,
        rows,
    } = migration;
    for &key in new_keys.iter() {
        clear(world, key);
        if !old_keys.contains(&key) {
            world.release_dynamic_component(key);
        }
    }
    for &key in old_keys.iter() {
        clear(world, key);
    }
    for (entity, instance) in rows {
        let key = old_keys[usize::from(instance.type_id)];
        world.insert_dynamic(entity, key, instance);
    }
    world
        .resource_mut::<VmComponentKeys>()
        .expect("installed component keys")
        .replace(module_id, Some(old_keys));
}

#[cfg(test)]
mod tests {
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
}
