//! Bidirectional mirroring service: X-Ray overlays, real ECS layout snapshots,
//! live VM `Model` delta sync, and remote/device pointer bridging.

mod layout;
#[cfg(feature = "vm")]
mod val;

use alloc::rc::Rc;
#[cfg(feature = "vm")]
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;

use mirui::app::{App, RendererFactory};
#[cfg(feature = "vm")]
use mirui::ecs::World;
use mirui::surface::{InputEvent, PointerKind, Surface};
use mirui::types::Fixed;
#[cfg(feature = "vm")]
use mirvm::inspect::{
    HostEditError, HostFieldEdit, ModelEditOp, ModelEditTarget, ScalarInput, is_host_model_slot,
    string_field_fingerprint,
};
#[cfg(feature = "vm")]
use mirvm::val::{HandleKind, ValTag};
#[cfg(feature = "vm")]
use mirvm::{ModelSlotId, ModuleId, Val, VmRuntime};

use self::layout::collect_layout_nodes;
#[cfg(feature = "vm")]
use self::val::{
    WireScratch, field_fingerprint, host_val_to_wire, is_wire_mirrorable, vm_val_to_wire,
    wire_val_to_vm,
};
use super::aot_models::AotModelRegistry;
use super::channel::DeviceTx;
use super::{LiveLimits, LivePollReport, LiveXray, ModelSyncMode};
use crate::wire::{
    DeviceLayoutNode, FrameHeader, LiveLink, Pointer, PointerEventKind, QueryLayout,
    QueryModelSchema, QueryModels, SetModelField, SetXray, StatusCode, WireMessage, WireReader,
    XrayState,
};
#[cfg(feature = "vm")]
use crate::wire::{ModelDelta, WireVal};

#[cfg(feature = "vm")]
#[derive(Clone, Copy, PartialEq, Eq)]
struct CachedField {
    slot: u32,
    field_idx: u16,
    val_bits: u64,
}

pub(crate) struct MirrorService {
    xray_shared: Rc<RefCell<XrayState>>,
    #[cfg(feature = "vm")]
    cached_models: Vec<CachedField>,
    #[cfg(feature = "vm")]
    host_str_scratch: String,
    last_model_sync_ms: u64,
    input_sync_until_ms: u64,
    local_input_pending: bool,
    pending_input_step: bool,
    layout_scratch: Vec<DeviceLayoutNode>,
}

impl MirrorService {
    pub(crate) fn new() -> Self {
        Self {
            xray_shared: Rc::new(RefCell::new(XrayState::empty())),
            #[cfg(feature = "vm")]
            cached_models: Vec::new(),
            #[cfg(feature = "vm")]
            host_str_scratch: String::new(),
            last_model_sync_ms: 0,
            input_sync_until_ms: 0,
            local_input_pending: false,
            pending_input_step: false,
            layout_scratch: Vec::new(),
        }
    }

    pub(crate) fn take_pending_input_step(&mut self) -> bool {
        core::mem::take(&mut self.pending_input_step)
    }

    pub(crate) fn mark_local_input_pending(&mut self) {
        self.local_input_pending = true;
    }

    pub(crate) fn notify_local_input(&mut self, now_ms: u64, limits: &LiveLimits) {
        self.local_input_pending = false;
        if let ModelSyncMode::OnInput { window_ms, .. } = limits.model_sync {
            let until = now_ms.saturating_add(u64::from(window_ms));
            self.input_sync_until_ms = self.input_sync_until_ms.max(until);
        }
    }

    pub(crate) fn xray_shared(&self) -> Rc<RefCell<XrayState>> {
        Rc::clone(&self.xray_shared)
    }

    pub(crate) fn xray_enabled(&self) -> bool {
        self.xray_shared.borrow().enabled()
    }

    #[cfg(feature = "vm")]
    pub(crate) fn seed_model_cache(&mut self, world: &World, active_module: Option<ModuleId>) {
        self.cached_models.clear();
        let (Some(mid), Some(rt)) = (active_module, world.resource::<VmRuntime>()) else {
            return;
        };
        for (field, _) in model_fields(rt, mid) {
            self.cached_models.push(field);
        }
        if rt.has_native_host_models() {
            rt.visit_host_model_fields(
                world,
                mid,
                &mut self.host_str_scratch,
                |slot, field_idx, val_bits, _| {
                    record_cached_field(
                        &mut self.cached_models,
                        CachedField {
                            slot: slot.0,
                            field_idx,
                            val_bits,
                        },
                    );
                },
            );
        }
    }

    pub(crate) fn maybe_sync_models<L: LiveLink>(
        &mut self,
        #[cfg(feature = "vm")] world: &World,
        aot_models: &mut AotModelRegistry,
        tx: &mut DeviceTx<'_, L>,
        #[cfg(feature = "vm")] active_module: Option<ModuleId>,
        now_ms: u64,
        limits: &LiveLimits,
    ) -> u16 {
        let interval_ms = match limits.model_sync {
            ModelSyncMode::Disabled => {
                self.local_input_pending = false;
                return 0;
            }
            ModelSyncMode::Periodic(interval_ms) => {
                self.local_input_pending = false;
                interval_ms
            }
            ModelSyncMode::OnInput {
                interval_ms,
                window_ms,
            } => {
                if self.local_input_pending {
                    self.local_input_pending = false;
                    let until = now_ms.saturating_add(u64::from(window_ms));
                    self.input_sync_until_ms = self.input_sync_until_ms.max(until);
                }
                if now_ms > self.input_sync_until_ms {
                    return 0;
                }
                interval_ms
            }
        };
        if interval_ms == 0
            || now_ms.saturating_sub(self.last_model_sync_ms) < u64::from(interval_ms)
        {
            return 0;
        }
        self.last_model_sync_ms = now_ms;
        let sent = aot_models.sync_deltas(tx, false);
        #[cfg(feature = "vm")]
        let sent = sent.saturating_add(self.sync_model_deltas(world, tx, active_module, false));
        sent
    }

    pub(crate) fn handle<B: Surface, F: RendererFactory<B>, L: LiveLink>(
        &mut self,
        app: &mut App<B, F>,
        aot_models: &mut AotModelRegistry,
        tx: &mut DeviceTx<'_, L>,
        hdr: FrameHeader<'_>,
        #[cfg(feature = "vm")] active_module: Option<ModuleId>,
        report: &mut LivePollReport,
    ) -> bool {
        let mut r = WireReader::new(hdr.body);
        match hdr.msg_id {
            SetXray::ID => {
                if let Some(msg) = SetXray::decode_body(&mut r) {
                    let next = msg.0.to_state();
                    if *self.xray_shared.borrow() != next {
                        *self.xray_shared.borrow_mut() = next;
                        if let Some(res) = app.world.resource_mut::<LiveXray>() {
                            res.0 = next;
                        }
                        report.force_full_render = true;
                    }
                }
                true
            }
            Pointer::ID => {
                if let Some(msg) = Pointer::decode_body(&mut r) {
                    let fx = Fixed::from_int(i32::from(msg.x));
                    let fy = Fixed::from_int(i32::from(msg.y));
                    let ev = match msg.kind {
                        PointerEventKind::Down => InputEvent::PointerDown {
                            kind: PointerKind::Touch,
                            id: 0,
                            button: mirui::surface::PointerButton::Primary,
                            x: fx,
                            y: fy,
                        },
                        PointerEventKind::Move => InputEvent::PointerMove {
                            kind: PointerKind::Touch,
                            id: 0,
                            x: fx,
                            y: fy,
                        },
                        PointerEventKind::Up => InputEvent::PointerUp {
                            kind: PointerKind::Touch,
                            id: 0,
                            button: mirui::surface::PointerButton::Primary,
                            x: fx,
                            y: fy,
                        },
                    };
                    app.send_input(ev);
                    self.pending_input_step = true;
                    self.local_input_pending = true;
                }
                true
            }
            SetModelField::ID => {
                if let Some(msg) = SetModelField::decode_body(&mut r) {
                    if aot_models.owns_slot(msg.slot) {
                        let status = aot_models.set_field(msg.slot, msg.field_idx, msg.value);
                        if status == StatusCode::Ok {
                            let _ = app.prepare_text_layout();
                            app.update_tick();
                            report.force_full_render = true;
                        }
                        tx.ack(hdr.seq, SetModelField::ID, status, msg.slot);
                        return true;
                    }
                    #[cfg(feature = "vm")]
                    {
                        let slot_id = ModelSlotId(msg.slot);
                        let is_host = is_host_model_slot(slot_id);
                        let status = if is_host {
                            apply_remote_host_field_edit(
                                &mut app.world,
                                active_module,
                                slot_id,
                                msg.field_idx,
                                msg.value,
                            )
                        } else {
                            apply_remote_field_edit(
                                app,
                                active_module,
                                msg.slot,
                                msg.field_idx,
                                msg.value,
                                self,
                            )
                        };
                        if status == StatusCode::Ok {
                            let _ = app.prepare_text_layout();
                            app.update_tick();
                            report.force_full_render = true;
                        }
                        tx.ack(hdr.seq, SetModelField::ID, status, msg.slot);
                        if is_host
                            && matches!(
                                status,
                                StatusCode::Ok
                                    | StatusCode::Unsupported
                                    | StatusCode::InvalidPayload
                            )
                        {
                            self.reconcile_host_field_after_edit(
                                &app.world,
                                tx,
                                slot_id,
                                msg.field_idx,
                                msg.value,
                            );
                        }
                    }
                    #[cfg(not(feature = "vm"))]
                    {
                        tx.ack(hdr.seq, SetModelField::ID, StatusCode::NotFound, msg.slot);
                    }
                }
                true
            }
            QueryLayout::ID => {
                self.layout_scratch.clear();
                let (vp_w, vp_h) = app.viewport().logical_size();
                if let Some(root) = app.root() {
                    collect_layout_nodes(&app.world, root, &mut self.layout_scratch);
                }
                if let Err(status) = tx.send_layout_pages(hdr.seq, vp_w, vp_h, &self.layout_scratch)
                {
                    tx.ack(hdr.seq, QueryLayout::ID, status, 0);
                }
                true
            }
            QueryModels::ID => {
                aot_models.sync_deltas(tx, true);
                #[cfg(feature = "vm")]
                self.sync_model_deltas(&app.world, tx, active_module, true);
                tx.ack(hdr.seq, QueryModels::ID, StatusCode::Ok, 0);
                true
            }
            QueryModelSchema::ID => {
                match QueryModelSchema::decode_body(&mut r) {
                    Some(query) => aot_models.send_schema_page(tx, hdr.seq, query),
                    None => tx.ack(hdr.seq, QueryModelSchema::ID, StatusCode::InvalidPayload, 0),
                }
                true
            }
            _ => false,
        }
    }

    #[cfg(feature = "vm")]
    fn record_cached_field(&mut self, field: CachedField) -> bool {
        record_cached_field(&mut self.cached_models, field)
    }

    #[cfg(feature = "vm")]
    fn sync_model_deltas<L: LiveLink>(
        &mut self,
        world: &World,
        tx: &mut DeviceTx<'_, L>,
        active_module: Option<ModuleId>,
        force_all: bool,
    ) -> u16 {
        let (Some(mid), Some(rt)) = (active_module, world.resource::<VmRuntime>()) else {
            return 0;
        };
        let mut sent = 0u16;
        let mut scratch = WireScratch::new();
        for (field, raw_val) in model_fields(rt, mid) {
            if (record_cached_field(&mut self.cached_models, field) || force_all)
                && let Some(value) = vm_val_to_wire(rt, raw_val, &mut scratch)
            {
                tx.send(
                    0,
                    &ModelDelta {
                        slot: field.slot,
                        field_idx: field.field_idx,
                        value,
                    },
                );
                sent = sent.saturating_add(1);
            }
        }
        if rt.has_native_host_models() {
            rt.visit_host_model_fields(
                world,
                mid,
                &mut self.host_str_scratch,
                |slot, field_idx, val_bits, host_val| {
                    let cached = CachedField {
                        slot: slot.0,
                        field_idx,
                        val_bits,
                    };
                    if (record_cached_field(&mut self.cached_models, cached) || force_all)
                        && let Some(value) = host_val_to_wire(host_val, &mut scratch)
                    {
                        tx.send(
                            0,
                            &ModelDelta {
                                slot: slot.0,
                                field_idx,
                                value,
                            },
                        );
                        sent = sent.saturating_add(1);
                    }
                },
            );
        }
        sent
    }

    #[cfg(feature = "vm")]
    fn reconcile_host_field_after_edit<L: LiveLink>(
        &mut self,
        world: &World,
        tx: &mut DeviceTx<'_, L>,
        slot: ModelSlotId,
        field_idx: u16,
        requested: WireVal<'_>,
    ) {
        let Some(rt) = world.resource::<VmRuntime>() else {
            return;
        };
        let mut scratch = WireScratch::new();
        rt.read_host_model_field(
            world,
            slot,
            field_idx,
            &mut self.host_str_scratch,
            |val_bits, host_val| {
                record_cached_field(
                    &mut self.cached_models,
                    CachedField {
                        slot: slot.0,
                        field_idx,
                        val_bits,
                    },
                );
                if let Some(actual) = host_val_to_wire(host_val, &mut scratch)
                    && actual != requested
                {
                    tx.send(
                        0,
                        &ModelDelta {
                            slot: slot.0,
                            field_idx,
                            value: actual,
                        },
                    );
                }
            },
        );
    }
}

#[cfg(feature = "vm")]
fn apply_remote_host_field_edit(
    world: &mut World,
    active_module: Option<ModuleId>,
    slot: ModelSlotId,
    field_idx: u16,
    wire_val: WireVal<'_>,
) -> StatusCode {
    let Some(mid) = active_module else {
        return StatusCode::NotFound;
    };
    let edit = match wire_val {
        WireVal::Bool(b) => HostFieldEdit::Scalar(ScalarInput::Bool(b)),
        WireVal::I32(n) => HostFieldEdit::Scalar(ScalarInput::Signed(i64::from(n))),
        WireVal::FixedBits(bits) => HostFieldEdit::Scalar(ScalarInput::FixedBits(bits)),
        WireVal::Str(s) => HostFieldEdit::Str(s),
    };
    match VmRuntime::edit_host_model_field(world, mid, slot, field_idx, edit) {
        Ok(()) => StatusCode::Ok,
        Err(HostEditError::NotFound) => StatusCode::NotFound,
        Err(HostEditError::InvalidPayload) => StatusCode::InvalidPayload,
        Err(HostEditError::ReadOnly) => StatusCode::Unsupported,
        Err(HostEditError::VmError) => StatusCode::VmError,
    }
}

#[cfg(feature = "vm")]
fn record_cached_field(cache: &mut Vec<CachedField>, field: CachedField) -> bool {
    if let Some(entry) = cache
        .iter_mut()
        .find(|e| e.slot == field.slot && e.field_idx == field.field_idx)
    {
        let changed = field.val_bits != entry.val_bits;
        *entry = field;
        changed
    } else {
        cache.push(field);
        true
    }
}

#[cfg(feature = "vm")]
fn apply_remote_field_edit<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    active_module: Option<ModuleId>,
    slot: u32,
    field_idx: u16,
    wire_val: WireVal<'_>,
    mirror: &mut MirrorService,
) -> StatusCode {
    let slot_id = ModelSlotId(slot);
    let existing = app
        .world
        .resource::<VmRuntime>()
        .and_then(|rt| rt.get_model_slot(slot_id))
        .and_then(|ms| ms.fields.get(usize::from(field_idx)))
        .map(|f| f.value);

    // Route mutable `String` (`StringSlot` / `ConstStr`) edits through `VmRuntime::edit_model`
    // so strings mutate in-place without leaking string slots and notify `DynModel` + `#[persist]`.
    if let (Some(mid), WireVal::Str(text), Some(prev)) = (active_module, wire_val, existing)
        && (matches!(prev.tag_enum(), Some(ValTag::ConstStr))
            || (prev.tag == ValTag::Handle as u8 && prev.aux == HandleKind::StringSlot as u8))
    {
        let target = ModelEditTarget::slot_offset(slot_id, None, field_idx);
        return match VmRuntime::edit_model(
            &mut app.world,
            mid,
            &target,
            ModelEditOp::SetString(String::from(text)),
        ) {
            Ok(_) => {
                mirror.record_cached_field(CachedField {
                    slot,
                    field_idx,
                    val_bits: string_field_fingerprint(text),
                });
                StatusCode::Ok
            }
            Err(_) => StatusCode::VmError,
        };
    }

    match wire_val_to_vm(wire_val, existing) {
        Some(val)
            if VmRuntime::set_model_field(&mut app.world, slot_id, field_idx, val).is_ok() =>
        {
            mirror.record_cached_field(CachedField {
                slot,
                field_idx,
                val_bits: val.to_bits(),
            });
            StatusCode::Ok
        }
        Some(_) => StatusCode::VmError,
        None => StatusCode::InvalidPayload,
    }
}

// Inspect the live slots directly with zero heap allocations. A sync only needs
// mirrorable scalar/string values and their original indices.
#[cfg(feature = "vm")]
fn model_fields(rt: &VmRuntime, mid: ModuleId) -> impl Iterator<Item = (CachedField, Val)> + '_ {
    rt.module_model_slots(mid)
        .unwrap_or_default()
        .iter()
        .copied()
        .flat_map(move |id| {
            rt.get_model_slot(id)
                .into_iter()
                .flat_map(|slot| slot.fields.iter().enumerate())
                .filter_map(move |(idx, field)| {
                    if !is_wire_mirrorable(rt, field.value) {
                        return None;
                    }
                    Some((
                        CachedField {
                            slot: id.0,
                            field_idx: idx as u16,
                            val_bits: field_fingerprint(rt, field.value),
                        },
                        field.value,
                    ))
                })
        })
}
