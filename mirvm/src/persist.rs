//! Model persistence of dynamic modules: the same storage keys, archive
//! records, save candidates and restore rules as generated Models.
//!
//! A module lists its persistent Models with their persisted fields and type
//! codes ([`persist_ty`]). Each root with a key registers with the app's
//! persistence registry after its initialiser ran, restoring a stored record
//! first; an owned child is saved inside its owner's record, and an owned
//! list as the sequence of its items' records, as `ModelList` saves. A
//! record is
//! prepared completely, allocating its strings and vectors, before any field
//! changes; a missing field keeps its value and an incompatible one is
//! reported and kept, as for generated Models.

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::rc::{Rc, Weak};
use alloc::string::String;
use alloc::vec::Vec;

use mirui::core::model::Candidate;
use mirui::core::persistence::archive::{self, Value, Writer};
use mirui::core::persistence::{DynamicModel, PersistenceError, register_dynamic_model};
use mirui::ecs::World;

use crate::format::{ModelPersistSchema, ModelPersistView, ModuleView, PersistForm, persist_ty};
use crate::lang::model_list::CollectionSeed;
use crate::model::{DynamicModelSlot, ModelSlotId, SlotChild};
use crate::runtime::{ModuleId, VmRuntime};
use crate::val::{Val, ValTag};

type Result<T> = core::result::Result<T, PersistenceError>;

/// Archive tags of the compound types, as `mirui` writes them.
const RECORD: u8 = 32;
const MAP: u8 = 36;
const SET: u8 = 37;

/// The storage key of a persistent root instance. Its save candidate is
/// held by the instance's native root, whose updates mark it.
#[derive(Clone)]
pub(crate) struct SlotPersistence {
    key: String,
}

/// One registered root, as the persistence registry sees it.
struct VmModel {
    module: ModuleId,
    slot: ModelSlotId,
    candidate: Weak<Candidate>,
}

impl DynamicModel for VmModel {
    fn candidate(&self) -> Option<Rc<Candidate>> {
        self.candidate.upgrade()
    }

    fn encode(&self, world: &World, output: &mut Vec<u8>) -> Result<()> {
        let rt = world
            .resource::<VmRuntime>()
            .ok_or(PersistenceError::ModelBusy)?;
        rt.encode_root(self.module, self.slot, output)
    }
}

fn entry_of<'a>(view: &ModuleView<'a>, model: u16) -> Option<ModelPersistView<'a>> {
    view.iter_model_persist()
        .flatten()
        .find(|entry| entry.model == model)
}

/// The archive schema of `model`'s record.
fn record_schema(view: &ModuleView<'_>, model: u16, depth: usize) -> Result<Vec<u8>> {
    if depth > persist_ty::MAX_DEPTH {
        return Err(PersistenceError::Encoding);
    }
    let entry = entry_of(view, model).ok_or(PersistenceError::Encoding)?;
    let mut out = alloc::vec![RECORD];
    out.extend_from_slice(&u32::from(entry.field_count).to_le_bytes());
    for field in entry.fields().flatten() {
        let name = view.get_str(field.name_str_idx).unwrap_or("");
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        sized(&mut out, &field_schema(view, field.ty, depth)?);
    }
    Ok(out)
}

/// The archive schema of a field of type code `ty`.
fn field_schema(view: &ModuleView<'_>, ty: &[u8], depth: usize) -> Result<Vec<u8>> {
    if ty[0] == persist_ty::RECORD {
        return record_schema(view, u16::from_le_bytes([ty[1], ty[2]]), depth + 1);
    }
    if ty[0] == persist_ty::MODEL_LIST {
        let item = record_schema(view, u16::from_le_bytes([ty[1], ty[2]]), depth + 1)?;
        let mut out = alloc::vec![persist_ty::SEQUENCE];
        sized(&mut out, &item);
        return Ok(out);
    }
    if ty[0] == persist_ty::MODEL_MAP {
        let item = record_schema(view, u16::from_le_bytes([ty[1], ty[2]]), depth + 1)?;
        let mut key = Vec::new();
        type_schema(&ty[3..4], &mut key);
        let mut out = alloc::vec![MAP];
        sized(&mut out, &key);
        sized(&mut out, &item);
        return Ok(out);
    }
    if ty[0] == persist_ty::MODEL_SET {
        let mut key = Vec::new();
        type_schema(&ty[1..2], &mut key);
        let mut out = alloc::vec![SET];
        sized(&mut out, &key);
        return Ok(out);
    }
    let mut out = Vec::new();
    type_schema(ty, &mut out);
    Ok(out)
}

/// Archive schema of a verified non-record type code; returns its length.
fn type_schema(ty: &[u8], out: &mut Vec<u8>) -> usize {
    let mut item = Vec::new();
    match ty[0] {
        persist_ty::OPTION | persist_ty::SEQUENCE => {
            let len = type_schema(&ty[1..], &mut item);
            out.push(ty[0]);
            sized(out, &item);
            1 + len
        }
        persist_ty::ARRAY => {
            let len = type_schema(&ty[5..], &mut item);
            out.extend_from_slice(&ty[..5]);
            sized(out, &item);
            5 + len
        }
        scalar => {
            out.push(scalar);
            1
        }
    }
}

fn sized(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}

/// Slots `ty` takes in slot layout (verified code).
fn slots(ty: &[u8]) -> usize {
    persist_ty::slots(ty).map_or(0, |(slots, _)| slots as usize)
}

/// Whether values of `ty` own strings or vectors.
fn owns_heap(ty: &[u8]) -> bool {
    match ty[0] {
        persist_ty::STRING | persist_ty::SEQUENCE => true,
        persist_ty::OPTION => owns_heap(&ty[1..]),
        persist_ty::ARRAY => owns_heap(&ty[5..]),
        _ => false,
    }
}

fn word(val: Val) -> Result<u32> {
    matches!(
        val.tag_enum(),
        Some(ValTag::U32 | ValTag::I32 | ValTag::Word | ValTag::Bool)
    )
    .then_some(val.data)
    .ok_or(PersistenceError::Encoding)
}

fn encode_encoded_key(writer: &mut Writer<'_>, key_tag: u8, bytes: &[u8]) -> Result<()> {
    let err = PersistenceError::Encoding;
    match key_tag {
        persist_ty::BOOL => {
            if bytes.len() != 1 || bytes[0] > 1 {
                return Err(err);
            }
            writer.bytes(bytes)
        }
        persist_ty::U8 => {
            if bytes.len() != 1 {
                return Err(err);
            }
            writer.bytes(bytes)
        }
        persist_ty::U16 => {
            let raw: [u8; 2] = bytes.try_into().map_err(|_| err)?;
            writer.bytes(&u16::from_be_bytes(raw).to_le_bytes())
        }
        persist_ty::U32 | persist_ty::CHAR => {
            let raw: [u8; 4] = bytes.try_into().map_err(|_| err)?;
            let v = u32::from_be_bytes(raw);
            if key_tag == persist_ty::CHAR && char::from_u32(v).is_none() {
                return Err(err);
            }
            writer.bytes(&v.to_le_bytes())
        }
        persist_ty::USIZE => {
            let raw: [u8; 4] = bytes.try_into().map_err(|_| err)?;
            writer.bytes(&u64::from(u32::from_be_bytes(raw)).to_le_bytes())
        }
        persist_ty::U64 => {
            let raw: [u8; 8] = bytes.try_into().map_err(|_| err)?;
            writer.bytes(&u64::from_be_bytes(raw).to_le_bytes())
        }
        persist_ty::I8 => {
            if bytes.len() != 1 {
                return Err(err);
            }
            writer.bytes(&[bytes[0] ^ 0x80])
        }
        persist_ty::I16 => {
            let raw: [u8; 2] = bytes.try_into().map_err(|_| err)?;
            writer.bytes(&(u16::from_be_bytes(raw) ^ 0x8000).to_le_bytes())
        }
        persist_ty::I32 => {
            let raw: [u8; 4] = bytes.try_into().map_err(|_| err)?;
            writer.bytes(&(u32::from_be_bytes(raw) ^ 0x8000_0000).to_le_bytes())
        }
        persist_ty::ISIZE => {
            let raw: [u8; 4] = bytes.try_into().map_err(|_| err)?;
            let v = (u32::from_be_bytes(raw) ^ 0x8000_0000) as i32;
            writer.bytes(&i64::from(v).to_le_bytes())
        }
        persist_ty::I64 => {
            let raw: [u8; 8] = bytes.try_into().map_err(|_| err)?;
            writer.bytes(&(u64::from_be_bytes(raw) ^ 0x8000_0000_0000_0000).to_le_bytes())
        }
        persist_ty::STRING => {
            core::str::from_utf8(bytes).map_err(|_| err)?;
            writer.bytes(bytes)
        }
        _ => Err(err),
    }
}

fn decode_encoded_key(key_tag: u8, value: Value<'_>) -> Result<Vec<u8>> {
    let invalid = PersistenceError::InvalidArchive;
    let bytes = value.bytes();
    match key_tag {
        persist_ty::BOOL => {
            if bytes.len() != 1 || bytes[0] > 1 {
                return Err(invalid);
            }
            Ok(bytes.to_vec())
        }
        persist_ty::U8 => {
            if bytes.len() != 1 {
                return Err(invalid);
            }
            Ok(bytes.to_vec())
        }
        persist_ty::U16 => {
            let raw: [u8; 2] = bytes.try_into().map_err(|_| invalid)?;
            Ok(u16::from_le_bytes(raw).to_be_bytes().to_vec())
        }
        persist_ty::U32 | persist_ty::CHAR => {
            let raw: [u8; 4] = bytes.try_into().map_err(|_| invalid)?;
            let v = u32::from_le_bytes(raw);
            if key_tag == persist_ty::CHAR && char::from_u32(v).is_none() {
                return Err(invalid);
            }
            Ok(v.to_be_bytes().to_vec())
        }
        persist_ty::USIZE => {
            let raw: [u8; 8] = bytes.try_into().map_err(|_| invalid)?;
            let v = u32::try_from(u64::from_le_bytes(raw)).map_err(|_| invalid)?;
            Ok(v.to_be_bytes().to_vec())
        }
        persist_ty::U64 => {
            let raw: [u8; 8] = bytes.try_into().map_err(|_| invalid)?;
            Ok(u64::from_le_bytes(raw).to_be_bytes().to_vec())
        }
        persist_ty::I8 => {
            if bytes.len() != 1 {
                return Err(invalid);
            }
            Ok(alloc::vec![bytes[0] ^ 0x80])
        }
        persist_ty::I16 => {
            let raw: [u8; 2] = bytes.try_into().map_err(|_| invalid)?;
            Ok((u16::from_le_bytes(raw) ^ 0x8000).to_be_bytes().to_vec())
        }
        persist_ty::I32 => {
            let raw: [u8; 4] = bytes.try_into().map_err(|_| invalid)?;
            Ok((u32::from_le_bytes(raw) ^ 0x8000_0000)
                .to_be_bytes()
                .to_vec())
        }
        persist_ty::ISIZE => {
            let raw: [u8; 8] = bytes.try_into().map_err(|_| invalid)?;
            let v = i32::try_from(i64::from_le_bytes(raw)).map_err(|_| invalid)?;
            Ok(((v as u32) ^ 0x8000_0000).to_be_bytes().to_vec())
        }
        persist_ty::I64 => {
            let raw: [u8; 8] = bytes.try_into().map_err(|_| invalid)?;
            Ok((u64::from_le_bytes(raw) ^ 0x8000_0000_0000_0000)
                .to_be_bytes()
                .to_vec())
        }
        persist_ty::STRING => {
            core::str::from_utf8(bytes).map_err(|_| invalid)?;
            Ok(bytes.to_vec())
        }
        _ => Err(invalid),
    }
}

/// Reads the live values of one module for encoding.
struct Encoder<'a> {
    rt: &'a VmRuntime,
    module: ModuleId,
    view: ModuleView<'a>,
    slots: &'a [ModelSlotId],
}

impl Encoder<'_> {
    /// Encode the record of instance `instance` of `model`.
    fn record(
        &self,
        writer: &mut Writer<'_>,
        model: u16,
        instance: ModelSlotId,
        depth: usize,
    ) -> Result<()> {
        if depth > persist_ty::MAX_DEPTH {
            return Err(PersistenceError::Encoding);
        }
        let entry = entry_of(&self.view, model).ok_or(PersistenceError::Encoding)?;
        let slot = self
            .rt
            .get_model_slot(instance)
            .ok_or(PersistenceError::ModelBusy)?;
        for field in entry.fields().flatten() {
            writer.sized(|writer| {
                if field.ty[0] == persist_ty::RECORD {
                    let child = u16::from_le_bytes([field.ty[1], field.ty[2]]);
                    let child_slot =
                        child_slot(self.rt, &self.view, self.slots, model, instance, child)
                            .ok_or(PersistenceError::Encoding)?;
                    return self.record(writer, child, child_slot, depth + 1);
                }
                if field.ty[0] == persist_ty::MODEL_LIST {
                    let item = u16::from_le_bytes([field.ty[1], field.ty[2]]);
                    let items = self.rt.list_items(instance, field.slot)?;
                    writer.count(items.len())?;
                    for item_slot in items {
                        writer.sized(|writer| self.record(writer, item, item_slot, depth + 1))?;
                    }
                    return Ok(());
                }
                if field.ty[0] == persist_ty::MODEL_MAP {
                    let item = u16::from_le_bytes([field.ty[1], field.ty[2]]);
                    let key_tag = field.ty[3];
                    let entries = self.rt.map_entries(instance, field.slot)?;
                    writer.count(entries.len())?;
                    for (key_bytes, item_slot) in entries {
                        writer.sized(|writer| encode_encoded_key(writer, key_tag, &key_bytes))?;
                        writer.sized(|writer| self.record(writer, item, item_slot, depth + 1))?;
                    }
                    return Ok(());
                }
                if field.ty[0] == persist_ty::MODEL_SET {
                    let key_tag = field.ty[1];
                    let keys = self.rt.set_keys(instance, field.slot)?;
                    writer.count(keys.len())?;
                    for key_bytes in keys {
                        writer.sized(|writer| encode_encoded_key(writer, key_tag, &key_bytes))?;
                    }
                    return Ok(());
                }
                let values: Vec<Val> = slot
                    .fields
                    .iter()
                    .skip(usize::from(field.slot))
                    .map(|field| field.value)
                    .collect();
                if field.form == PersistForm::Value && field.ty[0] == persist_ty::OPTION {
                    let value = *values.first().ok_or(PersistenceError::Encoding)?;
                    if value.is_none() {
                        return writer.bytes(&[0]);
                    }
                    writer.bytes(&[1])?;
                    return self.value(writer, &field.ty[1..], &[value]);
                }
                self.value(writer, field.ty, &values)
            })?;
        }
        Ok(())
    }

    /// Encode the value of type `ty` held in slot layout at the start of
    /// `values`.
    fn value(&self, writer: &mut Writer<'_>, ty: &[u8], values: &[Val]) -> Result<()> {
        let at = |index: usize| values.get(index).copied().ok_or(PersistenceError::Encoding);
        let int =
            |ok: bool, bytes: &[u8]| ok.then(|| bytes.to_vec()).ok_or(PersistenceError::Encoding);
        let bytes = match ty[0] {
            0 => Vec::new(),
            persist_ty::BOOL => alloc::vec![u8::from(
                at(0)?.as_bool().map_err(|_| PersistenceError::Encoding)?
            )],
            persist_ty::U8 => {
                let bits = word(at(0)?)?;
                int(bits <= 0xFF, &[bits as u8])?
            }
            persist_ty::U16 => {
                let bits = word(at(0)?)?;
                int(bits <= 0xFFFF, &(bits as u16).to_le_bytes())?
            }
            persist_ty::U32 | persist_ty::F32 => word_or_f32(at(0)?)?.to_le_bytes().to_vec(),
            persist_ty::USIZE => u64::from(word(at(0)?)?).to_le_bytes().to_vec(),
            persist_ty::I8 => {
                let value = word(at(0)?)? as i32;
                int(i8::try_from(value).is_ok(), &[value as u8])?
            }
            persist_ty::I16 => {
                let value = word(at(0)?)? as i32;
                int(i16::try_from(value).is_ok(), &(value as i16).to_le_bytes())?
            }
            persist_ty::I32 => word(at(0)?)?.to_le_bytes().to_vec(),
            persist_ty::ISIZE => i64::from(word(at(0)?)? as i32).to_le_bytes().to_vec(),
            persist_ty::U64 | persist_ty::I64 | persist_ty::F64 => {
                let bits = u64::from(word(at(0)?)?) | (u64::from(word(at(1)?)?) << 32);
                bits.to_le_bytes().to_vec()
            }
            persist_ty::CHAR => {
                let bits = word(at(0)?)?;
                char::from_u32(bits).ok_or(PersistenceError::Encoding)?;
                bits.to_le_bytes().to_vec()
            }
            persist_ty::STRING => {
                let text = crate::exec::resolve_str_val(
                    self.module,
                    at(0)?,
                    self.view,
                    &self.rt.scratch,
                    &self.rt.string_slots,
                )
                .map_err(|_| PersistenceError::Encoding)?;
                return writer.bytes(text.as_bytes());
            }
            persist_ty::OPTION => {
                return match word(at(0)?)? {
                    0 => writer.bytes(&[0]),
                    1 => {
                        writer.bytes(&[1])?;
                        self.value(writer, &ty[1..], values.get(1..).unwrap_or(&[]))
                    }
                    _ => Err(PersistenceError::Encoding),
                };
            }
            persist_ty::ARRAY => {
                let count = u32::from_le_bytes([ty[1], ty[2], ty[3], ty[4]]) as usize;
                let item = &ty[5..];
                let width = slots(item);
                for index in 0..count {
                    let rest = values
                        .get(index * width..)
                        .ok_or(PersistenceError::Encoding)?;
                    writer.sized(|writer| self.value(writer, item, rest))?;
                }
                return Ok(());
            }
            persist_ty::SEQUENCE => {
                let item = &ty[1..];
                let width = slots(item);
                let handle = at(0)?;
                let (len, _, _) = self
                    .rt
                    .heap
                    .shape(self.module, handle)
                    .map_err(|_| PersistenceError::Encoding)?;
                let data = self
                    .rt
                    .heap
                    .elements(self.module, handle)
                    .ok_or(PersistenceError::Encoding)?;
                writer.count(len as usize)?;
                for index in 0..len as usize {
                    let rest = data
                        .get(index * width..)
                        .ok_or(PersistenceError::Encoding)?;
                    writer.sized(|writer| self.value(writer, item, rest))?;
                }
                return Ok(());
            }
            _ => return Err(PersistenceError::Encoding),
        };
        writer.bytes(&bytes)
    }
}

fn word_or_f32(val: Val) -> Result<u32> {
    if val.tag == ValTag::F32 as u8 {
        Ok(val.data)
    } else {
        word(val)
    }
}

/// Field values prepared from a record, waiting to replace the live ones.
struct Prepared {
    slot: ModelSlotId,
    first: u16,
    values: Vec<Val>,
}

/// The items prepared for one owned list, waiting to replace its items.
struct PreparedList {
    owner: ModelSlotId,
    list: u16,
    items: Vec<ModelSlotId>,
}

/// The entries prepared for one owned map, waiting to replace its entries.
struct PreparedMap {
    owner: ModelSlotId,
    map: u16,
    entries: Vec<(Vec<u8>, ModelSlotId)>,
}

/// The keys prepared for one owned set, waiting to replace its membership.
struct PreparedSet {
    owner: ModelSlotId,
    set: u16,
    keys: Vec<Vec<u8>>,
}

/// What restoring one record prepares before anything changes.
#[derive(Default)]
struct Restore {
    fields: Vec<Prepared>,
    lists: Vec<PreparedList>,
    maps: Vec<PreparedMap>,
    sets: Vec<PreparedSet>,
    /// Item slots made for the restored lists and maps.
    made: Vec<ModelSlotId>,
}

/// The slot of the instance `instance` (of `model`) owns as `child`: its
/// own, for an item, else the declaration's.
fn child_slot(
    rt: &VmRuntime,
    view: &ModuleView<'_>,
    slots: &[ModelSlotId],
    model: u16,
    instance: ModelSlotId,
    child: u16,
) -> Option<ModelSlotId> {
    let slot = rt.get_model_slot(instance)?;
    if !slot.item {
        return slots.get(usize::from(child)).copied();
    }
    let position = view
        .iter_models()
        .nth(usize::from(model))
        .flatten()?
        .children()
        .position(|entry| entry == child)?;
    match slot.children.get(position).copied()? {
        SlotChild::Model(child_slot) => Some(child_slot),
        SlotChild::List | SlotChild::Map | SlotChild::Set => None,
    }
}

impl VmRuntime {
    /// The item slots of `instance`'s owned list `list`, in order.
    fn list_items(&self, instance: ModelSlotId, list: u16) -> Result<Vec<ModelSlotId>> {
        let model = self
            .get_model_slot(instance)
            .and_then(|slot| slot.model.as_ref())
            .ok_or(PersistenceError::Encoding)?;
        if !model.ready(false) {
            return Err(PersistenceError::ModelBusy);
        }
        crate::lang::model_list::list_items(self, instance, list).ok_or(PersistenceError::Encoding)
    }

    /// The `(encoded_key, item_slot)` entries of `instance`'s owned map `map`, in key order.
    fn map_entries(&self, instance: ModelSlotId, map: u16) -> Result<Vec<(Vec<u8>, ModelSlotId)>> {
        let model = self
            .get_model_slot(instance)
            .and_then(|slot| slot.model.as_ref())
            .ok_or(PersistenceError::Encoding)?;
        if !model.ready(false) {
            return Err(PersistenceError::ModelBusy);
        }
        crate::lang::model_collection::map_entries_of(self, instance, map)
            .ok_or(PersistenceError::Encoding)
    }

    /// The encoded keys of `instance`'s owned set `set`, in key order.
    fn set_keys(&self, instance: ModelSlotId, set: u16) -> Result<Vec<Vec<u8>>> {
        let model = self
            .get_model_slot(instance)
            .and_then(|slot| slot.model.as_ref())
            .ok_or(PersistenceError::Encoding)?;
        if !model.ready(false) {
            return Err(PersistenceError::ModelBusy);
        }
        crate::lang::model_collection::set_keys_of(self, instance, set)
            .ok_or(PersistenceError::Encoding)
    }

    fn module_parts(
        &self,
        module: ModuleId,
    ) -> Option<(crate::resources::Module, Vec<ModelSlotId>)> {
        let loaded = self.get_module(module)?;
        Some((loaded.module.clone(), loaded.model_slots.clone()))
    }

    fn encode_root(&self, module: ModuleId, slot: ModelSlotId, output: &mut Vec<u8>) -> Result<()> {
        let (bytes, slots) = self
            .module_parts(module)
            .ok_or(PersistenceError::Unregistered)?;
        let view = bytes.view().ok_or(PersistenceError::Unregistered)?;
        let model = slots
            .iter()
            .position(|&s| s == slot)
            .ok_or(PersistenceError::Unregistered)? as u16;
        let schema = record_schema(&view, model, 0)?;
        let encoder = Encoder {
            rt: self,
            module,
            view,
            slots: &slots,
        };
        archive::encode_with_schema(&schema, output, |writer| {
            encoder.record(writer, model, slot, 0)
        })
    }

    /// Register the persistent roots of `module` that are not registered
    /// under the same key yet, restoring their stored records; a root that
    /// lost its key or its persistence ends its registration.
    pub(crate) fn sync_persistence(&mut self, world: &mut World, module: ModuleId) {
        let Some((bytes, slots)) = self.module_parts(module) else {
            return;
        };
        let Some(view) = bytes.view() else {
            return;
        };
        // Every persistent root gives up its candidate; the roots kept below
        // take theirs back. Its owned instances' updates are its own, so
        // they mark it too.
        let mut live: Vec<(ModelSlotId, String, Rc<Candidate>)> = Vec::new();
        for &slot in &slots {
            let Some(instance) = self.get_model_slot_mut(slot) else {
                continue;
            };
            let Some(SlotPersistence { key }) = instance.persistence.take() else {
                continue;
            };
            if let Some(candidate) = instance
                .model
                .as_ref()
                .and_then(|model| model.set_candidate(None))
            {
                live.push((slot, key, candidate));
            }
        }
        let mut new = Vec::new();
        for entry in view.iter_model_persist().flatten() {
            if !entry.root || entry.key_str_idx == ModelPersistSchema::NO_KEY {
                continue;
            }
            let Some(&slot) = slots.get(usize::from(entry.model)) else {
                continue;
            };
            let key = view.get_str(entry.key_str_idx).unwrap_or("");
            if let Some(index) = live.iter().position(|(s, k, _)| *s == slot && k == key) {
                let (_, key, candidate) = live.swap_remove(index);
                mirui::core::model::PersistenceState::changed(&*candidate);
                if let Some(instance) = self.get_model_slot_mut(slot) {
                    attach(instance, &candidate);
                    instance.persistence = Some(SlotPersistence { key });
                }
            } else if entry.field_count == 0 {
                mirui::warn!(
                    target: "mirui::persistence",
                    "model persistence registration failed: {}",
                    PersistenceError::MissingCodec
                );
            } else {
                let candidate = Rc::new(Candidate::default());
                if let Some(instance) = self.get_model_slot_mut(slot) {
                    attach(instance, &candidate);
                    instance.persistence = Some(SlotPersistence {
                        key: String::from(key),
                    });
                }
                new.push((entry.model, slot, String::from(key), candidate));
            }
        }
        // Registrations not kept end with their candidates.
        drop(live);
        for (model, slot, key, candidate) in new {
            let registered = Box::new(VmModel {
                module,
                slot,
                candidate: Rc::downgrade(&candidate),
            });
            // Failures are logged by the registry; the Model keeps its values.
            let _ = register_dynamic_model(world, Cow::Owned(key), registered, &mut |stored| {
                self.restore_record(module, model, stored)
            });
        }
    }

    /// Restore `model` from a stored record: prepare every field and
    /// every list item, then replace the live values and items and notify
    /// their observers, one update per tree.
    fn restore_record(&mut self, module: ModuleId, model: u16, stored: &[u8]) -> Result<()> {
        let (bytes, slots) = self
            .module_parts(module)
            .ok_or(PersistenceError::Unregistered)?;
        let view = bytes.view().ok_or(PersistenceError::Unregistered)?;
        let root = archive::Archive::parse(stored)?.root();
        let slot = *slots
            .get(usize::from(model))
            .ok_or(PersistenceError::Unregistered)?;
        let mut restore = Restore::default();
        let result = self.prepare_record(module, &view, &slots, model, slot, root, &mut restore, 0);
        if let Err(error) = result {
            for values in restore.fields {
                self.drop_values(module, &values.values);
            }
            for slot in restore.made {
                self.release_item_slot(slot);
            }
            return Err(error);
        }
        let mut trees: Vec<Rc<mirui::core::model::DynModel>> = Vec::new();
        for Prepared {
            slot,
            first,
            values,
        } in restore.fields
        {
            for (offset, value) in values.into_iter().enumerate() {
                let index = first + offset as u16;
                let Some(instance) = self.get_model_slot_mut(slot) else {
                    continue;
                };
                let Ok(old) = instance.load_untracked(index) else {
                    continue;
                };
                let _ = instance.store(index, value);
                if old != value {
                    self.drop_values(module, &[old]);
                }
            }
            if let Some(model) = self.get_model_slot(slot).and_then(|s| s.model.clone())
                && !trees.iter().any(|tree| tree.same_tree(&model))
            {
                trees.push(model);
            }
        }
        // Only collections whose owner is in a tree are loaded directly; the
        // others belong to restored items and are installed as part of their values.
        let lists = core::mem::take(&mut restore.lists);
        let maps = core::mem::take(&mut restore.maps);
        let sets = core::mem::take(&mut restore.sets);
        let item_lists = |owner: ModelSlotId, list: u16| {
            lists
                .iter()
                .find(|prepared| prepared.owner == owner && prepared.list == list)
                .map(|prepared| prepared.items.clone())
                .unwrap_or_default()
        };
        let item_maps = |owner: ModelSlotId, map: u16| {
            maps.iter()
                .find(|prepared| prepared.owner == owner && prepared.map == map)
                .map(|prepared| prepared.entries.clone())
                .unwrap_or_default()
        };
        let item_sets = |owner: ModelSlotId, set: u16| {
            sets.iter()
                .find(|prepared| prepared.owner == owner && prepared.set == set)
                .map(|prepared| prepared.keys.clone())
                .unwrap_or_default()
        };
        let seed = CollectionSeed {
            list_items: &item_lists,
            map_entries: &item_maps,
            set_keys: &item_sets,
        };
        let mut list_loads = Vec::new();
        for prepared in &lists {
            let Some(owner) = self
                .get_model_slot(prepared.owner)
                .and_then(|slot| slot.model.clone())
            else {
                continue;
            };
            let values: Option<Vec<_>> = prepared
                .items
                .iter()
                .map(|&item| {
                    crate::lang::model_list::item_node(self, item, &seed)
                        .map(mirui::core::model::DynRoot::new)
                })
                .collect();
            if !trees.iter().any(|tree| tree.same_tree(&owner)) {
                trees.push(Rc::clone(&owner));
            }
            list_loads.push((owner, prepared.list, values.unwrap_or_default()));
        }
        let mut map_loads = Vec::new();
        for prepared in &maps {
            let Some(owner) = self
                .get_model_slot(prepared.owner)
                .and_then(|slot| slot.model.clone())
            else {
                continue;
            };
            let entries: Option<Vec<_>> = prepared
                .entries
                .iter()
                .map(|(key, item)| {
                    Some((
                        key.clone(),
                        mirui::core::model::DynRoot::new(crate::lang::model_list::item_node(
                            self, *item, &seed,
                        )?),
                    ))
                })
                .collect();
            if !trees.iter().any(|tree| tree.same_tree(&owner)) {
                trees.push(Rc::clone(&owner));
            }
            map_loads.push((owner, prepared.map, entries.unwrap_or_default()));
        }
        let mut set_loads = Vec::new();
        for prepared in &sets {
            let Some(owner) = self
                .get_model_slot(prepared.owner)
                .and_then(|slot| slot.model.clone())
            else {
                continue;
            };
            if !trees.iter().any(|tree| tree.same_tree(&owner)) {
                trees.push(Rc::clone(&owner));
            }
            set_loads.push((owner, prepared.set, prepared.keys.clone()));
        }
        // The restored values reach their observers through each tree's
        // root, as an accepted update's do, which marks the candidate.
        let mut dropped = Vec::new();
        let mut loaded = Vec::new();
        for tree in trees {
            if !tree.ready(true) {
                continue;
            }
            tree.update(|root| {
                for (owner, list, values) in &mut list_loads {
                    if !owner.same_tree(&tree) {
                        continue;
                    }
                    let Some(items) = owner.locate_mut(root).and_then(|v| v.list_mut(*list)) else {
                        continue;
                    };
                    let mut old = Vec::new();
                    crate::lang::model_list::note_all(items, &mut old);
                    if items.load(core::mem::take(values)).is_ok() {
                        dropped.extend(old);
                        for (id, item) in items.entries() {
                            if let Some(slot) = crate::lang::model_list::slot_of_value(item) {
                                loaded.push((owner.item(*list, id), slot));
                            }
                        }
                    }
                }
                for (owner, map_idx, entries) in &mut map_loads {
                    if !owner.same_tree(&tree) {
                        continue;
                    }
                    let Some(map) = owner.locate_mut(root).and_then(|v| v.map_mut(*map_idx)) else {
                        continue;
                    };
                    let mut old = Vec::new();
                    crate::lang::model_collection::note_all_map(map, &mut old);
                    if map.load(core::mem::take(entries)).is_ok() {
                        dropped.extend(old);
                        for (id, item) in map.entries() {
                            if let Some(slot) = crate::lang::model_list::slot_of_value(item) {
                                loaded.push((owner.map_item(*map_idx, id), slot));
                            }
                        }
                    }
                }
                for (owner, set_idx, keys) in &mut set_loads {
                    if !owner.same_tree(&tree) {
                        continue;
                    }
                    let Some(set) = owner.locate_mut(root).and_then(|v| v.set_mut(*set_idx)) else {
                        continue;
                    };
                    let _ = set.load(core::mem::take(keys));
                }
                true
            });
        }
        let assigned: Vec<ModelSlotId> = loaded.iter().map(|(_, slot)| *slot).collect();
        for (node, slot) in loaded {
            crate::lang::model_list::assign_item(self, slot, node);
        }
        // Restored items no list took (a list that could not load) end.
        for slot in restore.made {
            let placed = self
                .get_model_slot(slot)
                .is_some_and(|instance| instance.model.is_some());
            if !placed && !assigned.contains(&slot) {
                self.release_item_slot(slot);
            }
        }
        for slot in dropped {
            self.release_item_slot(slot);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_record(
        &mut self,
        module: ModuleId,
        view: &ModuleView<'_>,
        slots: &[ModelSlotId],
        model: u16,
        slot: ModelSlotId,
        record: Value<'_>,
        restore: &mut Restore,
        depth: usize,
    ) -> Result<()> {
        if !record.matches_encoded(&record_schema(view, model, depth)?) {
            return Err(PersistenceError::InvalidArchive);
        }
        let entry = entry_of(view, model).ok_or(PersistenceError::InvalidArchive)?;
        for field in entry.fields().flatten() {
            let name = view.get_str(field.name_str_idx).unwrap_or("");
            let Some(value) = record.field(name)? else {
                continue;
            };
            if !value.matches_encoded(&field_schema(view, field.ty, depth)?) {
                mirui::warn!(target: "mirui::persistence", "incompatible persistence field: {name}");
                continue;
            }
            if field.ty[0] == persist_ty::RECORD {
                let child = u16::from_le_bytes([field.ty[1], field.ty[2]]);
                let child_slot = child_slot(self, view, slots, model, slot, child)
                    .ok_or(PersistenceError::InvalidArchive)?;
                self.prepare_record(
                    module,
                    view,
                    slots,
                    child,
                    child_slot,
                    value,
                    restore,
                    depth + 1,
                )?;
                continue;
            }
            if field.ty[0] == persist_ty::MODEL_LIST {
                let item = u16::from_le_bytes([field.ty[1], field.ty[2]]);
                let records = value.items()?;
                let needed = crate::lang::model_list::slots_needed(view, item, 0)
                    .map_err(|_| PersistenceError::InvalidArchive)?;
                if !self.can_alloc_item_slots(needed.saturating_mul(records.len())) {
                    return Err(PersistenceError::Capacity);
                }
                let mut items = Vec::with_capacity(records.len());
                for record in records {
                    let item_slot = crate::lang::model_list::alloc_item(
                        self,
                        module,
                        view,
                        item,
                        &mut None,
                        &mut restore.made,
                    )
                    .map_err(|_| PersistenceError::InvalidArchive)?;
                    self.prepare_record(
                        module,
                        view,
                        slots,
                        item,
                        item_slot,
                        record,
                        restore,
                        depth + 1,
                    )?;
                    items.push(item_slot);
                }
                restore.lists.push(PreparedList {
                    owner: slot,
                    list: field.slot,
                    items,
                });
                continue;
            }
            if field.ty[0] == persist_ty::MODEL_MAP {
                let item = u16::from_le_bytes([field.ty[1], field.ty[2]]);
                let key_tag = field.ty[3];
                let pairs = value.pairs()?;
                let needed = crate::lang::model_list::slots_needed(view, item, 0)
                    .map_err(|_| PersistenceError::InvalidArchive)?;
                if !self.can_alloc_item_slots(needed.saturating_mul(pairs.len())) {
                    return Err(PersistenceError::Capacity);
                }
                let mut entries = Vec::with_capacity(pairs.len());
                for (key_val, item_record) in pairs {
                    let key_bytes = decode_encoded_key(key_tag, key_val)?;
                    let item_slot = crate::lang::model_list::alloc_item(
                        self,
                        module,
                        view,
                        item,
                        &mut None,
                        &mut restore.made,
                    )
                    .map_err(|_| PersistenceError::InvalidArchive)?;
                    self.prepare_record(
                        module,
                        view,
                        slots,
                        item,
                        item_slot,
                        item_record,
                        restore,
                        depth + 1,
                    )?;
                    entries.push((key_bytes, item_slot));
                }
                entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
                if entries.windows(2).any(|pair| pair[0].0 == pair[1].0) {
                    return Err(PersistenceError::InvalidArchive);
                }
                restore.maps.push(PreparedMap {
                    owner: slot,
                    map: field.slot,
                    entries,
                });
                continue;
            }
            if field.ty[0] == persist_ty::MODEL_SET {
                let key_tag = field.ty[1];
                let items = value.items()?;
                let mut keys = Vec::with_capacity(items.len());
                for key_val in items {
                    keys.push(decode_encoded_key(key_tag, key_val)?);
                }
                keys.sort_unstable();
                if keys.windows(2).any(|pair| pair[0] == pair[1]) {
                    return Err(PersistenceError::InvalidArchive);
                }
                restore.sets.push(PreparedSet {
                    owner: slot,
                    set: field.slot,
                    keys,
                });
                continue;
            }
            let mut values = Vec::new();
            if field.form == PersistForm::Value && field.ty[0] == persist_ty::OPTION {
                match value.option()? {
                    None => values.push(Val::NONE),
                    Some(inner) => self.decode(module, &field.ty[1..], inner, &mut values)?,
                }
            } else {
                self.decode(module, field.ty, value, &mut values)?;
            }
            restore.fields.push(Prepared {
                slot,
                first: field.slot,
                values,
            });
        }
        Ok(())
    }

    fn drop_values(&mut self, module: ModuleId, values: &[Val]) {
        for &value in values {
            if value.as_string_slot().is_ok() || value.as_vec_handle().is_some() {
                self.drop_value(module, value);
            }
        }
    }

    /// Append the slots of a value of type `ty`; on failure nothing is
    /// appended and every string or vector made for it is released.
    fn decode(
        &mut self,
        module: ModuleId,
        ty: &[u8],
        value: Value<'_>,
        out: &mut Vec<Val>,
    ) -> Result<()> {
        let start = out.len();
        let result = self.decode_into(module, ty, value, out);
        if result.is_err() {
            let made: Vec<Val> = out.drain(start..).collect();
            self.drop_values(module, &made);
        }
        result
    }

    fn decode_into(
        &mut self,
        module: ModuleId,
        ty: &[u8],
        value: Value<'_>,
        out: &mut Vec<Val>,
    ) -> Result<()> {
        let bytes = value.bytes();
        let invalid = PersistenceError::InvalidArchive;
        let le = |n: usize| -> Result<u64> {
            let mut raw = [0u8; 8];
            raw[..n].copy_from_slice(bytes.get(..n).ok_or(invalid)?);
            Ok(u64::from_le_bytes(raw))
        };
        match ty[0] {
            0 => {}
            persist_ty::BOOL => out.push(Val::bool(bytes == [1])),
            persist_ty::U8 => out.push(Val::u32(le(1)? as u32)),
            persist_ty::U16 => out.push(Val::u32(le(2)? as u32)),
            persist_ty::U32 => out.push(Val::u32(le(4)? as u32)),
            persist_ty::USIZE => out.push(Val::u32(u32::try_from(le(8)?).map_err(|_| invalid)?)),
            persist_ty::I8 => out.push(Val::i32(i32::from(le(1)? as u8 as i8))),
            persist_ty::I16 => out.push(Val::i32(i32::from(le(2)? as u16 as i16))),
            persist_ty::I32 => out.push(Val::i32(le(4)? as u32 as i32)),
            persist_ty::ISIZE => {
                out.push(Val::i32(i32::try_from(le(8)? as i64).map_err(|_| invalid)?));
            }
            persist_ty::F32 => out.push(Val::f32(f32::from_bits(le(4)? as u32))),
            persist_ty::CHAR => out.push(Val::u32(le(4)? as u32)),
            persist_ty::U64 | persist_ty::I64 | persist_ty::F64 => {
                let bits = le(8)?;
                out.push(Val::word(bits as u32));
                out.push(Val::word((bits >> 32) as u32));
            }
            persist_ty::STRING => {
                let text = core::str::from_utf8(bytes).map_err(|_| invalid)?;
                let id = self
                    .alloc_string_slot(module, text)
                    .map_err(|_| PersistenceError::Capacity)?;
                out.push(Val::string_slot(id));
            }
            persist_ty::OPTION => {
                let item = &ty[1..];
                match value.option()? {
                    None => {
                        out.push(Val::i32(0));
                        out.extend(core::iter::repeat_n(Val::UNIT, slots(item)));
                    }
                    Some(inner) => {
                        out.push(Val::i32(1));
                        self.decode_into(module, item, inner, out)?;
                    }
                }
            }
            persist_ty::ARRAY => {
                for item in value.items()? {
                    self.decode_into(module, &ty[5..], item, out)?;
                }
            }
            persist_ty::SEQUENCE => {
                let item = &ty[1..];
                let width = u16::try_from(slots(item)).map_err(|_| invalid)?;
                let budget = self.vm_limits.heap_bytes;
                let handle = self
                    .heap
                    .alloc(module, width, owns_heap(item), budget)
                    .map_err(|_| PersistenceError::Capacity)?;
                out.push(handle);
                let mut element = Vec::new();
                for value in value.items()? {
                    element.clear();
                    self.decode(module, item, value, &mut element)?;
                    if self.heap.push(module, handle, &element, budget).is_err() {
                        self.drop_values(module, &element);
                        return Err(PersistenceError::Capacity);
                    }
                }
            }
            _ => return Err(invalid),
        }
        Ok(())
    }
}

/// Give `candidate` to the root `instance` is: updates of its tree mark it.
fn attach(instance: &DynamicModelSlot, candidate: &Rc<Candidate>) {
    if let Some(model) = instance.model.as_ref().filter(|model| model.is_root()) {
        model.set_candidate(Some(Rc::clone(candidate)));
    }
}
