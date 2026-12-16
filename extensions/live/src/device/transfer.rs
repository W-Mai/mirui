//! Module streaming, watchdog abort, hot-reload, and preview switching service.

mod checkpoint;
mod rx;
mod stage;
mod storage;

use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;
use mirui::core::resource::SharedBytes;

use mirui::app::{App, RendererFactory};
use mirui::core::cache::MaxSize;
use mirui::core::resource::ResourceManager;
use mirui::surface::Surface;
use mirui::ui::despawn_subtree;
use mirvm::{MirvmAppExt, Module, ModuleId, ModuleResourcesPlugin, VmRuntime};

use self::checkpoint::{Checkpoint, ParkedPackage};
use self::rx::RxTransfer;
use self::stage::{mount_stage_shell, probe_module, scheduled_installs};
use super::appearance::AppearanceService;
use super::channel::DeviceTx;
use super::mirror::MirrorService;
use super::{LiveLimits, LivePollReport};
use crate::wire::{
    FrameHeader, LiveLink, ModuleAbort, ModuleBegin, ModuleChunk, ModuleCommit, ModuleStatus,
    SelectPreview, StatusCode, TransferId, WireMessage, WireReader,
};

/// Only the last request and its small answer are retained. Replaying a
/// commit can never re-run application code, even if its reply was lost.
struct Receipt {
    preview: u16,
    dark: bool,
    theme: String,
    result: Result<(String, u16), String>,
}

impl Receipt {
    fn matches(&self, msg: ModuleCommit<'_>) -> bool {
        self.preview == msg.preview_idx && self.dark == msg.dark && self.theme == msg.theme
    }

    fn send<L: LiveLink>(
        &self,
        tx: &mut DeviceTx<'_, L>,
        seq: u16,
        transfer: TransferId,
        free_heap: u32,
    ) {
        match &self.result {
            Ok((target, count)) => tx.send(
                seq,
                &ModuleStatus {
                    transfer,
                    ok: true,
                    load_ms: 0,
                    free_heap,
                    preview_count: *count,
                    msg: target,
                },
            ),
            Err(err) => send_err(tx, seq, transfer, free_heap, err),
        }
    }
}

pub(crate) struct TransferService {
    default_token: String,
    pending_token: Rc<RefCell<String>>,
    pending_mirx: Rc<RefCell<Option<SharedBytes>>>,
    sync_outcome: Rc<RefCell<Option<Result<ModuleId, String>>>>,
    rx: RxTransfer,
    transfer: TransferId,
    chunk_limit: u16,
    receipt: Option<Receipt>,
    active_token: String,
    active_module_id: Option<ModuleId>,
    active_target: Option<String>,
    suspended: Option<Checkpoint>,
    parked: Option<ParkedPackage>,
    current_mirx: Option<SharedBytes>,
    reloads: u16,
}

impl TransferService {
    pub(crate) fn new() -> Self {
        Self {
            default_token: String::from("playground"),
            pending_token: Rc::new(RefCell::new(String::from("playground"))),
            pending_mirx: Rc::new(RefCell::new(None)),
            sync_outcome: Rc::new(RefCell::new(None)),
            rx: RxTransfer::new(),
            transfer: TransferId::default(),
            chunk_limit: 0,
            receipt: None,
            active_token: String::from("playground"),
            active_module_id: None,
            active_target: None,
            suspended: None,
            parked: None,
            current_mirx: None,
            reloads: 0,
        }
    }

    pub(crate) fn set_storage<S>(&mut self, store: S, ram_limit: usize)
    where
        S: mirui::core::storage::Storage + mirui::core::storage::StreamingStorage + 'static,
        S::Snapshot: AsRef<[u8]> + mirui::core::threading::Share,
    {
        self.rx
            .set_storage(storage::MappedStorage::new(store), ram_limit);
    }

    pub(crate) fn set_default_token(&mut self, token: String) {
        *self.pending_token.borrow_mut() = token.clone();
        self.active_token = token.clone();
        self.default_token = token;
    }

    pub(crate) fn is_active(&self) -> bool {
        self.rx.is_active()
    }

    pub(crate) fn active_module_id(&self) -> Option<ModuleId> {
        self.active_module_id
    }

    pub(crate) fn reloads(&self) -> u16 {
        self.reloads
    }

    pub(crate) fn current_mirx_bytes(&self) -> u32 {
        self.current_mirx
            .as_ref()
            .map_or(0, |package| package.as_slice().len() as u32)
    }

    pub(crate) fn attach_plugin<B: Surface, F: RendererFactory<B>>(
        &self,
        app: &mut App<B, F>,
        max_bytes: usize,
        profile: mirvm::NativeProfile,
    ) {
        let token_cell = Rc::clone(&self.pending_token);
        let loader_buf = Rc::clone(&self.pending_mirx);
        let observed_token = Rc::clone(&self.pending_token);
        let observed_sync = Rc::clone(&self.sync_outcome);

        app.add_plugin(
            ModuleResourcesPlugin::from_profile(profile)
                .with_values_budget(MaxSize::Count(1))
                .with_probes_budget(MaxSize::Count(4))
                .with_max_source_bytes(max_bytes)
                .with_byte_loader(move |token| {
                    if token != token_cell.borrow().as_str() {
                        return None;
                    }
                    Some(Ok::<_, String>(loader_buf.borrow().as_ref()?.clone()))
                })
                .on_sync(move |event| {
                    if event.token == observed_token.borrow().as_str() {
                        let outcome = match &event.error {
                            Some(err) => Err(err.clone()),
                            None => event
                                .module_id
                                .ok_or_else(|| String::from("Missing module_id")),
                        };
                        *observed_sync.borrow_mut() = Some(outcome);
                    }
                }),
        );
    }

    pub(super) fn new_session(&mut self, session: u32, max_chunk: u16) {
        self.abort_upload();
        self.transfer = TransferId { session, number: 0 };
        self.chunk_limit = max_chunk;
        self.receipt = None;
    }

    pub(super) fn admit(
        &mut self,
        msg: ModuleBegin<'_>,
        limits: &LiveLimits,
    ) -> Result<(), StatusCode> {
        let id = msg.transfer;
        if id.session == 0
            || id.session != self.transfer.session
            || id.number <= self.transfer.number
        {
            return Err(StatusCode::OutOfOrder);
        }
        if msg.total_len == 0 || msg.total_len as usize > limits.max_module_bytes {
            return Err(StatusCode::TooLarge);
        }
        self.transfer = id;
        self.receipt = None;
        Ok(())
    }

    pub(super) fn begin(
        &mut self,
        msg: ModuleBegin<'_>,
        limits: &LiveLimits,
        free: Option<usize>,
        now_ms: u64,
    ) -> StatusCode {
        let token = if msg.token.is_empty() {
            &self.default_token
        } else {
            msg.token
        };
        self.rx
            .begin(
                token,
                msg.total_len as usize,
                msg.crc32,
                limits,
                free,
                now_ms,
            )
            .err()
            .unwrap_or(StatusCode::Ok)
    }

    pub(super) fn suspend(&mut self, world: &mirui::ecs::World) -> bool {
        let Some(mid) = self.active_module_id else {
            return false;
        };
        let Some(snapshot) = Checkpoint::capture(world, mid) else {
            return false;
        };
        self.suspended = Some(snapshot);
        self.active_module_id = None;
        true
    }

    /// After dropping the preview, the heap can have ample free space but
    /// no second module-sized hole. Only borrow an exclusively owned slot.
    pub(super) fn park(&mut self, len: usize, free: Option<usize>, limits: &LiveLimits) -> bool {
        let Some(package) = self.current_mirx.as_ref() else {
            return false;
        };
        if package.buffer_bytes() < len
            || free.is_some_and(|n| n < package.len().saturating_add(limits.min_free_heap_reserve))
        {
            return false;
        }
        let Some(parked) = ParkedPackage::save(package) else {
            return false;
        };
        match self
            .current_mirx
            .take()
            .expect("active package")
            .try_into_vec()
        {
            Ok(buffer) => self.rx.lend(buffer),
            Err(package) => {
                self.current_mirx = Some(package);
                return false;
            }
        }
        self.parked = Some(parked);
        true
    }

    pub(super) fn needs_resume(&self) -> bool {
        self.suspended.is_some() && !self.rx.is_active()
    }

    fn unpark(&mut self) -> Result<(), String> {
        if let Some(parked) = self.parked.take() {
            let buffer = match self.current_mirx.take() {
                Some(bytes) => bytes.try_into_vec().unwrap_or_default(),
                _ => self.rx.return_loan(),
            };
            self.current_mirx = parked.restore(buffer);
            if self.current_mirx.is_none() {
                self.suspended = None;
                return Err(String::from("could not restore suspended package"));
            }
        }
        Ok(())
    }

    pub(super) fn resume<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
        mirror: &mut MirrorService,
        report: &mut LivePollReport,
    ) -> Result<(), String> {
        self.unpark()?;
        let token = self.active_token.clone();
        let target = self
            .active_target
            .clone()
            .ok_or("missing suspended preview")?;
        *self.pending_token.borrow_mut() = token.clone();
        *self.pending_mirx.borrow_mut() = self.current_mirx.clone();
        self.sync_outcome.borrow_mut().take();
        let mid = self
            .mount_or_reload(app, &token, &target, true)
            .inspect_err(|_| {
                // A failed restore must not block the next upload or spin the watchdog.
                self.suspended = None;
            })?;
        self.active_module_id = Some(mid);
        self.finish_mount(app, &token, mid, mirror, report);
        Ok(())
    }

    pub(super) fn abort_upload(&mut self) {
        self.rx.abort();
    }

    pub(crate) fn check_watchdog<L: LiveLink>(
        &mut self,
        tx: &mut DeviceTx<'_, L>,
        now_ms: u64,
        limits: &LiveLimits,
    ) {
        if self.rx.is_stalled(now_ms, limits.transfer_timeout_ms) {
            self.abort_upload();
            tx.log(2, "aborted stalled module transfer (timeout)");
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn handle<B: Surface, F: RendererFactory<B>, L: LiveLink>(
        &mut self,
        app: &mut App<B, F>,
        tx: &mut DeviceTx<'_, L>,
        hdr: FrameHeader<'_>,
        now_ms: u64,
        free_heap: Option<usize>,
        appearance: &mut AppearanceService,
        mirror: &mut MirrorService,
        report: &mut LivePollReport,
    ) -> bool {
        let mut r = WireReader::new(hdr.body);
        match hdr.msg_id {
            ModuleChunk::ID => {
                let Some(msg) = ModuleChunk::decode_body(&mut r) else {
                    tx.ack(hdr.seq, ModuleChunk::ID, StatusCode::InvalidPayload, 0);
                    return true;
                };
                let (status, offset) = if msg.transfer != self.transfer || !self.rx.is_active() {
                    (StatusCode::NotFound, 0)
                } else if msg.data.len() > usize::from(self.chunk_limit) {
                    (StatusCode::TooLarge, self.rx.received())
                } else {
                    match self.rx.write_chunk(msg.offset as usize, msg.data, now_ms) {
                        Ok(n) => (StatusCode::Ok, n),
                        Err(e) => (e, self.rx.received()),
                    }
                };
                tx.ack_transfer(
                    hdr.seq,
                    ModuleChunk::ID,
                    msg.transfer,
                    status,
                    offset as u32,
                );
                true
            }
            ModuleAbort::ID => {
                let Some(msg) =
                    ModuleAbort::decode_body(&mut r).filter(|_| r.remaining().is_empty())
                else {
                    tx.ack(hdr.seq, ModuleAbort::ID, StatusCode::InvalidPayload, 0);
                    return true;
                };
                let status = if msg.transfer == self.transfer && self.rx.is_active() {
                    self.abort_upload();
                    StatusCode::Ok
                } else {
                    StatusCode::NotFound
                };
                tx.ack_transfer(hdr.seq, ModuleAbort::ID, msg.transfer, status, 0);
                true
            }
            ModuleCommit::ID => {
                let free = free_heap.unwrap_or(0) as u32;
                let Some(msg) =
                    ModuleCommit::decode_body(&mut r).filter(|_| r.remaining().is_empty())
                else {
                    send_err(tx, hdr.seq, TransferId::default(), free, "invalid commit");
                    return true;
                };
                let id = msg.transfer;
                if id.session == 0 || id.number == 0 || id != self.transfer {
                    send_err(tx, hdr.seq, id, free, "stale upload");
                } else if let Some(receipt) = &self.receipt {
                    if receipt.matches(msg) {
                        receipt.send(tx, hdr.seq, id, free);
                    } else {
                        send_err(tx, hdr.seq, id, free, "conflicting commit");
                    }
                } else if self.rx.is_active() {
                    let result = self.commit(app, msg, appearance, mirror, report);
                    if result.is_err() {
                        self.abort_upload();
                    }
                    let receipt = Receipt {
                        preview: msg.preview_idx,
                        dark: msg.dark,
                        theme: String::from(msg.theme),
                        result,
                    };
                    receipt.send(tx, hdr.seq, id, free);
                    self.receipt = Some(receipt);
                } else {
                    send_err(tx, hdr.seq, id, free, "no active upload");
                }
                true
            }
            SelectPreview::ID => {
                let Some(msg) =
                    SelectPreview::decode_body(&mut r).filter(|_| r.remaining().is_empty())
                else {
                    tx.ack(hdr.seq, SelectPreview::ID, StatusCode::InvalidPayload, 0);
                    return true;
                };
                let status = if msg.session == 0 || msg.session != self.transfer.session {
                    StatusCode::OutOfOrder
                } else if self.rx.is_active() {
                    StatusCode::Busy
                } else if self.select_preview(app, usize::from(msg.index), appearance, report) {
                    StatusCode::Ok
                } else {
                    StatusCode::NotFound
                };
                tx.ack(hdr.seq, SelectPreview::ID, status, u32::from(msg.index));
                true
            }
            _ => false,
        }
    }

    fn select_preview<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
        index: usize,
        appearance: &AppearanceService,
        report: &mut LivePollReport,
    ) -> bool {
        let Some(mid) = self.active_module_id else {
            return false;
        };
        let Some(pv) = app
            .world
            .resource::<VmRuntime>()
            .and_then(|rt| rt.module_previews(mid).into_iter().nth(index))
        else {
            return false;
        };
        appearance.apply_preview_metadata(app, pv.theme.as_deref(), pv.locale.as_deref());
        let target = format!("{}::{}", self.active_token, pv.fn_name);
        if self.active_target.as_deref() != Some(target.as_str()) {
            mount_stage_shell(app, target.clone());
            self.active_target = Some(target);
        }
        let _ = app.prepare_text_layout();
        app.update_tick();
        report.force_full_render = true;
        true
    }

    fn commit<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
        msg: ModuleCommit<'_>,
        appearance: &mut AppearanceService,
        mirror: &mut MirrorService,
        report: &mut LivePollReport,
    ) -> Result<(String, u16), String> {
        let (token, package) = self
            .rx
            .verify_and_take()
            .map_err(|e| format!("transfer verify failed ({e:?})"))?;
        if self.parked.is_some() {
            // Retain the slot for rollback if the probe or initial mount rejects it.
            self.current_mirx = Some(package.clone());
        }
        let runtime = app
            .world
            .resource::<VmRuntime>()
            .ok_or("VM runtime is unavailable")?;
        let probed = probe_module(runtime, &token, &package, usize::from(msg.preview_idx))?;
        appearance.clear_overrides();
        appearance.apply_theme(app, msg.dark, msg.theme);
        appearance.apply_preview_metadata(app, probed.theme.as_deref(), probed.locale.as_deref());

        let first_mount = self.active_module_id.is_none() || self.active_token != token;
        *self.pending_token.borrow_mut() = token.clone();
        self.sync_outcome.borrow_mut().take();
        *self.pending_mirx.borrow_mut() = Some(package.clone());

        let load_res = self.mount_or_reload(app, &token, &probed.target, first_mount);
        match load_res {
            Ok(mid) => {
                self.parked = None;
                // A suspended preview has no live tree to reuse. Release its
                // package as soon as the candidate mounts, before drawing it.
                if let Some(old) = self.current_mirx.replace(package)
                    && self.suspended.is_none()
                    && let Ok(bytes) = old.try_into_vec()
                {
                    self.rx.recycle(bytes);
                }
                self.active_module_id = Some(mid);
                self.active_target = Some(probed.target.clone());
                self.reloads = self.reloads.saturating_add(1);
                self.finish_mount(app, &token, mid, mirror, report);
                self.active_token = token;

                Ok((probed.target, probed.preview_count))
            }
            Err(err) => Err(err),
        }
    }

    fn finish_mount<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
        token: &str,
        mid: ModuleId,
        mirror: &mut MirrorService,
        report: &mut LivePollReport,
    ) {
        if let Some(saved) = self.suspended.take()
            && self.active_token == token
        {
            saved.restore(&mut app.world, mid);
        }
        let installs: Vec<String> = app
            .world
            .resource::<ResourceManager<Module>>()
            .and_then(|rm| rm.resolve(token).view().map(scheduled_installs))
            .unwrap_or_default();
        for name in installs {
            let _ = app.install_module((mid, name));
        }
        let _ = VmRuntime::install_scheduler_exports(app, mid);
        let _ = app.prepare_text_layout();
        app.update_tick();
        report.force_full_render = true;
        mirror.seed_model_cache(&app.world, Some(mid));
    }

    fn mount_or_reload<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
        token: &str,
        target: &str,
        first_mount: bool,
    ) -> Result<ModuleId, String> {
        if first_mount {
            mount_stage_shell(app, String::from(target));
            app.update_tick();
            self.pending_mirx.borrow_mut().take();
            return self
                .sync_outcome
                .borrow_mut()
                .take()
                .unwrap_or_else(|| Err(String::from("initial mount did not sync")));
        }

        let target_changed = self.active_target.as_deref() != Some(target);
        if target_changed {
            let prev_root = app.root;
            let placeholder = app.spawn_root().id();
            if let Some(old_root) = prev_root
                && old_root != placeholder
            {
                despawn_subtree(&mut app.world, old_root);
            }
            self.active_target = None;
        }
        let res = match app.reload_module_token(token) {
            Ok(()) => {
                app.update_tick();
                self.pending_mirx.borrow_mut().take();
                self.sync_outcome
                    .borrow_mut()
                    .take()
                    .unwrap_or_else(|| Err(String::from("reload did not sync")))
            }
            Err(err) => {
                self.pending_mirx.borrow_mut().take();
                Err(format!("reload token: {err:?}"))
            }
        };
        if res.is_ok() && target_changed {
            mount_stage_shell(app, String::from(target));
            app.update_tick();
        }
        res
    }
}

fn send_err<L: LiveLink>(
    tx: &mut DeviceTx<'_, L>,
    seq: u16,
    transfer: TransferId,
    free_heap: u32,
    msg: &str,
) {
    tx.send(
        seq,
        &ModuleStatus {
            transfer,
            ok: false,
            load_ms: 0,
            free_heap,
            preview_count: 0,
            msg,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::crc32;

    #[test]
    fn fragmented_heap_can_rollback_in_the_original_allocation() {
        let limits = LiveLimits::mcu_256k();
        let len = 48 * 1024 - 24;
        let free = Some(limits.max_module_bytes + limits.min_free_heap_reserve);
        let mut service = TransferService::new();
        let source = (0..len).map(|i| (i % 251) as u8).collect::<Vec<_>>();
        let msg = ModuleBegin {
            transfer: TransferId {
                session: 1,
                number: 1,
            },
            total_len: len as u32,
            crc32: crc32(&source),
            token: "watch",
        };
        assert_eq!(service.begin(msg, &limits, free, 0), StatusCode::Ok);
        service.rx.write_chunk(0, &source, 0).unwrap();
        let (_, package) = service.rx.verify_and_take().unwrap();
        let ptr = package.as_slice().as_ptr();
        service.current_mirx = Some(package.clone());
        // Borrowing is forbidden until every VM and asset reference is gone.
        assert!(!service.park(len, free, &limits));
        drop(package);
        assert!(!service.park(len, Some(len + limits.min_free_heap_reserve - 1), &limits));
        for reason in ["abort", "crc", "invalid"] {
            assert!(service.park(limits.max_module_bytes, free, &limits));
            let edit = b"rejected";
            let next = ModuleBegin {
                total_len: edit.len() as u32,
                crc32: crc32(edit) ^ u32::from(reason == "crc"),
                ..msg
            };
            assert_eq!(service.begin(next, &limits, free, 1), StatusCode::Ok);
            service.rx.write_chunk(0, edit, 1).unwrap();
            match reason {
                "abort" => service.abort_upload(),
                "crc" => assert_eq!(service.rx.verify_and_take(), Err(StatusCode::CrcMismatch)),
                _ => service.current_mirx = Some(service.rx.verify_and_take().unwrap().1),
            }
            service.unpark().unwrap();
            let restored = service.current_mirx.as_ref().unwrap().as_slice();
            assert_eq!(restored.as_ptr(), ptr);
            assert_eq!(restored, source);
        }
    }
}
