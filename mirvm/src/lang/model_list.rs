//! `ModelList::*`: the owned model lists of a module's models. Each
//! operation forwards to the native `ModelList<DynRoot>` of the owner's
//! tree and keeps only the VM's own bookkeeping: the slots that hold an
//! item's fields are allocated when it is added and released when the
//! native list drops it.
//!
//! Inside an update of the owner's tree (a mutating method is running) an
//! operation works on the list value, as a declared model's method does on
//! `self.items`; outside one it goes through the list's registered handle,
//! so each operation is its own update, as a declared model's list handle
//! makes it. Reads outside an update track the list's structure.
//!
//! Operands: `owner` is a model handle, `list` the index of the list among
//! the owner's schema children, an item a model handle. A fallible
//! operation returns `(tag, payload)`: tag 0 and the payload, or tag 1 and
//! the `CollectionError`.

use alloc::rc::Rc;
use alloc::vec::Vec;

use mirui::core::model::{
    CollectionError, DynChildInit, DynModel, DynNode, DynOwned, DynRoot, ModelList, ModelListHandle,
};

use super::{BAD, LangCx, R, at, put, u32_at, usize_at};
use crate::error::TrapCode;
use crate::format::{ModelChildKind, ModelSchema, ModelView, ModuleView};
use crate::model::{DynPublish, DynamicModelSlot, ModelSlotId, SlotChild};
use crate::runtime::{ModuleId, VmRuntime};
use crate::val::{Val, ValTag};

/// Initial contents supplied for dynamic collections when constructing a [`DynNode`] tree.
pub(crate) struct CollectionSeed<'a> {
    pub list_items: &'a dyn Fn(ModelSlotId, u16) -> Vec<ModelSlotId>,
    pub map_entries: &'a dyn Fn(ModelSlotId, u16) -> Vec<(Vec<u8>, ModelSlotId)>,
    pub set_keys: &'a dyn Fn(ModelSlotId, u16) -> Vec<Vec<u8>>,
}

impl CollectionSeed<'_> {
    pub(crate) fn empty() -> Self {
        Self {
            list_items: &|_, _| Vec::new(),
            map_entries: &|_, _| Vec::new(),
            set_keys: &|_, _| Vec::new(),
        }
    }
}

/// The root value of a tree whose update a mutating method is running,
/// moved out of the native root for the duration of that method.
pub(crate) struct OpenRoot {
    model: Rc<DynModel>,
    value: DynRoot,
}

/// Move the root value `root` of `model`'s tree into the runtime while a
/// mutating method runs, leaving a placeholder that allocates nothing;
/// [`close`] moves it back. Returns the entry's index.
pub(crate) fn open(rt: &mut VmRuntime, model: &Rc<DynModel>, root: &mut DynRoot) -> usize {
    let placeholder = DynRoot::new(DynNode {
        host: Rc::clone(&rt.placeholder_host),
        children: Vec::new(),
    });
    let value = core::mem::replace(root, placeholder);
    rt.open_roots.push(OpenRoot {
        model: Rc::clone(model),
        value,
    });
    rt.open_roots.len() - 1
}

/// Move the value [`open`] took back into `root`.
pub(crate) fn close(rt: &mut VmRuntime, index: usize, root: &mut DynRoot) {
    rt.open_roots.truncate(index + 1);
    if let Some(open) = rt.open_roots.pop() {
        *root = open.value;
    }
}

/// The open root value of `model`'s tree. An entry a panic left behind is
/// never used: its tree is no longer updating.
pub(super) fn open_value<'a>(
    open: &'a mut [OpenRoot],
    model: &DynModel,
) -> Option<&'a mut DynRoot> {
    open.iter_mut()
        .rev()
        .find(|open| open.model.same_tree(model) && open.model.is_updating())
        .map(|open| &mut open.value)
}

/// The slot `handle` names in `module`: a declaration's instance, or a live
/// item whose generation the handle carries.
pub(crate) fn slot_of_handle(rt: &VmRuntime, module: ModuleId, handle: Val) -> Option<ModelSlotId> {
    let (id, generation) = ModelSlotId::of_handle(handle)?;
    let slot = rt.get_model_slot(id)?;
    (slot.owner_module == Some(module) && slot.generation == generation).then_some(id)
}

/// The slot of the instance whose fields `value` holds.
pub(crate) fn slot_of_value(value: &DynRoot) -> Option<ModelSlotId> {
    value
        .host()
        .as_any()
        .downcast_ref::<DynPublish>()
        .map(|host| ModelSlotId(host.slot.get()))
}

/// The item slots of the list `list` of instance `owner`, in order, while
/// its tree can be read.
pub(crate) fn list_items(
    rt: &VmRuntime,
    owner: ModelSlotId,
    list: u16,
) -> Option<Vec<ModelSlotId>> {
    let model = rt.get_model_slot(owner)?.model.as_ref()?;
    if !model.ready(false) {
        return None;
    }
    model.read(|root| {
        model
            .locate(root)?
            .list(list)?
            .iter()
            .map(|item| slot_of_value(item))
            .collect::<Option<Vec<_>>>()
    })
}

/// The registered node of the owner `handle` names.
pub(super) fn owner(cx: &LangCx<'_>, handle: Val) -> R<Rc<DynModel>> {
    let slot = slot_of_handle(cx.rt, cx.module, handle).ok_or(BAD)?;
    cx.rt
        .get_model_slot(slot)
        .and_then(|slot| slot.model.clone())
        .ok_or(BAD)
}

/// The item `handle` names, when it is an item of `owner`'s list `list`.
fn item_id(
    cx: &LangCx<'_>,
    owner: &DynModel,
    list: u16,
    handle: Val,
) -> Option<mirui::core::model::ModelItemId> {
    let slot = slot_of_handle(cx.rt, cx.module, handle)?;
    cx.rt
        .get_model_slot(slot)?
        .model
        .as_ref()?
        .item_of(owner, list)
}

pub(super) fn list_index(a: &[Val], i: usize) -> R<u16> {
    u16::try_from(u32_at(a, i)?).map_err(|_| BAD)
}

/// Where an operation on an owner's list runs: on the list value of the
/// open update of its tree, or through its registered handle, which opens
/// one per operation.
enum Target<'a> {
    Open(&'a mut ModelList<DynRoot>),
    Handle(ModelListHandle<DynRoot>),
}

fn target<'a>(open: &'a mut [OpenRoot], owner: &DynModel, list: u16) -> R<Target<'a>> {
    if let Some(root) = open_value(open, owner) {
        return owner
            .locate_mut(root)
            .and_then(|value| value.list_mut(list))
            .map(Target::Open)
            .ok_or(BAD);
    }
    // Where a native list handle would panic, trap; a list being iterated
    // is the handle's own `Iterating` error.
    if !owner.can_update() {
        return Err(TrapCode::ModelNotWritable);
    }
    owner.list(list).map(Target::Handle).ok_or(BAD)
}

/// Read the owner's list: the open value inside an update, else the
/// registered list, tracking its structure when `track`.
fn read_list<T>(
    cx: &mut LangCx<'_>,
    owner: &DynModel,
    list: u16,
    track: bool,
    read: impl FnOnce(&ModelList<DynRoot>) -> T,
) -> R<T> {
    if let Some(root) = open_value(&mut cx.rt.open_roots, owner) {
        let value = owner
            .locate(root)
            .and_then(|value| value.list(list))
            .ok_or(BAD)?;
        return Ok(read(value));
    }
    if !owner.ready(false) {
        return Err(BAD);
    }
    if track {
        return owner.read_list(list, read).ok_or(BAD);
    }
    owner
        .read(|root| owner.locate(root)?.list(list).map(read))
        .ok_or(BAD)
}

/// Note the slots of `item` and everything it owns as dropped.
pub(crate) fn note_dropped(item: &DynRoot, dropped: &mut Vec<ModelSlotId>) {
    item.for_each_host(&mut |host| {
        if let Some(host) = host.as_any().downcast_ref::<DynPublish>() {
            dropped.push(ModelSlotId(host.slot.get()));
        }
    });
}

/// Release the item slots the last operation dropped.
pub(super) fn release_dropped(cx: &mut LangCx<'_>) {
    let dropped = core::mem::take(&mut cx.rt.dropped_items);
    for &slot in &dropped {
        cx.rt.release_item_slot(slot);
    }
    cx.rt.dropped_items = dropped;
}

pub(super) fn put_result(o: &mut [Val], result: Result<Val, CollectionError>) -> R {
    match result {
        Ok(payload) => {
            put(o, 0, Val::u32(0))?;
            put(o, 1, payload)
        }
        Err(error) => {
            put(o, 0, Val::u32(1))?;
            put(o, 1, Val::enum_val(0, error as u32))
        }
    }
}

// ------------------------------------------------------------- new items

/// Schema of model `index` of `view`.
pub(crate) fn model_view<'a>(view: &ModuleView<'a>, index: u16) -> R<ModelView<'a>> {
    view.iter_models()
        .nth(usize::from(index))
        .flatten()
        .ok_or(BAD)
}

/// Slots model `index` needs for one item: its own and those of the
/// instances it owns.
pub(crate) fn slots_needed(view: &ModuleView<'_>, index: u16, depth: usize) -> R<usize> {
    if depth > mirui::core::model::DYN_MAX_DEPTH {
        return Err(BAD);
    }
    let model = model_view(view, index)?;
    let mut needed = 1;
    for entry in model.children() {
        if let (ModelChildKind::Model, child) = ModelSchema::child_kind(entry) {
            needed += slots_needed(view, child, depth + 1)?;
        }
    }
    Ok(needed)
}

/// Field slots model `index` takes in a new item's operands: its own fields
/// then those of each instance it owns, in schema order.
pub(super) fn field_slots(view: &ModuleView<'_>, index: u16, depth: usize) -> R<usize> {
    if depth > mirui::core::model::DYN_MAX_DEPTH {
        return Err(BAD);
    }
    let model = model_view(view, index)?;
    let mut slots = usize::from(model.field_count);
    for entry in model.children() {
        if let (ModelChildKind::Model, child) = ModelSchema::child_kind(entry) {
            slots += field_slots(view, child, depth + 1)?;
        }
    }
    Ok(slots)
}

/// A field value as an item stores it: a scratch string becomes a string
/// slot of the item; anything else is stored as it is.
pub(super) fn stored_value(cx: &mut LangCx<'_>, value: Val) -> R<Val> {
    if value.tag != ValTag::ScratchStr as u8 {
        return Ok(value);
    }
    let text = cx.text(value)?;
    let id = cx
        .rt
        .alloc_string_slot(cx.module, &text)
        .map_err(super::string_error)?;
    Ok(Val::string_slot(id))
}

/// Allocate the slots of a new item of model `index` of `view` and of the
/// instances it owns, with `fields` (its own values, then each owned
/// instance's, consumed from the front) or the schema defaults. Its
/// collections start empty. On failure the slots made so far stay allocated
/// in `made`.
pub(crate) fn alloc_item(
    rt: &mut VmRuntime,
    module: ModuleId,
    view: &ModuleView<'_>,
    index: u16,
    fields: &mut Option<&[Val]>,
    made: &mut Vec<ModelSlotId>,
) -> R<ModelSlotId> {
    let model = model_view(view, index)?;
    let name = view.get_str(model.name_str_idx).ok_or(BAD)?;
    let count = usize::from(model.field_count);
    let own = match fields {
        Some(values) => {
            let (own, rest) = values.split_at_checked(count).ok_or(BAD)?;
            *values = rest;
            Some(own)
        }
        None => None,
    };
    let mut initial = Vec::with_capacity(count);
    for i in 0..model.field_count {
        let field = model.get_field(i).ok_or(BAD)?;
        let fname = view.get_str(field.name_str_idx).ok_or(BAD)?;
        let value = own.map_or(field.default_val, |own| own[usize::from(i)]);
        initial.push((fname, value, field.flags));
    }
    let mut slot = DynamicModelSlot::new(module, name, &initial);
    slot.item = true;
    slot.model_idx = index;
    let id = rt.alloc_model_slot(slot);
    made.push(id);
    let mut children = Vec::with_capacity(usize::from(model.child_count));
    for entry in model.children() {
        children.push(match ModelSchema::child_kind(entry) {
            (ModelChildKind::Model, child) => {
                SlotChild::Model(alloc_item(rt, module, view, child, fields, made)?)
            }
            (ModelChildKind::List, _) => SlotChild::List,
            (ModelChildKind::Map, _) => SlotChild::Map,
            (ModelChildKind::Set, _) => SlotChild::Set,
        });
    }
    if let Some(slot) = rt.get_model_slot_mut(id) {
        slot.children = children;
    }
    Ok(id)
}

/// The native value of item `slot` and what it owns: its owned instances,
/// and in each collection the contents `seed` gives for it, in order.
pub(crate) fn item_node(
    rt: &VmRuntime,
    slot: ModelSlotId,
    seed: &CollectionSeed<'_>,
) -> Option<DynNode> {
    let instance = rt.get_model_slot(slot)?;
    let mut children = Vec::with_capacity(instance.children.len());
    for (j, child) in (0u16..).zip(&instance.children) {
        children.push(match *child {
            SlotChild::Model(child) => DynChildInit::Model(item_node(rt, child, seed)?),
            SlotChild::List => DynChildInit::List(
                (seed.list_items)(slot, j)
                    .into_iter()
                    .map(|item| item_node(rt, item, seed))
                    .collect::<Option<_>>()?,
            ),
            SlotChild::Map => DynChildInit::Map(
                (seed.map_entries)(slot, j)
                    .into_iter()
                    .map(|(key, item)| Some((key, item_node(rt, item, seed)?)))
                    .collect::<Option<_>>()?,
            ),
            SlotChild::Set => DynChildInit::Set((seed.set_keys)(slot, j)),
        });
    }
    Some(DynNode {
        host: instance.host(),
        children,
    })
}

/// Give item `slot` and what it owns their native nodes, now that `node`
/// is its place in its tree: its owned instances, and the items its lists
/// and maps hold.
pub(crate) fn assign_item(rt: &mut VmRuntime, slot: ModelSlotId, node: DynModel) {
    let children = rt
        .get_model_slot(slot)
        .map(|slot| slot.children.clone())
        .unwrap_or_default();
    let mut list_items = Vec::new();
    let mut map_items = Vec::new();
    let has_item_collections = children
        .iter()
        .any(|c| matches!(c, SlotChild::List | SlotChild::Map));
    if has_item_collections && node.ready(false) {
        node.read(|root| {
            let Some(value) = node.locate(root) else {
                return;
            };
            for (j, child) in (0u16..).zip(&children) {
                match child {
                    SlotChild::List => {
                        if let Some(list) = value.list(j) {
                            for (id, item) in list.entries() {
                                if let Some(item) = slot_of_value(item) {
                                    list_items.push((j, id, item));
                                }
                            }
                        }
                    }
                    SlotChild::Map => {
                        if let Some(map) = value.map(j) {
                            for (id, item) in map.entries() {
                                if let Some(item) = slot_of_value(item) {
                                    map_items.push((j, id, item));
                                }
                            }
                        }
                    }
                    SlotChild::Model(_) | SlotChild::Set => {}
                }
            }
        });
    }
    for (i, child) in (0u16..).zip(children) {
        if let SlotChild::Model(child) = child {
            assign_item(rt, child, node.child(i));
        }
    }
    for (j, id, item) in list_items {
        assign_item(rt, item, node.item(j, id));
    }
    for (j, id, item) in map_items {
        assign_item(rt, item, node.map_item(j, id));
    }
    if let Some(slot) = rt.get_model_slot_mut(slot) {
        slot.model = Some(Rc::new(node));
    }
}

/// `(owner, list, [index,] model, fields..)`: a new item of model `model`
/// with `fields` (its own, then each owned instance's) added at `index` or
/// at the end; `Ok(item)`, or the native list's error (and `Allocation`
/// when the runtime has no slot left for it). On an error the field values
/// stay the caller's, as the native list hands the item back.
fn add(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val], at_index: bool) -> R {
    let owner = owner(cx, at(a, 0)?)?;
    let list = list_index(a, 1)?;
    let (index, rest) = if at_index {
        (Some(usize_at(a, 2)?), a.get(3..).ok_or(BAD)?)
    } else {
        (None, a.get(2..).ok_or(BAD)?)
    };
    let model = u16::try_from(u32_at(rest, 0)?).map_err(|_| BAD)?;
    let fields = rest.get(1..).ok_or(BAD)?;
    if fields.len() != field_slots(&cx.view, model, 0)? {
        return Err(BAD);
    }
    if !cx
        .rt
        .can_alloc_item_slots(slots_needed(&cx.view, model, 0)?)
    {
        return put_result(o, Err(CollectionError::Allocation));
    }
    let given = fields;
    let mut values = Vec::with_capacity(fields.len());
    for &value in fields {
        values.push(stored_value(cx, value)?);
    }
    let mut made = Vec::new();
    let slot = match alloc_item(
        cx.rt,
        cx.module,
        &cx.view,
        model,
        &mut Some(&values),
        &mut made,
    ) {
        Ok(slot) => slot,
        Err(error) => {
            for slot in made {
                cx.rt.release_item_slot(slot);
            }
            return Err(error);
        }
    };
    let node = item_node(cx.rt, slot, &CollectionSeed::empty()).ok_or(BAD)?;
    let value = DynRoot::new(node);
    let added = match target(&mut cx.rt.open_roots, &owner, list)? {
        Target::Open(items) => match index {
            Some(index) => items.try_insert(index, value),
            None => items.try_push(value),
        },
        Target::Handle(items) => match index {
            Some(index) => items.try_insert(index, value),
            None => items.try_push(value),
        },
    };
    match added {
        Ok(id) => {
            cx.moved(given);
            assign_item(cx.rt, slot, owner.item(list, id));
            let handle = cx.rt.get_model_slot(slot).ok_or(BAD)?.handle(slot);
            put_result(o, Ok(handle))
        }
        Err((error, value)) => {
            let mut slots = Vec::new();
            note_dropped(&value, &mut slots);
            drop(value);
            for slot in slots {
                if let Some(slot) = cx.rt.get_model_slot_mut(slot) {
                    for field in &mut slot.fields {
                        if given.contains(&field.value) {
                            field.value = Val::UNIT;
                        }
                    }
                }
                cx.rt.release_item_slot(slot);
            }
            put_result(o, Err(error))
        }
    }
}

/// `(owner, list, model, fields..) -> Result<item, CollectionError>`.
pub(super) fn try_push(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    add(cx, a, o, false)
}

/// `(owner, list, index, model, fields..) -> Result<item, CollectionError>`.
pub(super) fn try_insert(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    add(cx, a, o, true)
}

// ------------------------------------------------------- structural edits

/// Note the item slots `items` holds before an operation that may drop
/// them all.
pub(crate) fn note_all(items: &ModelList<DynRoot>, dropped: &mut Vec<ModelSlotId>) {
    for item in items.iter() {
        note_dropped(item, dropped);
    }
}

/// `(owner, list, item) -> Result<bool, CollectionError>`: whether the item
/// was there and is removed. An item of another list, or one already
/// removed, is not there.
pub(super) fn remove(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner = owner(cx, at(a, 0)?)?;
    let list = list_index(a, 1)?;
    let id = item_id(cx, &owner, list, at(a, 2)?);
    let rt = &mut *cx.rt;
    let dropped = &mut rt.dropped_items;
    dropped.clear();
    let removed = match target(&mut rt.open_roots, &owner, list)? {
        Target::Open(items) => Ok(id.and_then(|id| items.remove(id))),
        Target::Handle(items) => match id {
            Some(id) => items.remove(id),
            // An identity no list holds: the handle still checks that the
            // list can be edited, then finds nothing.
            None => items.reserve(0).map(|()| None),
        },
    };
    if let Ok(Some(item)) = &removed {
        note_dropped(item, dropped);
    }
    let removed = removed.map(|item| Val::bool(item.is_some()));
    release_dropped(cx);
    put_result(o, removed)
}

/// `(owner, list) -> Result<(), CollectionError>`.
pub(super) fn clear(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner = owner(cx, at(a, 0)?)?;
    let list = list_index(a, 1)?;
    let rt = &mut *cx.rt;
    let dropped = &mut rt.dropped_items;
    dropped.clear();
    let cleared = match target(&mut rt.open_roots, &owner, list)? {
        Target::Open(items) => {
            note_all(items, dropped);
            items.clear();
            Ok(())
        }
        Target::Handle(items) => {
            owner.read(|root| {
                if let Some(items) = owner.locate(root).and_then(|value| value.list(list)) {
                    note_all(items, dropped);
                }
            });
            let cleared = items.clear();
            if cleared.is_err() {
                dropped.clear();
            }
            cleared
        }
    };
    release_dropped(cx);
    put_result(o, cleared.map(|()| Val::UNIT))
}

/// `(owner, list, keep: Vec<bool>) -> Result<(), CollectionError>`: keeps
/// the items whose entry of `keep`, in list order, is true. The caller
/// evaluated the predicate once per item in order, as native `retain`
/// calls it, which visits the items in the same order.
pub(super) fn retain(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner = owner(cx, at(a, 0)?)?;
    let list = list_index(a, 1)?;
    let keep = cx.vec(at(a, 2)?)?;
    let len = read_list(cx, &owner, list, false, ModelList::len)?;
    let rt = &mut *cx.rt;
    let mask = rt.heap.elements(cx.module, keep).ok_or(BAD)?;
    if mask.len() != len {
        return Err(BAD);
    }
    let dropped = &mut rt.dropped_items;
    dropped.clear();
    let mut next = 0;
    let mut keep = |item: &DynOwned| {
        let kept = mask.get(next).is_some_and(|keep| keep.data != 0);
        next += 1;
        if !kept {
            note_dropped(item, dropped);
        }
        kept
    };
    let retained = match target(&mut rt.open_roots, &owner, list)? {
        Target::Open(items) => {
            items.retain(&mut keep);
            Ok(())
        }
        Target::Handle(items) => items.retain(&mut keep),
    };
    release_dropped(cx);
    put_result(o, retained.map(|()| Val::UNIT))
}

/// Run a structural operation that drops no item.
fn edit(
    cx: &mut LangCx<'_>,
    a: &[Val],
    o: &mut [Val],
    run: impl FnOnce(Target<'_>) -> Result<(), CollectionError>,
) -> R {
    let owner = owner(cx, at(a, 0)?)?;
    let list = list_index(a, 1)?;
    let done = run(target(&mut cx.rt.open_roots, &owner, list)?);
    put_result(o, done.map(|()| Val::UNIT))
}

/// `(owner, list, a, b) -> Result<(), CollectionError>`.
pub(super) fn swap(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let (x, y) = (usize_at(a, 2)?, usize_at(a, 3)?);
    edit(cx, a, o, |target| match target {
        Target::Open(items) => items.swap(x, y),
        Target::Handle(items) => items.swap(x, y),
    })
}

/// `(owner, list, item, index) -> Result<(), CollectionError>`; an item
/// not in the list is `Missing`.
pub(super) fn move_to(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner = owner(cx, at(a, 0)?)?;
    let list = list_index(a, 1)?;
    let id = item_id(cx, &owner, list, at(a, 2)?);
    let index = usize_at(a, 3)?;
    edit(cx, a, o, |target| match (target, id) {
        (Target::Open(items), Some(id)) => items.move_to(id, index),
        (Target::Handle(items), Some(id)) => items.move_to(id, index),
        (Target::Open(_), None) => Err(CollectionError::Missing),
        // As `remove`: the handle checks the list, then finds nothing.
        (Target::Handle(items), None) => items.reserve(0).and(Err(CollectionError::Missing)),
    })
}

/// `(owner, list, amount) -> Result<(), CollectionError>`.
pub(super) fn rotate_left(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let amount = usize_at(a, 2)?;
    edit(cx, a, o, |target| match target {
        Target::Open(items) => items.rotate_left(amount),
        Target::Handle(items) => items.rotate_left(amount),
    })
}

/// `(owner, list, additional) -> Result<(), CollectionError>`.
pub(super) fn reserve(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let additional = usize_at(a, 2)?;
    edit(cx, a, o, |target| match target {
        Target::Open(items) => items.reserve(additional),
        Target::Handle(items) => items.reserve(additional),
    })
}

// ------------------------------------------------------------------ reads

/// `(instance, index) -> instance`: the instance `instance` owns at child
/// `index` of its schema, for a declaration's instance or an item alike.
pub(super) fn child(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let slot = slot_of_handle(cx.rt, cx.module, at(a, 0)?).ok_or(BAD)?;
    let index = u16::try_from(u32_at(a, 1)?).map_err(|_| BAD)?;
    let instance = cx.rt.get_model_slot(slot).ok_or(BAD)?;
    let child = if instance.item {
        match instance.children.get(usize::from(index)).copied() {
            Some(SlotChild::Model(child)) => Some(child),
            _ => None,
        }
    } else {
        let models = cx.rt.module_model_slots(cx.module).ok_or(BAD)?;
        let model = models.iter().position(|&m| m == slot).ok_or(BAD)?;
        let model = u16::try_from(model).map_err(|_| BAD)?;
        match model_view(&cx.view, model)?
            .get_child(index)
            .map(ModelSchema::child_kind)
        {
            Some((ModelChildKind::Model, child)) => models.get(usize::from(child)).copied(),
            _ => None,
        }
    };
    let child = child.ok_or(BAD)?;
    put(o, 0, cx.rt.get_model_slot(child).ok_or(BAD)?.handle(child))
}

/// `(owner, list) -> usize`.
pub(super) fn len(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner = owner(cx, at(a, 0)?)?;
    let list = list_index(a, 1)?;
    let len = read_list(cx, &owner, list, true, ModelList::len)?;
    super::put_usize(o, 0, len)
}

/// Put `value` in a native handle the calling module holds, as a native
/// call that returns it does.
pub(super) fn put_native(cx: &mut LangCx<'_>, value: Rc<dyn core::any::Any>) -> R<Val> {
    use crate::native::NativeHandles;
    let handles = &mut cx.rt.native_handles;
    let call = handles.begin_call(cx.module);
    let handle = handles.put(value);
    if let Ok(handle) = handle {
        handles.end_call(call, &[handle], true);
        if cx.scoped && handles.created_in_call(call, handle) {
            cx.rt
                .string_scope
                .push(crate::handles::HANDLE_SCOPE_BIT | handle.data);
        }
    }
    cx.rt.native_handles.finish_call(call);
    handle.map_err(TrapCode::Native)
}

/// The `ModelItemId` the native handle `value` of the calling module holds.
pub(super) fn item_id_at(cx: &mut LangCx<'_>, value: Val) -> R<mirui::core::model::ModelItemId> {
    use crate::native::NativeHandles;
    let handles = &mut cx.rt.native_handles;
    let call = handles.begin_call(cx.module);
    let id = handles
        .get(value)
        .map_err(TrapCode::Native)
        .and_then(|value| {
            value
                .downcast_ref::<mirui::core::model::ModelItemId>()
                .copied()
                .ok_or(BAD)
        });
    handles.finish_call(call);
    id
}

/// `(owner, list) -> ListItems`: the rows of a `LazyList` over the list,
/// read from the native list as a native list handle's rows are.
pub(super) fn items(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner = owner(cx, at(a, 0)?)?;
    let list = list_index(a, 1)?;
    let handle = owner.list(list).ok_or(BAD)?;
    let items = mirui::ui::widgets::lazy_list::ListItems::from(handle);
    let value = put_native(cx, Rc::new(items))?;
    put(o, 0, value)
}

/// `(owner, list, id) -> Option<item>`: the item with the stable `id`.
pub(super) fn get_by_id(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner = owner(cx, at(a, 0)?)?;
    let list = list_index(a, 1)?;
    let id = item_id_at(cx, at(a, 2)?)?;
    let slot = read_list(cx, &owner, list, true, |items| {
        items.get_by_id(id).map(|item| slot_of_value(item))
    })?;
    match slot {
        None => super::put_option(o, None),
        Some(slot) => {
            let slot = slot.ok_or(BAD)?;
            let handle = cx.rt.get_model_slot(slot).ok_or(BAD)?.handle(slot);
            super::put_option(o, Some(&[handle]))
        }
    }
}

/// `(owner, list, item) -> Option<ModelItemId>`: the stable identity of
/// `item` in the list; none for an item of another list or a removed one.
pub(super) fn id_of(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner = owner(cx, at(a, 0)?)?;
    let list = list_index(a, 1)?;
    match item_id(cx, &owner, list, at(a, 2)?) {
        None => super::put_option(o, None),
        Some(id) => {
            let value = put_native(cx, Rc::new(id))?;
            super::put_option(o, Some(&[value]))
        }
    }
}

/// `(owner, list, index) -> Option<item>`.
pub(super) fn get(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner = owner(cx, at(a, 0)?)?;
    let list = list_index(a, 1)?;
    let index = usize_at(a, 2)?;
    let slot = read_list(cx, &owner, list, true, |items| {
        items.get(index).map(|item| slot_of_value(item))
    })?;
    match slot {
        None => super::put_option(o, None),
        Some(slot) => {
            let slot = slot.ok_or(BAD)?;
            let handle = cx.rt.get_model_slot(slot).ok_or(BAD)?.handle(slot);
            super::put_option(o, Some(&[handle]))
        }
    }
}
