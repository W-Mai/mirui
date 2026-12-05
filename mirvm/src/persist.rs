//! Model persistence of dynamic modules: the same storage keys, archive
//! records, save candidates and restore rules as generated Models.
//!
//! A module lists its persistent Models with their persisted fields and type
//! codes ([`persist_ty`]). Each root with a key registers with the app's
//! persistence registry after its initialiser ran, restoring a stored record
//! first; an owned child is saved inside its owner's record. A record is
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
use crate::model::ModelSlotId;
use crate::runtime::{ModuleId, VmRuntime};
use crate::val::{Val, ValTag};

type Result<T> = core::result::Result<T, PersistenceError>;

/// Archive tags of the compound types, as `mirui` writes them.
const RECORD: u8 = 32;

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

/// Reads the live values of one module for encoding.
struct Encoder<'a> {
    rt: &'a VmRuntime,
    module: ModuleId,
    view: ModuleView<'a>,
    slots: &'a [ModelSlotId],
}

impl Encoder<'_> {
    fn record(&self, writer: &mut Writer<'_>, model: u16, depth: usize) -> Result<()> {
        if depth > persist_ty::MAX_DEPTH {
            return Err(PersistenceError::Encoding);
        }
        let entry = entry_of(&self.view, model).ok_or(PersistenceError::Encoding)?;
        let slot = self
            .slots
            .get(usize::from(model))
            .and_then(|&slot| self.rt.get_model_slot(slot))
            .ok_or(PersistenceError::ModelBusy)?;
        for field in entry.fields().flatten() {
            writer.sized(|writer| {
                if field.ty[0] == persist_ty::RECORD {
                    let child = u16::from_le_bytes([field.ty[1], field.ty[2]]);
                    return self.record(writer, child, depth + 1);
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

impl VmRuntime {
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
        archive::encode_with_schema(&schema, output, |writer| encoder.record(writer, model, 0))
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
        // Every instance gives up its candidate; the roots kept below and
        // their saved children take theirs back.
        let mut live: Vec<(ModelSlotId, String, Rc<Candidate>)> = Vec::new();
        for &slot in &slots {
            let Some(instance) = self.get_model_slot_mut(slot) else {
                continue;
            };
            let key = instance.persistence.take();
            let candidate = instance
                .model
                .as_ref()
                .and_then(|model| model.set_candidate(None));
            if let (Some(SlotPersistence { key }), Some(candidate)) = (key, candidate) {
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
                self.attach(&view, &slots, entry.model, &candidate, 0);
                if let Some(instance) = self.get_model_slot_mut(slot) {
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
                self.attach(&view, &slots, entry.model, &candidate, 0);
                if let Some(instance) = self.get_model_slot_mut(slot) {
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

    /// Give `candidate` to the root of `model` and of the owned children
    /// saved in its record: their updates mark it.
    fn attach(
        &mut self,
        view: &ModuleView<'_>,
        slots: &[ModelSlotId],
        model: u16,
        candidate: &Rc<Candidate>,
        depth: usize,
    ) {
        if depth > persist_ty::MAX_DEPTH {
            return;
        }
        if let Some(&slot) = slots.get(usize::from(model))
            && let Some(root) = self
                .get_model_slot(slot)
                .and_then(|instance| instance.model.as_ref())
        {
            root.set_candidate(Some(Rc::clone(candidate)));
        }
        let Some(entry) = entry_of(view, model) else {
            return;
        };
        for field in entry.fields().flatten() {
            if field.ty[0] == persist_ty::RECORD {
                let child = u16::from_le_bytes([field.ty[1], field.ty[2]]);
                self.attach(view, slots, child, candidate, depth + 1);
            }
        }
    }

    /// Restore `model` from a stored record: prepare every field, then
    /// replace the live values and notify their observers.
    fn restore_record(&mut self, module: ModuleId, model: u16, stored: &[u8]) -> Result<()> {
        let (bytes, slots) = self
            .module_parts(module)
            .ok_or(PersistenceError::Unregistered)?;
        let view = bytes.view().ok_or(PersistenceError::Unregistered)?;
        let root = archive::Archive::parse(stored)?.root();
        let mut prepared = Vec::new();
        let result = self.prepare_record(module, &view, &slots, model, root, &mut prepared, 0);
        if let Err(error) = result {
            for values in prepared {
                self.drop_values(module, &values.values);
            }
            return Err(error);
        }
        let mut changed = Vec::new();
        for Prepared {
            slot,
            first,
            values,
        } in prepared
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
            if !changed.contains(&slot) {
                changed.push(slot);
            }
        }
        for slot in changed {
            if let Some(instance) = self.get_model_slot(slot) {
                // The restored values reach their observers through the
                // instance's root, as an accepted update's do, which marks
                // the candidate.
                if let Some(model) = instance.model.clone()
                    && model.ready(true)
                {
                    model.update(|| true);
                }
            }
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
        record: Value<'_>,
        prepared: &mut Vec<Prepared>,
        depth: usize,
    ) -> Result<()> {
        if !record.matches_encoded(&record_schema(view, model, depth)?) {
            return Err(PersistenceError::InvalidArchive);
        }
        let entry = entry_of(view, model).ok_or(PersistenceError::InvalidArchive)?;
        let slot = *slots
            .get(usize::from(model))
            .ok_or(PersistenceError::Unregistered)?;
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
                self.prepare_record(module, view, slots, child, value, prepared, depth + 1)?;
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
            prepared.push(Prepared {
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
