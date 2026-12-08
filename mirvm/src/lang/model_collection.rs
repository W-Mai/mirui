//! `ModelMap::*` and `ModelSet::*`: owned ordered maps and sets of a module's
//! models, backed directly by native `ModelMap<Vec<u8>, DynRoot>` and
//! `ModelSet<Vec<u8>>` children of the owner's `DynModel` tree.
//!
//! Keys are encoded into order-preserving big-endian byte sequences according
//! to the collection's [`ModelCollectionView`] key schema (`SectionKind::ModelCollections`),
//! so bytewise lexicographic `Ord` matches Rust's `Ord` for every supported key
//! type (`bool`, `i8..i64`, `isize`, `u8..u64`, `usize`, `char`, `Fixed`,
//! `String`, `Enum`, and multi-slot composite keys).

use alloc::rc::Rc;
use alloc::vec::Vec;

use mirui::core::model::{
    CollectionError, DynModel, DynOwned, DynRoot, ModelItemId, ModelMap, ModelMapHandle, ModelSet,
    ModelSetHandle,
};
use mirui::types::Fixed;

use super::model_list::{
    CollectionSeed, OpenRoot, alloc_item, assign_item, field_slots, item_id_at, item_node,
    list_index, model_view, note_dropped, open_value, put_native, put_result, release_dropped,
    slot_of_handle, slot_of_value, slots_needed, stored_value,
};
use super::{BAD, LangCx, R, at, put, u32_at, usize_at, word};
use crate::error::TrapCode;
use crate::format::{KeyPart, ModelChildKind, ModelSchema, ModuleView};
use crate::model::{ModelSlotId, SlotChild};
use crate::runtime::{ModelCollectionMeta, ModuleId, VmRuntime};
use crate::val::{Val, ValTag};

// --------------------------------------------------------------- key codec

const INLINE_KEY_BYTES: usize = 32;

/// Stack-backed buffer for encoded collection keys (up to 32 bytes inline,
/// covering all scalar keys, multi-slot scalar tuples, and short strings with
/// zero heap allocations on lookups, contains, removes, and replacements).
enum KeyBuf {
    Inline {
        buf: [u8; INLINE_KEY_BYTES],
        len: u8,
    },
    Heap(Vec<u8>),
}

impl KeyBuf {
    #[inline]
    fn new() -> Self {
        Self::Inline {
            buf: [0; INLINE_KEY_BYTES],
            len: 0,
        }
    }

    #[inline]
    fn push(&mut self, byte: u8) {
        match self {
            Self::Inline { buf, len } if usize::from(*len) < INLINE_KEY_BYTES => {
                buf[usize::from(*len)] = byte;
                *len += 1;
            }
            Self::Inline { buf, len } => {
                let mut vec = Vec::with_capacity(usize::from(*len) + 16);
                vec.extend_from_slice(&buf[..usize::from(*len)]);
                vec.push(byte);
                *self = Self::Heap(vec);
            }
            Self::Heap(vec) => vec.push(byte),
        }
    }

    #[inline]
    fn extend_from_slice(&mut self, bytes: &[u8]) {
        match self {
            Self::Inline { buf, len } if usize::from(*len) + bytes.len() <= INLINE_KEY_BYTES => {
                let start = usize::from(*len);
                buf[start..start + bytes.len()].copy_from_slice(bytes);
                *len = (start + bytes.len()) as u8;
            }
            Self::Inline { buf, len } => {
                let start = usize::from(*len);
                let mut vec = Vec::with_capacity(start + bytes.len());
                vec.extend_from_slice(&buf[..start]);
                vec.extend_from_slice(bytes);
                *self = Self::Heap(vec);
            }
            Self::Heap(vec) => vec.extend_from_slice(bytes),
        }
    }

    #[inline]
    fn as_slice(&self) -> &[u8] {
        match self {
            Self::Inline { buf, len } => &buf[..usize::from(*len)],
            Self::Heap(vec) => vec.as_slice(),
        }
    }

    #[inline]
    fn into_vec(self) -> Vec<u8> {
        match self {
            Self::Inline { buf, len } => buf[..usize::from(len)].to_vec(),
            Self::Heap(vec) => vec,
        }
    }
}

/// Resolve the pre-indexed key schema for `(owner_handle, child_idx)` in O(log C)
/// and verify that child `child_idx` has the expected `ModelChildKind` (`Map` or `Set`).
fn collection_schema(
    cx: &LangCx<'_>,
    owner_handle: Val,
    child_idx: u16,
    expected_kind: ModelChildKind,
) -> R<(Rc<DynModel>, ModelCollectionMeta)> {
    let slot_id = slot_of_handle(cx.rt, cx.module, owner_handle).ok_or(BAD)?;
    let slot = cx.rt.get_model_slot(slot_id).ok_or(BAD)?;
    let owner_model = slot.model.clone().ok_or(BAD)?;
    let model_idx = slot.model_idx;
    let loaded = cx.rt.get_module(cx.module).ok_or(BAD)?;
    let pos = loaded
        .model_collections
        .binary_search_by_key(&(model_idx, child_idx), |meta| (meta.model, meta.child))
        .map_err(|_| BAD)?;
    let meta = loaded.model_collections[pos];
    if meta.kind != expected_kind {
        return Err(BAD);
    }
    Ok((owner_model, meta))
}

/// Encode VM key slots into an order-preserving big-endian byte sequence whose
/// lexicographic `Ord` matches Rust's `Ord` for `key_parts`.
fn encode_key_buf(cx: &LangCx<'_>, key_parts: &[u8], slots: &[Val], out: &mut KeyBuf) -> R {
    let single = key_parts.len() == 1;
    let mut cursor = 0usize;
    for &raw_part in key_parts {
        let part = KeyPart::from_u8(raw_part).ok_or(BAD)?;
        let s0 = *slots.get(cursor).ok_or(BAD)?;
        match part {
            KeyPart::Bool => {
                let b = s0.as_bool().map_err(|_| BAD)?;
                out.push(u8::from(b));
                cursor += 1;
            }
            KeyPart::I8 => {
                let v = i8::try_from(word(s0)? as i32).map_err(|_| BAD)?;
                out.push((v as u8) ^ 0x80);
                cursor += 1;
            }
            KeyPart::I16 => {
                let v = i16::try_from(word(s0)? as i32).map_err(|_| BAD)?;
                out.extend_from_slice(&((v as u16) ^ 0x8000).to_be_bytes());
                cursor += 1;
            }
            KeyPart::I32 | KeyPart::Isize => {
                let v = word(s0)? as i32;
                out.extend_from_slice(&((v as u32) ^ 0x8000_0000).to_be_bytes());
                cursor += 1;
            }
            KeyPart::Fixed => {
                let bits = match s0.tag_enum() {
                    Some(ValTag::Fixed) => s0.data as i32,
                    _ => return Err(BAD),
                };
                out.extend_from_slice(&((bits as u32) ^ 0x8000_0000).to_be_bytes());
                cursor += 1;
            }
            KeyPart::I64 => {
                let s1 = *slots.get(cursor + 1).ok_or(BAD)?;
                let bits = u64::from(word(s0)?) | (u64::from(word(s1)?) << 32);
                out.extend_from_slice(&(bits ^ 0x8000_0000_0000_0000).to_be_bytes());
                cursor += 2;
            }
            KeyPart::U8 => {
                let v = u8::try_from(word(s0)?).map_err(|_| BAD)?;
                out.push(v);
                cursor += 1;
            }
            KeyPart::U16 => {
                let v = u16::try_from(word(s0)?).map_err(|_| BAD)?;
                out.extend_from_slice(&v.to_be_bytes());
                cursor += 1;
            }
            KeyPart::U32 | KeyPart::Usize => {
                let v = word(s0)?;
                out.extend_from_slice(&v.to_be_bytes());
                cursor += 1;
            }
            KeyPart::Char => {
                let v = word(s0)?;
                char::from_u32(v).ok_or(BAD)?;
                out.extend_from_slice(&v.to_be_bytes());
                cursor += 1;
            }
            KeyPart::U64 => {
                let s1 = *slots.get(cursor + 1).ok_or(BAD)?;
                let bits = u64::from(word(s0)?) | (u64::from(word(s1)?) << 32);
                out.extend_from_slice(&bits.to_be_bytes());
                cursor += 2;
            }
            KeyPart::Enum => {
                let disc = match s0.tag_enum() {
                    Some(ValTag::Enum | ValTag::U32 | ValTag::I32) => s0.data,
                    _ => return Err(BAD),
                };
                out.extend_from_slice(&disc.to_be_bytes());
                cursor += 1;
            }
            KeyPart::String => {
                let text = cx.text(s0)?;
                if single {
                    out.extend_from_slice(text.as_bytes());
                } else {
                    for &b in text.as_bytes() {
                        if b == 0 {
                            out.push(0x00);
                            out.push(0xFF);
                        } else {
                            out.push(b);
                        }
                    }
                    out.push(0x00);
                    out.push(0x00);
                }
                cursor += 1;
            }
        }
    }
    if cursor != slots.len() {
        return Err(BAD);
    }
    Ok(())
}

/// Decode an order-preserving byte sequence back into VM `Val` slots.
/// When `scoped` is true, any newly allocated `StringSlot` is registered in the
/// active frame's string scope; when false, the caller takes ownership (e.g. a
/// `Vec` whose `owns` flag is true).
fn decode_key(
    cx: &mut LangCx<'_>,
    key_parts: &[u8],
    bytes: &[u8],
    out: &mut Vec<Val>,
    scoped: bool,
) -> R {
    let start = out.len();
    let result = decode_key_into(cx, key_parts, bytes, out, scoped);
    if result.is_err() {
        let made: Vec<Val> = out.drain(start..).collect();
        for val in made {
            if val.as_string_slot().is_ok() {
                cx.rt.drop_value(cx.module, val);
            }
        }
    }
    result
}

fn decode_key_into(
    cx: &mut LangCx<'_>,
    key_parts: &[u8],
    bytes: &[u8],
    out: &mut Vec<Val>,
    scoped: bool,
) -> R {
    let single = key_parts.len() == 1;
    let mut pos = 0usize;
    for &raw_part in key_parts {
        let part = KeyPart::from_u8(raw_part).ok_or(BAD)?;
        match part {
            KeyPart::Bool => {
                let b = match *bytes.get(pos).ok_or(BAD)? {
                    0 => false,
                    1 => true,
                    _ => return Err(BAD),
                };
                out.push(Val::bool(b));
                pos += 1;
            }
            KeyPart::I8 => {
                let v = (*bytes.get(pos).ok_or(BAD)? ^ 0x80) as i8;
                out.push(Val::i32(i32::from(v)));
                pos += 1;
            }
            KeyPart::I16 => {
                let raw: [u8; 2] = bytes.get(pos..pos + 2).ok_or(BAD)?.try_into().unwrap();
                let v = (u16::from_be_bytes(raw) ^ 0x8000) as i16;
                out.push(Val::i32(i32::from(v)));
                pos += 2;
            }
            KeyPart::I32 | KeyPart::Isize => {
                let raw: [u8; 4] = bytes.get(pos..pos + 4).ok_or(BAD)?.try_into().unwrap();
                let v = (u32::from_be_bytes(raw) ^ 0x8000_0000) as i32;
                out.push(Val::i32(v));
                pos += 4;
            }
            KeyPart::Fixed => {
                let raw: [u8; 4] = bytes.get(pos..pos + 4).ok_or(BAD)?.try_into().unwrap();
                let bits = (u32::from_be_bytes(raw) ^ 0x8000_0000) as i32;
                out.push(Val::fixed(Fixed::from_bits(bits)));
                pos += 4;
            }
            KeyPart::I64 => {
                let raw: [u8; 8] = bytes.get(pos..pos + 8).ok_or(BAD)?.try_into().unwrap();
                let bits = u64::from_be_bytes(raw) ^ 0x8000_0000_0000_0000;
                out.push(Val::word(bits as u32));
                out.push(Val::word((bits >> 32) as u32));
                pos += 8;
            }
            KeyPart::U8 => {
                let v = *bytes.get(pos).ok_or(BAD)?;
                out.push(Val::u32(u32::from(v)));
                pos += 1;
            }
            KeyPart::U16 => {
                let raw: [u8; 2] = bytes.get(pos..pos + 2).ok_or(BAD)?.try_into().unwrap();
                out.push(Val::u32(u32::from(u16::from_be_bytes(raw))));
                pos += 2;
            }
            KeyPart::U32 | KeyPart::Usize | KeyPart::Enum => {
                let raw: [u8; 4] = bytes.get(pos..pos + 4).ok_or(BAD)?.try_into().unwrap();
                out.push(Val::u32(u32::from_be_bytes(raw)));
                pos += 4;
            }
            KeyPart::Char => {
                let raw: [u8; 4] = bytes.get(pos..pos + 4).ok_or(BAD)?.try_into().unwrap();
                let v = u32::from_be_bytes(raw);
                char::from_u32(v).ok_or(BAD)?;
                out.push(Val::u32(v));
                pos += 4;
            }
            KeyPart::U64 => {
                let raw: [u8; 8] = bytes.get(pos..pos + 8).ok_or(BAD)?.try_into().unwrap();
                let bits = u64::from_be_bytes(raw);
                out.push(Val::word(bits as u32));
                out.push(Val::word((bits >> 32) as u32));
                pos += 8;
            }
            KeyPart::String => {
                let text_buf;
                let text = if single {
                    let s = core::str::from_utf8(bytes.get(pos..).ok_or(BAD)?).map_err(|_| BAD)?;
                    pos = bytes.len();
                    s
                } else {
                    let mut raw = Vec::new();
                    loop {
                        let b = *bytes.get(pos).ok_or(BAD)?;
                        pos += 1;
                        if b == 0 {
                            let next = *bytes.get(pos).ok_or(BAD)?;
                            pos += 1;
                            if next == 0 {
                                break;
                            } else if next == 0xFF {
                                raw.push(0);
                            } else {
                                return Err(BAD);
                            }
                        } else {
                            raw.push(b);
                        }
                    }
                    text_buf = alloc::string::String::from_utf8(raw).map_err(|_| BAD)?;
                    text_buf.as_str()
                };
                let id = cx
                    .rt
                    .alloc_string_slot(cx.module, text)
                    .map_err(super::string_error)?;
                if scoped {
                    cx.rt.string_scope.push(id);
                }
                out.push(Val::string_slot(id));
            }
        }
    }
    if pos != bytes.len() {
        return Err(BAD);
    }
    Ok(())
}

/// Allocate a VM heap `Vec` owning `elem_slots`-wide elements from a flat slice of slots.
fn alloc_vec_from_slots(cx: &mut LangCx<'_>, elem_slots: u16, owns: bool, flat: &[Val]) -> R<Val> {
    let width = usize::from(elem_slots);
    let len = flat.len().checked_div(width).unwrap_or(0);
    let budget = cx.rt.vm_limits.heap_bytes;
    let handle = cx.rt.heap.alloc(cx.module, elem_slots, owns, budget)?;
    for i in 0..len {
        let elem = &flat[i * width..(i + 1) * width];
        if let Err(code) = cx.rt.heap.push(cx.module, handle, elem, budget) {
            if let Some(idx) = cx.rt.heap.free(cx.module, handle) {
                let (_, data) = cx.rt.heap.take_freed(idx);
                cx.rt.heap.restore(idx, data);
            }
            if owns {
                for &v in flat {
                    if v.as_string_slot().is_ok() {
                        cx.rt.drop_value(cx.module, v);
                    }
                }
            }
            return Err(code);
        }
    }
    if cx.scoped
        && let Some(entry) = VmRuntime::scope_entry(handle)
    {
        cx.rt.string_scope.push(entry);
    }
    Ok(handle)
}

// -------------------------------------------------- runtime/persist helpers

/// The `(encoded_key, item_slot)` entries of owned map `map` of `owner`, in key order.
pub(crate) fn map_entries_of(
    rt: &VmRuntime,
    owner: ModelSlotId,
    map: u16,
) -> Option<Vec<(Vec<u8>, ModelSlotId)>> {
    let model = rt.get_model_slot(owner)?.model.as_ref()?;
    if !model.ready(false) {
        return None;
    }
    model.read(|root| {
        model
            .locate(root)?
            .map(map)?
            .iter()
            .map(|(key, item)| Some((key.clone(), slot_of_value(item)?)))
            .collect::<Option<Vec<_>>>()
    })
}

/// The encoded keys of owned set `set` of `owner`, in key order.
pub(crate) fn set_keys_of(rt: &VmRuntime, owner: ModelSlotId, set: u16) -> Option<Vec<Vec<u8>>> {
    let model = rt.get_model_slot(owner)?.model.as_ref()?;
    if !model.ready(false) {
        return None;
    }
    model.read(|root| Some(model.locate(root)?.set(set)?.to_vec()))
}

/// Note all item slots currently held by `map`.
pub(crate) fn note_all_map(map: &ModelMap<Vec<u8>, DynRoot>, dropped: &mut Vec<ModelSlotId>) {
    for item in map.values() {
        note_dropped(item, dropped);
    }
}

// ------------------------------------------------------------- ModelMap::*

enum MapTarget<'a> {
    Open(&'a mut ModelMap<Vec<u8>, DynRoot>),
    Handle(ModelMapHandle<Vec<u8>, DynRoot>),
}

fn map_target<'a>(open: &'a mut [OpenRoot], owner: &DynModel, map: u16) -> R<MapTarget<'a>> {
    if let Some(root) = open_value(open, owner) {
        return owner
            .locate_mut(root)
            .and_then(|value| value.map_mut(map))
            .map(MapTarget::Open)
            .ok_or(BAD);
    }
    if !owner.can_update() {
        return Err(TrapCode::ModelNotWritable);
    }
    owner.map(map).map(MapTarget::Handle).ok_or(BAD)
}

fn read_map<T>(
    cx: &mut LangCx<'_>,
    owner: &DynModel,
    map: u16,
    track: bool,
    read: impl FnOnce(&ModelMap<Vec<u8>, DynRoot>) -> T,
) -> R<T> {
    if let Some(root) = open_value(&mut cx.rt.open_roots, owner) {
        let value = owner
            .locate(root)
            .and_then(|value| value.map(map))
            .ok_or(BAD)?;
        return Ok(read(value));
    }
    if !owner.ready(false) {
        return Err(BAD);
    }
    if track {
        return owner.read_map(map, read).ok_or(BAD);
    }
    owner
        .read(|root| owner.locate(root)?.map(map).map(read))
        .ok_or(BAD)
}

fn map_item_id(cx: &LangCx<'_>, owner: &DynModel, map: u16, handle: Val) -> Option<ModelItemId> {
    let slot = slot_of_handle(cx.rt, cx.module, handle)?;
    cx.rt
        .get_model_slot(slot)?
        .model
        .as_ref()?
        .map_item_of(owner, map)
}

const INLINE_ITEM_FIELDS: usize = 16;

enum StoredFields {
    Inline {
        data: [Val; INLINE_ITEM_FIELDS],
        len: usize,
    },
    Heap(Vec<Val>),
}

impl StoredFields {
    fn as_slice(&self) -> &[Val] {
        match self {
            Self::Inline { data, len } => &data[..*len],
            Self::Heap(vec) => vec.as_slice(),
        }
    }
}

/// Convert any `ScratchStr` slots in `fields` into module-owned `StringSlot`s.
/// On failure partway through, drops only the newly allocated `StringSlot`s
/// without touching any caller-owned values in `fields`.
fn prepare_stored_fields(cx: &mut LangCx<'_>, fields: &[Val]) -> R<StoredFields> {
    let mut stored = if fields.len() <= INLINE_ITEM_FIELDS {
        StoredFields::Inline {
            data: [Val::UNIT; INLINE_ITEM_FIELDS],
            len: 0,
        }
    } else {
        StoredFields::Heap(Vec::with_capacity(fields.len()))
    };
    for (i, &orig) in fields.iter().enumerate() {
        match stored_value(cx, orig) {
            Ok(val) => match &mut stored {
                StoredFields::Inline { data, len } => {
                    data[*len] = val;
                    *len += 1;
                }
                StoredFields::Heap(vec) => vec.push(val),
            },
            Err(err) => {
                let made = stored.as_slice();
                for (&orig_prev, &made_prev) in fields[..i].iter().zip(made) {
                    if orig_prev.tag == ValTag::ScratchStr as u8
                        && made_prev.as_string_slot().is_ok()
                    {
                        cx.rt.drop_value(cx.module, made_prev);
                    }
                }
                return Err(err);
            }
        }
    }
    Ok(stored)
}

/// Validate a single incoming field payload before mutating any model slot.
fn validate_field_payload(rt: &VmRuntime, module: ModuleId, view: &ModuleView<'_>, val: Val) -> R {
    if let Ok(slot) = val.as_string_slot() {
        rt.string_get(module, slot).map_err(|_| BAD)?;
    } else if val.tag == ValTag::EnumPayload as u8 && val.aux == ValTag::Handle as u8 {
        rt.string_get(module, val.data).map_err(|_| BAD)?;
    } else if val.tag == ValTag::ScratchStr as u8 {
        val.as_transient_str(*view, &rt.scratch).map_err(|_| BAD)?;
    } else if val.as_vec_handle().is_some() {
        rt.heap.elements(module, val).ok_or(BAD)?;
    } else if crate::handles::decode(val).is_some() {
        rt.native_handles
            .value_of(module, val)
            .ok_or(TrapCode::BadReference)?;
    }
    Ok(())
}

/// Read-only preflight validation of the entire recursive item tree before
/// mutating any parent or child field on an existing-key `ModelMap::insert`.
fn validate_overwrite_item_fields(
    rt: &VmRuntime,
    module: ModuleId,
    view: &ModuleView<'_>,
    slot_id: ModelSlotId,
    model_idx: u16,
    fields: &mut &[Val],
    depth: usize,
) -> R {
    if depth > mirui::core::model::DYN_MAX_DEPTH {
        return Err(BAD);
    }
    let model = model_view(view, model_idx)?;
    let count = usize::from(model.field_count);
    let (own, rest) = fields.split_at_checked(count).ok_or(BAD)?;
    *fields = rest;
    let slot = rt.get_model_slot(slot_id).ok_or(BAD)?;
    if slot.owner_module != Some(module)
        || slot.fields.len() < count
        || slot.children.len() != usize::from(model.child_count)
    {
        return Err(BAD);
    }
    for (i, &val) in own.iter().enumerate() {
        let idx = u16::try_from(i).map_err(|_| BAD)?;
        slot.load_untracked(idx).map_err(|_| BAD)?;
        validate_field_payload(rt, module, view, val)?;
    }
    for (entry, &child) in model.children().zip(&slot.children) {
        match (ModelSchema::child_kind(entry), child) {
            ((ModelChildKind::Model, child_model), SlotChild::Model(child_slot)) => {
                validate_overwrite_item_fields(
                    rt,
                    module,
                    view,
                    child_slot,
                    child_model,
                    fields,
                    depth + 1,
                )?;
            }
            ((ModelChildKind::List, _), SlotChild::List)
            | ((ModelChildKind::Map, _), SlotChild::Map)
            | ((ModelChildKind::Set, _), SlotChild::Set) => {}
            _ => return Err(BAD),
        }
    }
    Ok(())
}

/// Infallible second phase after [`validate_overwrite_item_fields`]: overwrite
/// an existing map item's fields (and its owned single-instance children's
/// fields) in place while preserving its `ModelSlotId`, `ModelItemId`, and
/// `Signal` subscriptions, collecting every overwritten owned `Val` (strings,
/// enum-payload strings, vectors, and opaque handles) into `old_values`.
fn commit_overwrite_item_fields(
    rt: &mut VmRuntime,
    view: &ModuleView<'_>,
    slot_id: ModelSlotId,
    model_idx: u16,
    fields: &mut &[Val],
    old_values: &mut Vec<Val>,
) {
    let model = model_view(view, model_idx).expect("validated model");
    let count = usize::from(model.field_count);
    let (own, rest) = fields.split_at(count);
    *fields = rest;
    {
        let slot = rt.get_model_slot_mut(slot_id).expect("validated slot");
        for (i, &new_val) in own.iter().enumerate() {
            let idx = i as u16;
            let old = slot.load_untracked(idx).expect("validated field");
            let _ = slot.store(idx, new_val).expect("validated store");
            if old != new_val && VmRuntime::needs_drop(old) {
                old_values.push(old);
            }
        }
    }
    let child_count = usize::from(model.child_count);
    for child_pos in 0..child_count {
        let entry = model.get_child(child_pos as u16).expect("validated child");
        let child = rt.get_model_slot(slot_id).expect("validated slot").children[child_pos];
        if let ((ModelChildKind::Model, child_model), SlotChild::Model(child_slot)) =
            (ModelSchema::child_kind(entry), child)
        {
            commit_overwrite_item_fields(rt, view, child_slot, child_model, fields, old_values);
        }
    }
}

/// Clear any nested collections inside a replaced item's `DynRoot`, noting
/// dropped descendant item slots so they are released.
fn clear_nested_collections(
    item: &mut DynRoot,
    children: &[SlotChild],
    dropped: &mut Vec<ModelSlotId>,
) {
    for (j, child) in (0u16..).zip(children) {
        match child {
            SlotChild::Model(_) => {}
            SlotChild::List => {
                if let Some(list) = item.list_mut(j) {
                    super::model_list::note_all(list, dropped);
                    list.clear();
                }
            }
            SlotChild::Map => {
                if let Some(map) = item.map_mut(j) {
                    note_all_map(map, dropped);
                    map.clear();
                }
            }
            SlotChild::Set => {
                if let Some(set) = item.set_mut(j) {
                    set.clear();
                }
            }
        }
    }
}

fn map_insert_impl(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val], auto_reserve: bool) -> R {
    let owner_handle = at(a, 0)?;
    let map_idx = list_index(a, 1)?;
    let (owner_model, col) = collection_schema(cx, owner_handle, map_idx, ModelChildKind::Map)?;
    let key_slots = col.key_slots();
    let key_vals = a.get(2..2 + key_slots).ok_or(BAD)?;
    let rest = a.get(2 + key_slots..).ok_or(BAD)?;
    let model = u16::try_from(u32_at(rest, 0)?).map_err(|_| BAD)?;
    if model != col.item_model {
        return Err(BAD);
    }
    let fields = rest.get(1..).ok_or(BAD)?;
    if fields.len() != field_slots(&cx.view, model, 0)? {
        return Err(BAD);
    }

    let mut key_bytes = KeyBuf::new();
    encode_key_buf(cx, col.key_parts(), key_vals, &mut key_bytes)?;

    // Check if the key already exists so we can replace its data in place while
    // preserving its `ModelItemId`, `ModelSlotId`, and field `Signal` subscriptions.
    let existing_slot = read_map(cx, &owner_model, map_idx, false, |map| {
        map.get(key_bytes.as_slice())
            .and_then(|item| slot_of_value(item))
    })?;

    if let Some(existing_slot) = existing_slot {
        // Verify writability & non-iterating before mutating.
        let is_open = open_value(&mut cx.rt.open_roots, &owner_model).is_some();
        if !is_open {
            if !owner_model.can_update() {
                return Err(TrapCode::ModelNotWritable);
            }
            let handle = owner_model.map(map_idx).ok_or(BAD)?;
            if let Err(err) = handle.reserve(0) {
                return put_result(o, Err(err));
            }
        }
        // Phase 1: validate the complete item shape, recursive children, and
        // incoming payloads BEFORE mutating any parent fields or releasing old values.
        let mut check_slice = fields;
        validate_overwrite_item_fields(
            cx.rt,
            cx.module,
            &cx.view,
            existing_slot,
            model,
            &mut check_slice,
            0,
        )?;
        if !check_slice.is_empty() {
            return Err(BAD);
        }
        let given = fields;
        let stored = prepare_stored_fields(cx, fields)?;
        // Phase 2: infallible in-place commit, ownership transfer, and old-value reclaim.
        let mut commit_slice = stored.as_slice();
        let mut old_values = Vec::new();
        commit_overwrite_item_fields(
            cx.rt,
            &cx.view,
            existing_slot,
            model,
            &mut commit_slice,
            &mut old_values,
        );
        cx.moved(given);
        for old in old_values {
            cx.rt.drop_value(cx.module, old);
        }
        let child_kinds = cx
            .rt
            .get_model_slot(existing_slot)
            .map(|s| s.children.clone())
            .unwrap_or_default();
        cx.rt.dropped_items.clear();
        if is_open {
            if let Some(root) = open_value(&mut cx.rt.open_roots, &owner_model)
                && let Some(item) = owner_model
                    .locate_mut(root)
                    .and_then(|v| v.map_mut(map_idx))
                    .and_then(|m| m.get_mut(key_bytes.as_slice()))
            {
                clear_nested_collections(item, &child_kinds, &mut cx.rt.dropped_items);
            }
        } else {
            let mut dropped = Vec::new();
            owner_model.update(|root| {
                if let Some(item) = owner_model
                    .locate_mut(root)
                    .and_then(|v| v.map_mut(map_idx))
                    .and_then(|m| m.get_mut(key_bytes.as_slice()))
                {
                    clear_nested_collections(item, &child_kinds, &mut dropped);
                }
                true
            });
            cx.rt.dropped_items = dropped;
        }
        release_dropped(cx);
        let handle = cx
            .rt
            .get_model_slot(existing_slot)
            .ok_or(BAD)?
            .handle(existing_slot);
        return put_result(o, Ok(handle));
    }

    // New key: check item slot budget, optionally auto-reserve 1, then insert.
    if !cx
        .rt
        .can_alloc_item_slots(slots_needed(&cx.view, model, 0)?)
    {
        return put_result(o, Err(CollectionError::Allocation));
    }
    if auto_reserve {
        let needs_grow = read_map(cx, &owner_model, map_idx, false, |map| {
            map.len() == map.capacity()
        })?;
        if needs_grow {
            let reserved = match map_target(&mut cx.rt.open_roots, &owner_model, map_idx)? {
                MapTarget::Open(map) => map.reserve(1),
                MapTarget::Handle(map) => map.reserve(1),
            };
            if let Err(err) = reserved {
                return put_result(o, Err(err));
            }
        }
    }

    let given = fields;
    let stored = prepare_stored_fields(cx, fields)?;
    let mut made = Vec::new();
    let slot = match alloc_item(
        cx.rt,
        cx.module,
        &cx.view,
        model,
        &mut Some(stored.as_slice()),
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
    let key_vec = key_bytes.into_vec();
    let added = match map_target(&mut cx.rt.open_roots, &owner_model, map_idx)? {
        MapTarget::Open(map) => map.try_insert(key_vec, value),
        MapTarget::Handle(map) => map.try_insert(key_vec, value),
    };
    match added {
        Ok((id, replaced)) => {
            cx.moved(given);
            if let Some(old) = replaced {
                cx.rt.dropped_items.clear();
                note_dropped(&old, &mut cx.rt.dropped_items);
                drop(old);
                release_dropped(cx);
            }
            assign_item(cx.rt, slot, owner_model.map_item(map_idx, id));
            let handle = cx.rt.get_model_slot(slot).ok_or(BAD)?.handle(slot);
            put_result(o, Ok(handle))
        }
        Err((error, _, value)) => {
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

/// `(owner, map, key_slots..., model, fields..) -> Result<item, CollectionError>`.
pub(super) fn map_try_insert(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    map_insert_impl(cx, a, o, false)
}

/// `(owner, map, key_slots..., model, fields..) -> Result<item, CollectionError>` (auto-reserves if full).
pub(super) fn map_insert(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    map_insert_impl(cx, a, o, true)
}

/// `(owner, map, key_slots...) -> Result<bool, CollectionError>`.
pub(super) fn map_remove(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let map_idx = list_index(a, 1)?;
    let (owner_model, col) = collection_schema(cx, owner_handle, map_idx, ModelChildKind::Map)?;
    let key_vals = a.get(2..).ok_or(BAD)?;
    let mut key_bytes = KeyBuf::new();
    encode_key_buf(cx, col.key_parts(), key_vals, &mut key_bytes)?;
    let rt = &mut *cx.rt;
    let dropped = &mut rt.dropped_items;
    dropped.clear();
    let removed = match map_target(&mut rt.open_roots, &owner_model, map_idx)? {
        MapTarget::Open(map) => Ok(map.remove(key_bytes.as_slice())),
        MapTarget::Handle(map) => map.remove(key_bytes.as_slice()),
    };
    if let Ok(Some(item)) = &removed {
        note_dropped(item, dropped);
    }
    let removed = removed.map(|item| Val::bool(item.is_some()));
    release_dropped(cx);
    put_result(o, removed)
}

/// `(owner, map) -> Result<(), CollectionError>`.
pub(super) fn map_clear(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let map_idx = list_index(a, 1)?;
    let (owner_model, _) = collection_schema(cx, owner_handle, map_idx, ModelChildKind::Map)?;
    let rt = &mut *cx.rt;
    let dropped = &mut rt.dropped_items;
    dropped.clear();
    let cleared = match map_target(&mut rt.open_roots, &owner_model, map_idx)? {
        MapTarget::Open(map) => {
            note_all_map(map, dropped);
            map.clear();
            Ok(())
        }
        MapTarget::Handle(map) => {
            owner_model.read(|root| {
                if let Some(m) = owner_model.locate(root).and_then(|v| v.map(map_idx)) {
                    note_all_map(m, dropped);
                }
            });
            let cleared = map.clear();
            if cleared.is_err() {
                dropped.clear();
            }
            cleared
        }
    };
    release_dropped(cx);
    put_result(o, cleared.map(|()| Val::UNIT))
}

/// `(owner, map, keep: Vec<bool>) -> Result<(), CollectionError>`.
pub(super) fn map_retain(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let map_idx = list_index(a, 1)?;
    let (owner_model, _) = collection_schema(cx, owner_handle, map_idx, ModelChildKind::Map)?;
    let keep = cx.vec(at(a, 2)?)?;
    let len = read_map(cx, &owner_model, map_idx, false, ModelMap::len)?;
    let rt = &mut *cx.rt;
    let mask = rt.heap.elements(cx.module, keep).ok_or(BAD)?;
    if mask.len() != len {
        return Err(BAD);
    }
    let dropped = &mut rt.dropped_items;
    dropped.clear();
    let mut next = 0;
    let mut pred = |_key: &Vec<u8>, item: &DynOwned| {
        let kept = mask.get(next).is_some_and(|v| v.data != 0);
        next += 1;
        if !kept {
            note_dropped(item, dropped);
        }
        kept
    };
    let retained = match map_target(&mut rt.open_roots, &owner_model, map_idx)? {
        MapTarget::Open(map) => {
            map.retain(&mut pred);
            Ok(())
        }
        MapTarget::Handle(map) => map.retain(&mut pred),
    };
    release_dropped(cx);
    put_result(o, retained.map(|()| Val::UNIT))
}

/// `(owner, map, additional: usize) -> Result<(), CollectionError>`.
pub(super) fn map_reserve(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let map_idx = list_index(a, 1)?;
    let (owner_model, _) = collection_schema(cx, owner_handle, map_idx, ModelChildKind::Map)?;
    let additional = usize_at(a, 2)?;
    let done = match map_target(&mut cx.rt.open_roots, &owner_model, map_idx)? {
        MapTarget::Open(map) => map.reserve(additional),
        MapTarget::Handle(map) => map.reserve(additional),
    };
    put_result(o, done.map(|()| Val::UNIT))
}

/// `(owner, map) -> usize`.
pub(super) fn map_len(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let map_idx = list_index(a, 1)?;
    let (owner_model, _) = collection_schema(cx, owner_handle, map_idx, ModelChildKind::Map)?;
    let len = read_map(cx, &owner_model, map_idx, true, ModelMap::len)?;
    super::put_usize(o, 0, len)
}

/// `(owner, map) -> bool`.
pub(super) fn map_is_empty(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let map_idx = list_index(a, 1)?;
    let (owner_model, _) = collection_schema(cx, owner_handle, map_idx, ModelChildKind::Map)?;
    let empty = read_map(cx, &owner_model, map_idx, true, ModelMap::is_empty)?;
    put(o, 0, Val::bool(empty))
}

/// `(owner, map) -> usize`.
pub(super) fn map_capacity(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let map_idx = list_index(a, 1)?;
    let (owner_model, _) = collection_schema(cx, owner_handle, map_idx, ModelChildKind::Map)?;
    let cap = read_map(cx, &owner_model, map_idx, false, ModelMap::capacity)?;
    super::put_usize(o, 0, cap)
}

/// `(owner, map, key_slots...) -> bool`.
pub(super) fn map_contains_key(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let map_idx = list_index(a, 1)?;
    let (owner_model, col) = collection_schema(cx, owner_handle, map_idx, ModelChildKind::Map)?;
    let key_vals = a.get(2..).ok_or(BAD)?;
    let mut key_bytes = KeyBuf::new();
    encode_key_buf(cx, col.key_parts(), key_vals, &mut key_bytes)?;
    let contains = read_map(cx, &owner_model, map_idx, true, |map| {
        map.contains_key(key_bytes.as_slice())
    })?;
    put(o, 0, Val::bool(contains))
}

/// `(owner, map, key_slots...) -> Option<item>`.
pub(super) fn map_get(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let map_idx = list_index(a, 1)?;
    let (owner_model, col) = collection_schema(cx, owner_handle, map_idx, ModelChildKind::Map)?;
    let key_vals = a.get(2..).ok_or(BAD)?;
    let mut key_bytes = KeyBuf::new();
    encode_key_buf(cx, col.key_parts(), key_vals, &mut key_bytes)?;
    let slot = read_map(cx, &owner_model, map_idx, true, |map| {
        map.get(key_bytes.as_slice())
            .map(|item| slot_of_value(item))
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

/// `(owner, map, id: ModelItemId) -> Option<item>`.
pub(super) fn map_get_by_id(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let map_idx = list_index(a, 1)?;
    let (owner_model, _) = collection_schema(cx, owner_handle, map_idx, ModelChildKind::Map)?;
    let id = item_id_at(cx, at(a, 2)?)?;
    let slot = read_map(cx, &owner_model, map_idx, true, |map| {
        map.get_by_id(id).map(|item| slot_of_value(item))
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

/// `(owner, map, item) -> Option<ModelItemId>`.
pub(super) fn map_id_of(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let map_idx = list_index(a, 1)?;
    let (owner_model, _) = collection_schema(cx, owner_handle, map_idx, ModelChildKind::Map)?;
    match map_item_id(cx, &owner_model, map_idx, at(a, 2)?) {
        None => super::put_option(o, None),
        Some(id) => {
            let value = put_native(cx, Rc::new(id))?;
            super::put_option(o, Some(&[value]))
        }
    }
}

/// `(owner, map, index: usize) -> Option<K>` (1 + key_slots return slots).
pub(super) fn map_key_at(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let map_idx = list_index(a, 1)?;
    let (owner_model, col) = collection_schema(cx, owner_handle, map_idx, ModelChildKind::Map)?;
    let index = usize_at(a, 2)?;
    let key_bytes = read_map(cx, &owner_model, map_idx, true, |map| {
        map.iter().nth(index).map(|(k, _)| {
            let mut buf = KeyBuf::new();
            buf.extend_from_slice(k);
            buf
        })
    })?;
    let Some(bytes) = key_bytes else {
        return super::put_option(o, None);
    };
    let mut vals = Vec::with_capacity(col.key_slots());
    decode_key(cx, col.key_parts(), bytes.as_slice(), &mut vals, cx.scoped)?;
    super::put_option(o, Some(&vals))
}

/// `(owner, map, index: usize) -> Option<item>`.
pub(super) fn map_value_at(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let map_idx = list_index(a, 1)?;
    let (owner_model, _) = collection_schema(cx, owner_handle, map_idx, ModelChildKind::Map)?;
    let index = usize_at(a, 2)?;
    let slot = read_map(cx, &owner_model, map_idx, true, |map| {
        map.values().nth(index).map(|item| slot_of_value(item))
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

/// `(owner, map) -> Vec<K>` in sorted key order.
pub(super) fn map_keys(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let map_idx = list_index(a, 1)?;
    let (owner_model, col) = collection_schema(cx, owner_handle, map_idx, ModelChildKind::Map)?;
    let key_parts = col.key_parts();
    let key_slots = col.key_slots();
    let owns = col.has_string();
    let raw_keys: Vec<Vec<u8>> = read_map(cx, &owner_model, map_idx, true, |map| {
        map.iter().map(|(k, _)| k.clone()).collect()
    })?;
    let mut flat = Vec::with_capacity(raw_keys.len() * key_slots);
    for bytes in &raw_keys {
        if let Err(err) = decode_key(cx, key_parts, bytes, &mut flat, false) {
            if owns {
                for v in flat {
                    if v.as_string_slot().is_ok() {
                        cx.rt.drop_value(cx.module, v);
                    }
                }
            }
            return Err(err);
        }
    }
    let elem_slots = u16::try_from(key_slots).map_err(|_| BAD)?;
    let vec_handle = alloc_vec_from_slots(cx, elem_slots, owns, &flat)?;
    put(o, 0, vec_handle)
}

/// `(owner, map) -> Vec<item>` in sorted key order.
pub(super) fn map_values(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let map_idx = list_index(a, 1)?;
    let (owner_model, _) = collection_schema(cx, owner_handle, map_idx, ModelChildKind::Map)?;
    let slots: Option<Vec<ModelSlotId>> = read_map(cx, &owner_model, map_idx, true, |map| {
        map.values().map(|item| slot_of_value(item)).collect()
    })?;
    let slots = slots.ok_or(BAD)?;
    let mut flat = Vec::with_capacity(slots.len());
    for sid in slots {
        flat.push(cx.rt.get_model_slot(sid).ok_or(BAD)?.handle(sid));
    }
    let vec_handle = alloc_vec_from_slots(cx, 1, false, &flat)?;
    put(o, 0, vec_handle)
}

/// `(owner, map) -> Vec<(K, item)>` in sorted key order (`elem_slots = key_slots + 1`).
pub(super) fn map_entries(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let map_idx = list_index(a, 1)?;
    let (owner_model, col) = collection_schema(cx, owner_handle, map_idx, ModelChildKind::Map)?;
    let key_parts = col.key_parts();
    let key_slots = col.key_slots();
    let owns = col.has_string();
    let entries: Option<Vec<(Vec<u8>, ModelSlotId)>> =
        read_map(cx, &owner_model, map_idx, true, |map| {
            map.iter()
                .map(|(k, item)| Some((k.clone(), slot_of_value(item)?)))
                .collect()
        })?;
    let entries = entries.ok_or(BAD)?;
    let mut flat = Vec::with_capacity(entries.len() * (key_slots + 1));
    for (bytes, sid) in &entries {
        if let Err(err) = decode_key(cx, key_parts, bytes, &mut flat, false) {
            if owns {
                for v in flat {
                    if v.as_string_slot().is_ok() {
                        cx.rt.drop_value(cx.module, v);
                    }
                }
            }
            return Err(err);
        }
        let handle = cx.rt.get_model_slot(*sid).ok_or(BAD)?.handle(*sid);
        flat.push(handle);
    }
    let elem_slots = u16::try_from(key_slots + 1).map_err(|_| BAD)?;
    let vec_handle = alloc_vec_from_slots(cx, elem_slots, owns, &flat)?;
    put(o, 0, vec_handle)
}

/// `(owner, map) -> ListItems`: rows of a `LazyList` over the map's members.
pub(super) fn map_items(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let map_idx = list_index(a, 1)?;
    let (owner_model, _) = collection_schema(cx, owner_handle, map_idx, ModelChildKind::Map)?;
    let handle = owner_model.map_members(map_idx).ok_or(BAD)?;
    let items = mirui::ui::widgets::lazy_list::ListItems::from(handle);
    let value = put_native(cx, Rc::new(items))?;
    put(o, 0, value)
}

// ------------------------------------------------------------- ModelSet::*

enum SetTarget<'a> {
    Open(&'a mut ModelSet<Vec<u8>>),
    Handle(ModelSetHandle<Vec<u8>>),
}

fn set_target<'a>(open: &'a mut [OpenRoot], owner: &DynModel, set: u16) -> R<SetTarget<'a>> {
    if let Some(root) = open_value(open, owner) {
        return owner
            .locate_mut(root)
            .and_then(|value| value.set_mut(set))
            .map(SetTarget::Open)
            .ok_or(BAD);
    }
    if !owner.can_update() {
        return Err(TrapCode::ModelNotWritable);
    }
    owner.set(set).map(SetTarget::Handle).ok_or(BAD)
}

fn read_set<T>(
    cx: &mut LangCx<'_>,
    owner: &DynModel,
    set: u16,
    track: bool,
    read: impl FnOnce(&ModelSet<Vec<u8>>) -> T,
) -> R<T> {
    if let Some(root) = open_value(&mut cx.rt.open_roots, owner) {
        let value = owner
            .locate(root)
            .and_then(|value| value.set(set))
            .ok_or(BAD)?;
        return Ok(read(value));
    }
    if !owner.ready(false) {
        return Err(BAD);
    }
    if track {
        return owner.read_set(set, read).ok_or(BAD);
    }
    owner
        .read(|root| owner.locate(root)?.set(set).map(read))
        .ok_or(BAD)
}

fn set_insert_impl(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val], auto_reserve: bool) -> R {
    let owner_handle = at(a, 0)?;
    let set_idx = list_index(a, 1)?;
    let (owner_model, col) = collection_schema(cx, owner_handle, set_idx, ModelChildKind::Set)?;
    let key_vals = a.get(2..).ok_or(BAD)?;
    let mut key_bytes = KeyBuf::new();
    encode_key_buf(cx, col.key_parts(), key_vals, &mut key_bytes)?;
    // Fast path: if the key is already present, return Ok(false) with zero heap allocs
    // (preserving non-iterating/writability checks).
    let already = read_set(cx, &owner_model, set_idx, false, |set| {
        (
            set.contains(key_bytes.as_slice()),
            set.len() == set.capacity(),
        )
    })?;
    if auto_reserve && !already.0 && already.1 {
        let reserved = match set_target(&mut cx.rt.open_roots, &owner_model, set_idx)? {
            SetTarget::Open(set) => set.reserve(1),
            SetTarget::Handle(set) => set.reserve(1),
        };
        if let Err(err) = reserved {
            return put_result(o, Err(err));
        }
    }
    let key_vec = key_bytes.into_vec();
    let inserted = match set_target(&mut cx.rt.open_roots, &owner_model, set_idx)? {
        SetTarget::Open(set) => set.try_insert(key_vec).map_err(|(err, _)| err),
        SetTarget::Handle(set) => set.try_insert(key_vec).map_err(|(err, _)| err),
    };
    put_result(o, inserted.map(Val::bool))
}

/// `(owner, set, key_slots...) -> Result<bool, CollectionError>`.
pub(super) fn set_try_insert(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    set_insert_impl(cx, a, o, false)
}

/// `(owner, set, key_slots...) -> Result<bool, CollectionError>` (auto-reserves if full).
pub(super) fn set_insert(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    set_insert_impl(cx, a, o, true)
}

/// `(owner, set, key_slots...) -> Result<bool, CollectionError>`.
pub(super) fn set_remove(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let set_idx = list_index(a, 1)?;
    let (owner_model, col) = collection_schema(cx, owner_handle, set_idx, ModelChildKind::Set)?;
    let key_vals = a.get(2..).ok_or(BAD)?;
    let mut key_bytes = KeyBuf::new();
    encode_key_buf(cx, col.key_parts(), key_vals, &mut key_bytes)?;
    let removed = match set_target(&mut cx.rt.open_roots, &owner_model, set_idx)? {
        SetTarget::Open(set) => set.remove(key_bytes.as_slice()),
        SetTarget::Handle(set) => set.remove(key_bytes.as_slice()),
    };
    put_result(o, Ok(Val::bool(removed)))
}

/// `(owner, set) -> Result<(), CollectionError>`.
pub(super) fn set_clear(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let set_idx = list_index(a, 1)?;
    let (owner_model, _) = collection_schema(cx, owner_handle, set_idx, ModelChildKind::Set)?;
    match set_target(&mut cx.rt.open_roots, &owner_model, set_idx)? {
        SetTarget::Open(set) => set.clear(),
        SetTarget::Handle(set) => set.clear(),
    }
    put_result(o, Ok(Val::UNIT))
}

/// `(owner, set, keep: Vec<bool>) -> Result<(), CollectionError>`.
pub(super) fn set_retain(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let set_idx = list_index(a, 1)?;
    let (owner_model, _) = collection_schema(cx, owner_handle, set_idx, ModelChildKind::Set)?;
    let keep = cx.vec(at(a, 2)?)?;
    let len = read_set(cx, &owner_model, set_idx, false, ModelSet::len)?;
    let rt = &mut *cx.rt;
    let mask = rt.heap.elements(cx.module, keep).ok_or(BAD)?;
    if mask.len() != len {
        return Err(BAD);
    }
    let mut next = 0;
    let mut pred = |_key: &Vec<u8>| {
        let kept = mask.get(next).is_some_and(|v| v.data != 0);
        next += 1;
        kept
    };
    match set_target(&mut rt.open_roots, &owner_model, set_idx)? {
        SetTarget::Open(set) => set.retain(&mut pred),
        SetTarget::Handle(set) => set.retain(&mut pred),
    }
    put_result(o, Ok(Val::UNIT))
}

/// `(owner, set, additional: usize) -> Result<(), CollectionError>`.
pub(super) fn set_reserve(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let set_idx = list_index(a, 1)?;
    let (owner_model, _) = collection_schema(cx, owner_handle, set_idx, ModelChildKind::Set)?;
    let additional = usize_at(a, 2)?;
    let done = match set_target(&mut cx.rt.open_roots, &owner_model, set_idx)? {
        SetTarget::Open(set) => set.reserve(additional),
        SetTarget::Handle(set) => set.reserve(additional),
    };
    put_result(o, done.map(|()| Val::UNIT))
}

/// `(owner, set) -> usize`.
pub(super) fn set_len(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let set_idx = list_index(a, 1)?;
    let (owner_model, _) = collection_schema(cx, owner_handle, set_idx, ModelChildKind::Set)?;
    let len = read_set(cx, &owner_model, set_idx, true, ModelSet::len)?;
    super::put_usize(o, 0, len)
}

/// `(owner, set) -> bool`.
pub(super) fn set_is_empty(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let set_idx = list_index(a, 1)?;
    let (owner_model, _) = collection_schema(cx, owner_handle, set_idx, ModelChildKind::Set)?;
    let empty = read_set(cx, &owner_model, set_idx, true, ModelSet::is_empty)?;
    put(o, 0, Val::bool(empty))
}

/// `(owner, set) -> usize`.
pub(super) fn set_capacity(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let set_idx = list_index(a, 1)?;
    let (owner_model, _) = collection_schema(cx, owner_handle, set_idx, ModelChildKind::Set)?;
    let cap = read_set(cx, &owner_model, set_idx, false, ModelSet::capacity)?;
    super::put_usize(o, 0, cap)
}

/// `(owner, set, key_slots...) -> bool`.
pub(super) fn set_contains(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let set_idx = list_index(a, 1)?;
    let (owner_model, col) = collection_schema(cx, owner_handle, set_idx, ModelChildKind::Set)?;
    let key_vals = a.get(2..).ok_or(BAD)?;
    let mut key_bytes = KeyBuf::new();
    encode_key_buf(cx, col.key_parts(), key_vals, &mut key_bytes)?;
    let contains = read_set(cx, &owner_model, set_idx, true, |set| {
        set.contains(key_bytes.as_slice())
    })?;
    put(o, 0, Val::bool(contains))
}

/// `(owner, set, index: usize) -> Option<K>` (1 + key_slots return slots).
pub(super) fn set_key_at(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let set_idx = list_index(a, 1)?;
    let (owner_model, col) = collection_schema(cx, owner_handle, set_idx, ModelChildKind::Set)?;
    let index = usize_at(a, 2)?;
    let key_bytes = read_set(cx, &owner_model, set_idx, true, |set| {
        let mut found = None;
        let mut i = 0;
        set.for_each(|k| {
            if i == index {
                let mut buf = KeyBuf::new();
                buf.extend_from_slice(k);
                found = Some(buf);
            }
            i += 1;
        });
        found
    })?;
    let Some(bytes) = key_bytes else {
        return super::put_option(o, None);
    };
    let mut vals = Vec::with_capacity(col.key_slots());
    decode_key(cx, col.key_parts(), bytes.as_slice(), &mut vals, cx.scoped)?;
    super::put_option(o, Some(&vals))
}

/// `(owner, set) -> Vec<K>` in sorted key order.
pub(super) fn set_keys(cx: &mut LangCx<'_>, a: &[Val], o: &mut [Val]) -> R {
    let owner_handle = at(a, 0)?;
    let set_idx = list_index(a, 1)?;
    let (owner_model, col) = collection_schema(cx, owner_handle, set_idx, ModelChildKind::Set)?;
    let key_parts = col.key_parts();
    let key_slots = col.key_slots();
    let owns = col.has_string();
    let raw_keys: Vec<Vec<u8>> = read_set(cx, &owner_model, set_idx, true, ModelSet::to_vec)?;
    let mut flat = Vec::with_capacity(raw_keys.len() * key_slots);
    for bytes in &raw_keys {
        if let Err(err) = decode_key(cx, key_parts, bytes, &mut flat, false) {
            if owns {
                for v in flat {
                    if v.as_string_slot().is_ok() {
                        cx.rt.drop_value(cx.module, v);
                    }
                }
            }
            return Err(err);
        }
    }
    let elem_slots = u16::try_from(key_slots).map_err(|_| BAD)?;
    let vec_handle = alloc_vec_from_slots(cx, elem_slots, owns, &flat)?;
    put(o, 0, vec_handle)
}
