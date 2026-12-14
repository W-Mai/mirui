//! Bidirectional mirroring service: X-Ray overlays, real ECS layout snapshots,
//! live VM `Model` delta sync, and remote/device pointer bridging.

mod layout;
mod val;

use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::RefCell;

use mirui::app::{App, RendererFactory};
use mirui::ecs::World;
use mirui::surface::{InputEvent, PointerKind, Surface};
use mirui::types::Fixed;
use mirvm::{ModelSlotId, ModuleId, VmRuntime};

use self::layout::collect_layout_nodes;
use self::val::{vm_val_to_wire, wire_val_to_vm};
use super::channel::DeviceTx;
use super::{LiveLimits, LivePollReport, LiveXray};
use crate::wire::{
    DeviceLayoutNode, FrameHeader, LiveLink, ModelDelta, Pointer, PointerEventKind, QueryLayout,
    QueryModels, SetModelField, SetXray, StatusCode, WireMessage, WireReader, XrayState,
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct CachedField {
    slot: u32,
    field_idx: u16,
    val_bits: u64,
}

pub(crate) struct MirrorService {
    xray_shared: Rc<RefCell<XrayState>>,
    cached_models: Vec<CachedField>,
    last_model_sync_ms: u64,
    layout_scratch: Vec<DeviceLayoutNode>,
}

impl MirrorService {
    pub(crate) fn new() -> Self {
        Self {
            xray_shared: Rc::new(RefCell::new(XrayState::empty())),
            cached_models: Vec::new(),
            last_model_sync_ms: 0,
            layout_scratch: Vec::new(),
        }
    }

    pub(crate) fn xray_shared(&self) -> Rc<RefCell<XrayState>> {
        Rc::clone(&self.xray_shared)
    }

    pub(crate) fn xray_enabled(&self) -> bool {
        self.xray_shared.borrow().enabled()
    }

    pub(crate) fn seed_model_cache(&mut self, world: &World, active_module: Option<ModuleId>) {
        self.cached_models.clear();
        let (Some(mid), Some(rt)) = (active_module, world.resource::<VmRuntime>()) else {
            return;
        };
        for slot in rt.inspect_module_models(mid) {
            for field in slot.fields {
                if vm_val_to_wire(field.value).is_some() {
                    self.cached_models.push(CachedField {
                        slot: slot.slot.0,
                        field_idx: field.index,
                        val_bits: field.value.to_bits(),
                    });
                }
            }
        }
    }

    pub(crate) fn maybe_sync_models<L: LiveLink>(
        &mut self,
        world: &World,
        tx: &mut DeviceTx<'_, L>,
        active_module: Option<ModuleId>,
        now_ms: u64,
        limits: &LiveLimits,
    ) -> u16 {
        if limits.model_sync_interval_ms == 0
            || now_ms.saturating_sub(self.last_model_sync_ms)
                < u64::from(limits.model_sync_interval_ms)
        {
            return 0;
        }
        self.last_model_sync_ms = now_ms;
        self.sync_model_deltas(world, tx, active_module, false)
    }

    pub(crate) fn handle<B: Surface, F: RendererFactory<B>, L: LiveLink>(
        &mut self,
        app: &mut App<B, F>,
        tx: &mut DeviceTx<'_, L>,
        hdr: FrameHeader<'_>,
        active_module: Option<ModuleId>,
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
                            x: fx,
                            y: fy,
                        },
                    };
                    app.send_input(ev);
                    app.update_tick();
                    report.force_full_render = true;
                }
                true
            }
            SetModelField::ID => {
                if let Some(msg) = SetModelField::decode_body(&mut r) {
                    let existing_tag = app
                        .world
                        .resource::<VmRuntime>()
                        .and_then(|rt| rt.get_model_slot(ModelSlotId(msg.slot)))
                        .and_then(|ms| ms.fields.get(usize::from(msg.field_idx)))
                        .and_then(|f| f.value.tag_enum());
                    let status = match wire_val_to_vm(msg.value, existing_tag) {
                        Some(val)
                            if VmRuntime::set_model_field(
                                &mut app.world,
                                ModelSlotId(msg.slot),
                                msg.field_idx,
                                val,
                            )
                            .is_ok() =>
                        {
                            self.record_cached_field(msg.slot, msg.field_idx, val.to_bits());
                            let _ = app.prepare_text_layout();
                            app.update_tick();
                            report.force_full_render = true;
                            StatusCode::Ok
                        }
                        Some(_) => StatusCode::VmError,
                        None => StatusCode::InvalidPayload,
                    };
                    tx.ack(hdr.seq, SetModelField::ID, status, msg.slot);
                }
                true
            }
            QueryLayout::ID => {
                self.layout_scratch.clear();
                let (vp_w, vp_h) = app.viewport().logical_size();
                if let Some(root) = app.root {
                    collect_layout_nodes(&app.world, root, &mut self.layout_scratch);
                }
                if let Err(status) = tx.send_layout_pages(hdr.seq, vp_w, vp_h, &self.layout_scratch)
                {
                    tx.ack(hdr.seq, QueryLayout::ID, status, 0);
                }
                true
            }
            QueryModels::ID => {
                self.sync_model_deltas(&app.world, tx, active_module, true);
                tx.ack(hdr.seq, QueryModels::ID, StatusCode::Ok, 0);
                true
            }
            _ => false,
        }
    }

    fn record_cached_field(&mut self, slot: u32, field_idx: u16, val_bits: u64) {
        if let Some(entry) = self
            .cached_models
            .iter_mut()
            .find(|e| e.slot == slot && e.field_idx == field_idx)
        {
            entry.val_bits = val_bits;
        } else {
            self.cached_models.push(CachedField {
                slot,
                field_idx,
                val_bits,
            });
        }
    }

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
        for slot in rt.inspect_module_models(mid) {
            for field in slot.fields {
                let Some(value) = vm_val_to_wire(field.value) else {
                    continue;
                };
                let bits = field.value.to_bits();
                let changed = if let Some(entry) = self
                    .cached_models
                    .iter_mut()
                    .find(|e| e.slot == slot.slot.0 && e.field_idx == field.index)
                {
                    let diff = entry.val_bits != bits;
                    entry.val_bits = bits;
                    diff
                } else {
                    self.cached_models.push(CachedField {
                        slot: slot.slot.0,
                        field_idx: field.index,
                        val_bits: bits,
                    });
                    true
                };
                if force_all || changed {
                    tx.send(
                        0,
                        &ModelDelta {
                            slot: slot.slot.0,
                            field_idx: field.index,
                            value,
                        },
                    );
                    sent = sent.saturating_add(1);
                }
            }
        }
        sent
    }
}
