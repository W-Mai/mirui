//! A reload keeps its undo information through the host's acceptance check.
//! Both immediate replacement and first-frame validation share the same
//! model migration, remount, asset retirement and rollback paths.

use super::*;

struct PendingRemount {
    id: MountId,
    parent: Entity,
    next_sibling: Option<Entity>,
    position: Option<mirui::__macro_support::SiblingPosition>,
    compose_name: String,
    old_args: Vec<Val>,
    new_args: Vec<Val>,
}

pub(super) struct Reload {
    module_id: ModuleId,
    old_module: Module,
    old_revision: u64,
    old_namespace: String,
    old_assets: ScopedAssets,
    old_fast_mod: Rc<crate::fast::FastModule>,
    old_model_collections: Box<[ModelCollectionMeta]>,
    old_event_keys: Vec<u32>,
    old_native_links: Vec<u32>,
    old_slots_snapshot: Vec<(ModelSlotId, DynamicModelSlot)>,
    existing_slots: Vec<ModelSlotId>,
    newly_allocated_slots: Vec<ModelSlotId>,
    made_items: Vec<ModelSlotId>,
    remounts: Vec<PendingRemount>,
    old_local_components_snapshot: local_components::LocalMigration,
    claimed: Vec<bool>,
    dropped_items: Vec<ModelSlotId>,
    snapshot_only_heaps: Vec<usize>,
    snapshot_only_handles: Vec<u32>,
    snapshot_only_strings: Vec<u32>,
}

impl VmRuntime {
    /// Replace a module under its current namespace, keeping the old revision
    /// available until `activate` accepts the new one. A host can run its
    /// installers and require a successful first frame inside this callback.
    ///
    /// An error restores the module, mounts, model slots and assets. The callback
    /// cannot recursively unload or replace this module. Host actions, external
    /// writes and other application resources are outside this rollback.
    pub fn activate_reload<B: Surface, F: RendererFactory<B>, T, E: From<VmError>>(
        app: &mut App<B, F>,
        module: ModuleId,
        replacement: &Module,
        activate: impl FnOnce(&mut App<B, F>) -> Result<T, E>,
    ) -> Result<T, E> {
        let prepared = Self::with_runtime_checked(&mut app.world, |rt, world| {
            let namespace: String = rt
                .module_namespace(module)
                .ok_or(VmError::ModuleNotFound)?
                .into();
            rt.prepare_reload(world, module, replacement.clone(), Some(&namespace))
        });
        install_pending_effects(&mut app.world);
        let reload = prepared?;
        Self::resync_module_systems(&mut app.world, &mut app.systems, module);
        let result = activate(app);
        let finished = Self::with_runtime_checked(&mut app.world, |rt, world| {
            if result.is_ok() {
                rt.accept_reload(world, reload)
            } else {
                rt.reject_reload(world, reload)
            }
        });
        if result.is_err() {
            install_pending_effects(&mut app.world);
            Self::resync_module_systems(&mut app.world, &mut app.systems, module);
        }
        finished?;
        result
    }

    pub(super) fn prepare_reload(
        &mut self,
        world: &mut World,
        module_id: ModuleId,
        new_module: Module,
        namespace_override: Option<&str>,
    ) -> Result<Reload, VmError> {
        if self.get_module(module_id).is_some_and(|m| m.activating) {
            return Err(VmError::Reentrancy);
        }
        // 1. Atomic pre-verification BEFORE touching any live state or UI.
        let new_view = new_module.verified_view(&self.limits)?;
        let new_native_links = self.resolve_natives(new_view)?;

        let mod_pos = self
            .modules
            .iter()
            .position(|m| m.id == module_id)
            .ok_or(VmError::ModuleNotFound)?;

        // 2. Pre-check that every live active mount's compose entry still exists with compatible arity.
        for mount in &self.mounts {
            if mount.module_id == module_id && world.is_alive(mount.parent) {
                let Some(fn_id) = new_view.find_function(&mount.compose_name) else {
                    return Err(VmError::FunctionNotFound);
                };
                if let Some(hdr) = new_view.get_function(fn_id)
                    && usize::from(hdr.param_slots) > mount.args.len() + 1
                {
                    return Err(VmError::TypeMismatch);
                }
            }
        }

        // 3. Pre-decode all bundle assets BEFORE mutating any world manager or live UI.
        let decoded_assets = if new_module.is_container() {
            decode_bundle_assets(
                world,
                new_view,
                &new_module,
                &self.registry,
                &self.modules,
                self.vm_limits.asset_bytes,
            )?
        } else {
            Vec::new()
        };

        // Preserve string-backed values from live components, model fields, active mount args,
        // and scheduled bindings before changing any live state.
        let retained =
            self.collect_retained_reload_strings(world, &self.modules[mod_pos], new_view)?;
        let mut new_module = new_module;
        new_module.retained = (retained.bytes() != 0).then(|| Rc::new(retained));
        let new_view = new_module.view().expect("verified replacement module");

        // Snapshot prior module state so a failed remount rolls back atomically.
        let old_module = self.modules[mod_pos].module.clone();
        let old_view = old_module.view().expect("verified previous module");
        let old_namespace = self.modules[mod_pos].namespace.clone();
        let old_revision = self.modules[mod_pos].revision;
        let existing_slots = self.modules[mod_pos].model_slots.clone();
        let existing_items = self.item_slots_of(module_id);
        let old_slots_snapshot: Vec<(ModelSlotId, DynamicModelSlot)> = existing_slots
            .iter()
            .chain(&existing_items)
            .map(|&sid| (sid, self.model_slots[sid.0 as usize].clone()))
            .collect();

        // 4. Commit decoded assets (old assets are unloaded only after remount succeeds).
        let mut new_assets = ScopedAssets::new(module_id);
        install_decoded_bundle_assets(
            world,
            decoded_assets,
            &mut new_assets,
            &mut self.next_asset_revision,
            #[cfg(feature = "audio")]
            &mut self.audio_clip_refs,
        );

        // 5. Preserve slots by model name. Unrelated models can occupy the same position.
        let new_models: Vec<_> = new_view
            .iter_models()
            .map(|model_opt| model_opt.expect("verified model"))
            .collect();
        let mut claimed = alloc::vec![false; existing_slots.len()];
        let mut matched_old: Vec<Option<usize>> = alloc::vec![None; new_models.len()];
        for (idx, model) in new_models.iter().enumerate() {
            let name = new_view.get_str(model.name_str_idx).expect("verified str");
            if let Some(pos) = existing_slots
                .iter()
                .enumerate()
                .find(|&(i, &sid)| !claimed[i] && self.model_slots[sid.0 as usize].name == name)
                .map(|(i, _)| i)
            {
                claimed[pos] = true;
                matched_old[idx] = Some(pos);
            }
        }
        let mut updated_slots = Vec::with_capacity(new_models.len());
        let mut newly_allocated_slots = Vec::new();
        let mut created = Vec::new();
        let mut refills = Vec::new();
        for (idx, model) in new_models.iter().enumerate() {
            let name = new_view.get_str(model.name_str_idx).expect("verified str");
            let mut new_fields = Vec::new();
            if !model.item_only {
                new_fields.reserve(usize::from(model.field_count));
                for fidx in 0..model.field_count {
                    let field = model.get_field(fidx).expect("verified field");
                    let fname = new_view.get_str(field.name_str_idx).expect("verified str");
                    new_fields.push((fname, field.default_val, field.flags));
                }
            }
            if let Some(pos) = matched_old[idx] {
                let slot_id = existing_slots[pos];
                self.model_slots[slot_id.0 as usize].name = String::from(name);
                self.model_slots[slot_id.0 as usize].owner_module = Some(module_id);
                self.model_slots[slot_id.0 as usize].model_idx = idx as u16;
                self.model_slots[slot_id.0 as usize].item_only = model.item_only;
                let fresh = self.model_slots[slot_id.0 as usize].migrate_schema(
                    &new_fields,
                    old_view,
                    new_view,
                );
                if !fresh.is_empty() && !model.item_only {
                    refills.push((idx as u16, slot_id, fresh));
                }
                updated_slots.push(slot_id);
            } else {
                let slot = if model.item_only {
                    DynamicModelSlot::new_item_only_placeholder(module_id, name, idx as u16)
                } else {
                    let mut slot = DynamicModelSlot::new(module_id, name, &new_fields);
                    slot.model_idx = idx as u16;
                    slot
                };
                let slot_id = self.alloc_model_slot(slot);
                newly_allocated_slots.push(slot_id);
                created.push((idx as u16, slot_id));
                updated_slots.push(slot_id);
            }
        }
        // Items take the fields of their model of the same name; those whose
        // model is gone are released with the old module.
        let mut dropped_items = Vec::new();
        for &sid in &existing_items {
            let name = self.model_slots[sid.0 as usize].name.clone();
            let Some((new_model_idx, model)) = new_models
                .iter()
                .enumerate()
                .find(|(_, model)| new_view.get_str(model.name_str_idx) == Some(name.as_str()))
            else {
                dropped_items.push(sid);
                continue;
            };
            let new_fields: Vec<_> = (0..model.field_count)
                .filter_map(|fidx| model.get_field(fidx))
                .map(|field| {
                    let fname = new_view.get_str(field.name_str_idx).expect("verified str");
                    (fname, field.default_val, field.flags)
                })
                .collect();
            self.model_slots[sid.0 as usize].model_idx = new_model_idx as u16;
            self.model_slots[sid.0 as usize].migrate_schema(&new_fields, old_view, new_view);
        }
        // Instances keep their native nodes while the ownership trees keep
        // their shape; otherwise the module's trees register again, each
        // list taking the items of the owner's old list of the same item
        // model. Items no new tree reaches are released.
        let mut made_items = Vec::new();
        if model_tree_shape(old_view, &existing_slots) == model_tree_shape(new_view, &updated_slots)
        {
            self.register_model_trees(
                world,
                new_view,
                &updated_slots,
                &newly_allocated_slots,
                &crate::lang::model_list::CollectionSeed::empty(),
            );
        } else {
            let (old_lists, old_maps, old_sets) =
                self.owned_collections(old_view, &existing_slots, &existing_items);
            let carried = self.reshape_items(
                module_id,
                new_view,
                &existing_items,
                &dropped_items,
                &mut made_items,
            );
            let (lists, maps, sets) = if carried {
                self.carried_collections(
                    new_view,
                    &updated_slots,
                    &existing_items,
                    old_lists,
                    old_maps,
                    old_sets,
                )
            } else {
                (Vec::new(), Vec::new(), Vec::new())
            };
            for &sid in &existing_items {
                self.model_slots[sid.0 as usize].model = None;
            }
            let list_items = |owner: ModelSlotId, list: u16| {
                lists
                    .iter()
                    .find(|(o, l, _)| *o == owner && *l == list)
                    .map(|(_, _, items)| items.clone())
                    .unwrap_or_default()
            };
            let map_entries = |owner: ModelSlotId, map: u16| {
                maps.iter()
                    .find(|(o, m, _)| *o == owner && *m == map)
                    .map(|(_, _, entries)| entries.clone())
                    .unwrap_or_default()
            };
            let set_keys = |owner: ModelSlotId, set: u16| {
                sets.iter()
                    .find(|(o, s, _)| *o == owner && *s == set)
                    .map(|(_, _, keys)| keys.clone())
                    .unwrap_or_default()
            };
            let seed = crate::lang::model_list::CollectionSeed {
                list_items: &list_items,
                map_entries: &map_entries,
                set_keys: &set_keys,
            };
            self.register_model_trees(world, new_view, &updated_slots, &updated_slots, &seed);
            dropped_items = existing_items
                .iter()
                .chain(&made_items)
                .copied()
                .filter(|&sid| self.model_slots[sid.0 as usize].model.is_none())
                .collect();
            made_items.retain(|sid| !dropped_items.contains(sid));
        }

        // 6. Prune dead-parent mounts, snapshot surviving next-sibling anchors,
        //    and retire old subtrees & app listeners.
        self.mounts.retain(|m| world.is_alive(m.parent));
        let mut all_retiring_roots: Vec<Entity> = Vec::new();
        for mount in &self.mounts {
            if mount.module_id == module_id {
                all_retiring_roots.extend_from_slice(&mount.roots);
            }
        }

        let mut remounts: Vec<PendingRemount> = Vec::new();
        for mount in &mut self.mounts {
            if mount.module_id == module_id {
                let next_sibling = mount.roots.last().and_then(|last_root| {
                    world.get::<Children>(mount.parent).and_then(|children| {
                        let pos = children.0.iter().position(|e| e == last_root)?;
                        children.0[pos + 1..]
                            .iter()
                            .copied()
                            .find(|e| !all_retiring_roots.contains(e))
                    })
                });
                let position = mount
                    .roots
                    .first()
                    .map(|&root| mirui::__macro_support::written_position(world, root));
                for root in mount.roots.drain(..) {
                    if world.is_alive(root) {
                        despawn_subtree(world, root);
                    }
                }
                for anchor in mount.anchors.drain(..) {
                    if world.is_alive(anchor) {
                        despawn_subtree(world, anchor);
                    }
                }
                let old_args = mount.args.clone();
                let new_args: Vec<Val> = old_args
                    .iter()
                    .map(|&arg| {
                        arg.remap_literal(old_view, new_view)
                            .expect("preflight retained mount arguments")
                    })
                    .collect();
                mount.args = new_args.clone();
                remounts.push(PendingRemount {
                    id: mount.id,
                    parent: mount.parent,
                    next_sibling,
                    position,
                    compose_name: mount.compose_name.clone(),
                    old_args,
                    new_args,
                });
            }
        }
        self.drain_dropped_values(world);
        let old_local_components_snapshot =
            migrate_local_components(world, module_id, old_view, new_view);

        // 7. Refresh exported compose table (preserving module namespace) and swap module & assets.
        let new_namespace = String::from(
            namespace_override
                .filter(|s| !s.is_empty())
                .or_else(|| new_view.module_name())
                .or_else(|| {
                    let prev = self.modules[mod_pos].namespace.as_str();
                    (!prev.is_empty()).then_some(prev)
                })
                .unwrap_or(""),
        );
        self.registry.unregister_module_exports(module_id);
        for i in 0..new_view.export_count() {
            if let Some(exp) = new_view.get_export(i)
                && matches!(
                    exp.kind,
                    crate::format::ExportKind::Compose | crate::format::ExportKind::Preview
                )
                && let Some(ename) = new_view.get_str(exp.name_str_idx)
            {
                self.registry
                    .register_module_compose(&new_namespace, ename, module_id);
            }
        }
        let old_assets = core::mem::replace(&mut self.modules[mod_pos].assets, new_assets);
        self.modules[mod_pos].namespace = new_namespace;
        self.modules[mod_pos].live.replace(&new_module);
        self.modules[mod_pos].commit_selectors = commit_selectors(new_view);
        let old_fast_mod = core::mem::replace(
            &mut self.modules[mod_pos].fast_mod,
            Rc::new(crate::fast::FastModule::new(
                new_view,
                self.vm_limits.predecode_instructions,
            )),
        );
        let old_model_collections = core::mem::replace(
            &mut self.modules[mod_pos].model_collections,
            index_model_collections(new_view),
        );
        let new_event_keys = self.alloc_event_keys(new_view);
        let old_event_keys =
            core::mem::replace(&mut self.modules[mod_pos].event_keys, new_event_keys);
        self.modules[mod_pos].module = new_module;
        self.modules[mod_pos].const_statics = Default::default();
        let old_native_links = self.replace_native_links(module_id, new_native_links);
        self.modules[mod_pos].revision = self.modules[mod_pos].revision.wrapping_add(1);
        self.modules[mod_pos].model_slots = updated_slots;
        self.resync_module_timers(world, mod_pos);

        // Release old compose-local handles before remounting (preventing cap exhaustion on reload
        // and preserving fresh handles created during remount), while keeping any resources
        // reachable from `old_slots_snapshot` / `old_local_components_snapshot` alive until commit
        // in case remount rolls back.
        let mut retained_slots = self.modules[mod_pos].model_slots.clone();
        retained_slots.extend(self.item_slots_of(module_id));
        let live_marks = self.mark_reachable(world, module_id, &retained_slots, &[]);
        let snapshot_roots: Vec<Val> = old_slots_snapshot
            .iter()
            .flat_map(|(_, snap)| snap.fields.iter().map(|field| field.value))
            .chain(old_local_components_snapshot.values())
            .collect();
        let mut all_marks = live_marks.clone();
        self.trace_reachable(module_id, snapshot_roots, &mut all_marks);
        let snapshot_only_strings: Vec<u32> = all_marks
            .strings
            .iter()
            .zip(&live_marks.strings)
            .enumerate()
            .filter_map(|(i, (&all, &live))| (all && !live).then_some(i as u32))
            .collect();
        let snapshot_only_heaps: Vec<usize> = all_marks
            .heap
            .iter()
            .zip(&live_marks.heap)
            .enumerate()
            .filter_map(|(i, (&all, &live))| (all && !live).then_some(i))
            .collect();
        let snapshot_only_handles: Vec<u32> = all_marks
            .handles
            .iter()
            .zip(&live_marks.handles)
            .enumerate()
            .filter_map(|(i, (&all, &live))| (all && !live).then_some(i as u32))
            .collect();
        self.sweep_unreachable(module_id, &all_marks);

        // 8. Remount active mounts in place (preserving original sibling position).
        //    If any compose fails at runtime, roll back to `old_module` atomically.
        let pending_before = self.pending_effects.len();
        // Instances that did not exist before run their initialiser first;
        // migrated ones keep their live values.
        let mut remount_err = self
            .run_model_inits(world, module_id, &created)
            .and_then(|()| self.refill_model_fields(world, module_id, &refills))
            .err();
        for remount in &remounts {
            if remount_err.is_some() {
                break;
            }
            if !world.is_alive(remount.parent) {
                continue;
            }
            let before = world
                .get::<Children>(remount.parent)
                .map_or(0, |c| c.0.len());
            let anchors_before = self.mount_anchors.len();
            if let Err(err) = self.run_compose_into(
                world,
                remount.parent,
                module_id,
                &remount.compose_name,
                &remount.new_args,
                true,
            ) {
                self.pending_effects.truncate(pending_before);
                for anchor in self.mount_anchors.drain(anchors_before..) {
                    if world.is_alive(anchor) {
                        despawn_subtree(world, anchor);
                    }
                }
                cleanup_spawned_children(world, remount.parent, before);
                remount_err = Some(err);
                break;
            }
            let spawned = slice_children_from(world, remount.parent, before);
            let anchors = self.mount_anchors.split_off(anchors_before);
            reposition_spawned_before(world, remount.parent, before, remount.next_sibling);
            restore_written_position(world, &spawned, remount.position);
            if let Some(m) = self.mounts.iter_mut().find(|m| m.id == remount.id) {
                m.roots = spawned;
                m.anchors = anchors;
            }
        }

        let reload = Reload {
            module_id,
            old_module,
            old_revision,
            old_namespace,
            old_assets,
            old_fast_mod,
            old_model_collections,
            old_event_keys,
            old_native_links,
            old_slots_snapshot,
            existing_slots,
            newly_allocated_slots,
            made_items,
            remounts,
            old_local_components_snapshot,
            claimed,
            dropped_items,
            snapshot_only_heaps,
            snapshot_only_handles,
            snapshot_only_strings,
        };
        if let Some(err) = remount_err {
            self.reject_reload(world, reload)?;
            return Err(err);
        }
        self.modules[mod_pos].activating = true;
        self.refresh_views(world, module_id, mod_pos);
        Ok(reload)
    }

    fn refresh_views(&mut self, world: &mut World, module_id: ModuleId, mod_pos: usize) {
        let natives = module_natives(&self.component_types, module_id);
        let loaded = &mut self.modules[mod_pos];
        views::remove_module_views(world, &mut loaded.views);
        let view = loaded.module.view().expect("verified module");
        loaded.views = views::register_module_views(world, module_id, view, natives);
    }
    fn reject_reload(&mut self, world: &mut World, reload: Reload) -> Result<(), VmError> {
        let Reload {
            module_id,
            old_module,
            old_revision,
            old_namespace,
            old_assets,
            old_fast_mod,
            old_model_collections,
            old_event_keys,
            old_native_links,
            old_slots_snapshot,
            existing_slots,
            newly_allocated_slots,
            made_items,
            remounts,
            old_local_components_snapshot,
            ..
        } = reload;
        let mod_pos = self
            .module_position(module_id)
            .ok_or(VmError::ModuleNotFound)?;
        let activated = core::mem::take(&mut self.modules[mod_pos].activating);
        // Roll back all partially remounted subtrees, listeners, model slots, assets, and module.
        for mount in &mut self.mounts {
            if mount.module_id == module_id {
                for root in mount.roots.drain(..) {
                    if world.is_alive(root) {
                        despawn_subtree(world, root);
                    }
                }
                for anchor in mount.anchors.drain(..) {
                    if world.is_alive(anchor) {
                        despawn_subtree(world, anchor);
                    }
                }
            }
        }
        self.mounts
            .retain(|m| m.module_id != module_id || remounts.iter().any(|r| r.id == m.id));
        self.drain_dropped_values(world);
        for sid in newly_allocated_slots {
            self.release_model_slot(sid);
        }
        for sid in made_items {
            self.release_item_slot(sid);
        }
        for (sid, snapshot) in old_slots_snapshot {
            // The snapshot shares the instance's root and publisher, which
            // the migration rebound to the new fields.
            snapshot.rebind();
            self.model_slots[sid.0 as usize] = snapshot;
        }
        let mut failed_assets = core::mem::replace(&mut self.modules[mod_pos].assets, old_assets);
        let failed_module = core::mem::replace(&mut self.modules[mod_pos].module, old_module);
        self.modules[mod_pos].namespace = old_namespace.clone();
        self.modules[mod_pos]
            .live
            .replace(&self.modules[mod_pos].module);
        self.modules[mod_pos].commit_selectors = commit_selectors(
            self.modules[mod_pos]
                .module
                .view()
                .expect("verified module"),
        );
        self.modules[mod_pos].fast_mod = old_fast_mod;
        self.modules[mod_pos].model_collections = old_model_collections;
        self.modules[mod_pos].event_keys = old_event_keys;
        self.modules[mod_pos].const_statics = Default::default();
        self.replace_native_links(module_id, old_native_links);
        self.modules[mod_pos].revision = old_revision;
        self.modules[mod_pos].model_slots = existing_slots;
        self.registry.unregister_module_exports(module_id);
        let restored_view = self.modules[mod_pos].view();
        for i in 0..restored_view.export_count() {
            if let Some(exp) = restored_view.get_export(i)
                && matches!(
                    exp.kind,
                    crate::format::ExportKind::Compose | crate::format::ExportKind::Preview
                )
                && let Some(ename) = restored_view.get_str(exp.name_str_idx)
            {
                self.registry
                    .register_module_compose(&old_namespace, ename, module_id);
            }
        }
        restore_local_components(world, old_local_components_snapshot);
        if activated {
            self.refresh_views(world, module_id, mod_pos);
        }
        failed_assets.unload(
            world,
            failed_module.raw_bytes(),
            &self.modules,
            #[cfg(feature = "audio")]
            &mut self.audio_clip_refs,
        );
        self.resync_module_timers(world, mod_pos);
        let mut restored_slots = self.modules[mod_pos].model_slots.clone();
        restored_slots.extend(self.item_slots_of(module_id));
        self.reclaim_unreachable(world, module_id, &restored_slots, &[]);
        let mut restore_error = None;
        for remount in &remounts {
            if let Some(m) = self.mounts.iter_mut().find(|m| m.id == remount.id) {
                m.args = remount.old_args.clone();
            }
            if !world.is_alive(remount.parent) {
                continue;
            }
            let before = world
                .get::<Children>(remount.parent)
                .map_or(0, |c| c.0.len());
            let anchors_before = self.mount_anchors.len();
            let outcome = self.run_compose_into(
                world,
                remount.parent,
                module_id,
                &remount.compose_name,
                &remount.old_args,
                true,
            );
            if let Err(error) = outcome {
                restore_error.get_or_insert(error);
                for anchor in self.mount_anchors.drain(anchors_before..) {
                    if world.is_alive(anchor) {
                        despawn_subtree(world, anchor);
                    }
                }
                cleanup_spawned_children(world, remount.parent, before);
            } else {
                let spawned = slice_children_from(world, remount.parent, before);
                let anchors = self.mount_anchors.split_off(anchors_before);
                reposition_spawned_before(world, remount.parent, before, remount.next_sibling);
                restore_written_position(world, &spawned, remount.position);
                if let Some(m) = self.mounts.iter_mut().find(|m| m.id == remount.id) {
                    m.roots = spawned;
                    m.anchors = anchors;
                }
            }
        }
        restore_error.map_or(Ok(()), Err)
    }

    pub(super) fn accept_reload(
        &mut self,
        world: &mut World,
        reload: Reload,
    ) -> Result<(), VmError> {
        let Reload {
            module_id,
            old_module,
            mut old_assets,
            existing_slots,
            old_local_components_snapshot,
            claimed,
            dropped_items,
            snapshot_only_heaps,
            snapshot_only_handles,
            snapshot_only_strings,
            ..
        } = reload;
        self.get_module_mut(module_id)
            .ok_or(VmError::ModuleNotFound)?
            .activating = false;
        // 9. Commit: release removed model slots, snapshot-only dropped field handles, and replaced assets.
        commit_local_migration(world, old_local_components_snapshot);
        for (i, &sid) in existing_slots.iter().enumerate() {
            if !claimed[i] {
                self.release_model_slot(sid);
            }
        }
        for sid in dropped_items {
            self.release_item_slot(sid);
        }
        for idx in snapshot_only_heaps {
            self.heap.free_by_idx(module_id, idx);
        }
        for id in snapshot_only_handles {
            self.native_handles.free_by_id(module_id, id);
        }
        for id in snapshot_only_strings {
            self.free_string_slot(module_id, id);
        }
        old_assets.unload(
            world,
            old_module.raw_bytes(),
            &self.modules,
            #[cfg(feature = "audio")]
            &mut self.audio_clip_refs,
        );
        #[cfg(feature = "persistence")]
        self.sync_persistence(world, module_id);

        Ok(())
    }
}
