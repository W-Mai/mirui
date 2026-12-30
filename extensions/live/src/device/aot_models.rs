//! Zero-VM opt-in AOT [`InspectModel`] registry and self-describing schema streamer.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use mirui::core::model::{InspectError, InspectModel, InspectVal};

use super::channel::DeviceTx;
use crate::wire::{
    AOT_MODEL_SLOT_BASE, LiveLink, ModelDelta, ModelSchemaPage, QueryModelSchema, StatusCode,
    WireMessage, WireVal, WireWriter, encode_message,
};

struct RegisteredAotModel {
    slot: u32,
    name: &'static str,
    model: Box<dyn InspectModel>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CachedAotField {
    slot: u32,
    field_idx: u16,
    fingerprint: u64,
}

pub(crate) struct AotModelRegistry {
    models: Vec<RegisteredAotModel>,
    cache: Vec<CachedAotField>,
    scratch: String,
    schema_bytes: Vec<u8>,
    schema_dirty: bool,
}

impl AotModelRegistry {
    pub(crate) fn new() -> Self {
        Self {
            models: Vec::new(),
            cache: Vec::new(),
            scratch: String::new(),
            schema_bytes: Vec::new(),
            schema_dirty: true,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.models.is_empty()
    }

    pub(crate) fn register(&mut self, name: &'static str, model: impl InspectModel) -> u32 {
        let idx = self.models.len() as u32;
        let slot = AOT_MODEL_SLOT_BASE.saturating_add(idx);
        let label = if name.is_empty() {
            model.type_name()
        } else {
            name
        };
        self.models.push(RegisteredAotModel {
            slot,
            name: label,
            model: Box::new(model),
        });
        self.schema_dirty = true;
        slot
    }

    pub(crate) fn owns_slot(&self, slot: u32) -> bool {
        slot >= AOT_MODEL_SLOT_BASE
            && self
                .models
                .get((slot - AOT_MODEL_SLOT_BASE) as usize)
                .is_some()
    }

    pub(crate) fn set_field(
        &mut self,
        slot: u32,
        field_idx: u16,
        wire_val: WireVal<'_>,
    ) -> StatusCode {
        let Some(entry) = slot
            .checked_sub(AOT_MODEL_SLOT_BASE)
            .and_then(|idx| self.models.get(idx as usize))
        else {
            return StatusCode::NotFound;
        };
        let inspect_val = match wire_val {
            WireVal::Bool(b) => InspectVal::Bool(b),
            WireVal::I32(n) => InspectVal::I32(n),
            WireVal::FixedBits(bits) => InspectVal::FixedBits(bits),
            WireVal::Str(s) => InspectVal::Str(s),
        };
        match entry.model.write_field(field_idx, inspect_val) {
            Ok(()) => {
                if let Some(val) = entry.model.read_field(field_idx, &mut self.scratch) {
                    let fp = fingerprint_inspect_val(val);
                    record_cached(
                        &mut self.cache,
                        CachedAotField {
                            slot,
                            field_idx,
                            fingerprint: fp,
                        },
                    );
                }
                StatusCode::Ok
            }
            Err(InspectError::NotFound) => StatusCode::NotFound,
            Err(InspectError::InvalidType) => StatusCode::InvalidPayload,
            Err(InspectError::ReadOnly) => StatusCode::Unsupported,
            Err(InspectError::Unavailable) => StatusCode::NotFound,
        }
    }

    pub(crate) fn sync_deltas<L: LiveLink>(
        &mut self,
        tx: &mut DeviceTx<'_, L>,
        force_all: bool,
    ) -> u16 {
        let mut sent = 0u16;
        for entry in &self.models {
            let count = entry.model.field_count();
            for field_idx in 0..count {
                let Some(val) = entry.model.read_field(field_idx, &mut self.scratch) else {
                    continue;
                };
                let fp = fingerprint_inspect_val(val);
                let changed = record_cached(
                    &mut self.cache,
                    CachedAotField {
                        slot: entry.slot,
                        field_idx,
                        fingerprint: fp,
                    },
                );
                if changed || force_all {
                    let wire_val = match val {
                        InspectVal::Bool(b) => WireVal::Bool(b),
                        InspectVal::I32(n) => WireVal::I32(n),
                        InspectVal::FixedBits(bits) => WireVal::FixedBits(bits),
                        InspectVal::Str(s) => WireVal::Str(s),
                    };
                    tx.send(
                        0,
                        &ModelDelta {
                            slot: entry.slot,
                            field_idx,
                            value: wire_val,
                        },
                    );
                    sent = sent.saturating_add(1);
                }
            }
        }
        sent
    }

    pub(crate) fn send_schema_page<L: LiveLink>(
        &mut self,
        tx: &mut DeviceTx<'_, L>,
        req_seq: u16,
        query: QueryModelSchema,
    ) {
        if self.schema_dirty {
            self.rebuild_schema();
            self.schema_dirty = false;
        }
        let total = self.schema_bytes.len();
        let offset = query.offset as usize;
        if offset > total {
            tx.ack(req_seq, QueryModelSchema::ID, StatusCode::InvalidPayload, 0);
            return;
        }
        let data_ref = &self.schema_bytes;
        let res = tx.send_encoded(|buf| {
            let max_data = buf.len().saturating_sub(ModelSchemaPage::HEADER);
            if max_data == 0 && offset < total {
                return Err(StatusCode::TooLarge);
            }
            let end = offset.saturating_add(max_data).min(total);
            let page = ModelSchemaPage {
                offset: offset as u32,
                total: total as u32,
                eof: end == total,
                data: &data_ref[offset..end],
            };
            encode_message(req_seq, &page, buf).ok_or(StatusCode::TooLarge)
        });
        if let Err(status) = res {
            tx.ack(req_seq, QueryModelSchema::ID, status, 0);
        }
    }

    fn rebuild_schema(&mut self) {
        // Compute exact byte length first so we allocate once with exact capacity.
        let mut cap = 2usize;
        for entry in &self.models {
            cap += 4 + 1 + entry.name.len().min(64) + 2;
            for idx in 0..entry.model.field_count() {
                if let Some(info) = entry.model.field_info(idx) {
                    cap += 1 + info.name.len().min(64) + 2;
                } else {
                    // Empty placeholder field: str_u8("") (1 B) + kind (1 B) + writable (1 B).
                    cap += 3;
                }
            }
        }
        self.schema_bytes.clear();
        self.schema_bytes.resize(cap, 0);
        let written = {
            let mut w = WireWriter::new(&mut self.schema_bytes);
            let _ = w.u16(u16::try_from(self.models.len()).unwrap_or(u16::MAX));
            for entry in &self.models {
                let _ = w.u32(entry.slot);
                let _ = w.str_u8(entry.name, 64);
                let count = entry.model.field_count();
                let _ = w.u16(count);
                for idx in 0..count {
                    if let Some(info) = entry.model.field_info(idx) {
                        let _ = w.str_u8(info.name, 64);
                        let _ = w.u8(info.kind as u8);
                        let _ = w.bool(info.writable);
                    } else {
                        let _ = w.str_u8("", 64);
                        let _ = w.u8(0);
                        let _ = w.bool(false);
                    }
                }
            }
            w.finish()
        };
        self.schema_bytes.truncate(written);
    }
}

fn record_cached(cache: &mut Vec<CachedAotField>, field: CachedAotField) -> bool {
    if let Some(entry) = cache
        .iter_mut()
        .find(|e| e.slot == field.slot && e.field_idx == field.field_idx)
    {
        let changed = entry.fingerprint != field.fingerprint;
        *entry = field;
        changed
    } else {
        cache.push(field);
        true
    }
}

fn fingerprint_inspect_val(val: InspectVal<'_>) -> u64 {
    match val {
        InspectVal::Bool(b) => (1u64 << 56) | u64::from(b),
        InspectVal::I32(n) => (2u64 << 56) | u64::from(n as u32),
        InspectVal::FixedBits(bits) => (3u64 << 56) | u64::from(bits as u32),
        InspectVal::Str(s) => {
            // FNV-1a 64-bit hash with tag discriminator
            let mut h: u64 = 0xcbf2_9ce4_8422_2325;
            for &b in s.as_bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
            h ^ (4u64 << 56)
        }
    }
}
