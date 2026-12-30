//! Module streaming, watchdog abort, hot-reload, and preview switching service.

mod checkpoint;
mod rx;
mod stage;
mod storage;

use alloc::format;
use alloc::string::String;
use mirui::core::resource::SharedBytes;

use mirui::app::{App, RendererFactory};
use mirui::core::cache::MaxSize;
use mirui::surface::Surface;
use mirvm::{ModuleId, ModuleResourcesPlugin, VmRuntime};

use self::checkpoint::{Checkpoint, ParkedPackage};
use self::rx::RxTransfer;
use self::stage::{Entry, Stage, probe_module};
use super::appearance::{Appearance, AppearanceService};
use super::channel::DeviceTx;
use super::mirror::MirrorService;
use super::{LiveHost, LiveLimits, LivePollReport, Target};
use crate::wire::{
    ACTIVE_CHUNK_DIGEST_BYTES, ActiveChunkDigest, ActiveChunksPage, FrameHeader, LiveLink,
    MAX_ACTIVE_CHUNKS_PER_PAGE, ModuleAbort, ModuleBegin, ModuleChunk, ModuleCommit,
    ModuleDeltaBegin, ModuleStatus, QueryActiveChunks, SelectPreview, StatusCode, TransferId,
    WireMessage, WireReader, crc32c, encode_active_chunks_page, mirx_chunk_count,
    mirx_chunk_digest_at,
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
    rx: RxTransfer,
    id: TransferId,
    chunk_limit: u16,
    receipt: Option<Receipt>,
    active_token: String,
    stage: Option<Stage>,
    faulted: bool,
    suspended: Option<Checkpoint>,
    parked: Option<ParkedPackage>,
    current_mirx: Option<SharedBytes>,
    current_mirx_crc32: u32,
    reloads: u16,
}

impl TransferService {
    pub(crate) fn new() -> Self {
        Self {
            default_token: String::from("playground"),
            rx: RxTransfer::new(),
            id: TransferId::default(),
            chunk_limit: 0,
            receipt: None,
            active_token: String::new(),
            stage: None,
            faulted: false,
            suspended: None,
            parked: None,
            current_mirx: None,
            current_mirx_crc32: 0,
            reloads: 0,
        }
    }

    fn set_current_mirx(&mut self, package: Option<SharedBytes>) -> Option<SharedBytes> {
        self.current_mirx_crc32 = package.as_ref().map_or(0, |bytes| crc32c(bytes.as_slice()));
        core::mem::replace(&mut self.current_mirx, package)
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
        self.default_token = token;
    }

    pub(crate) fn is_active(&self) -> bool {
        self.rx.is_active()
    }

    pub(crate) fn active_module_id(&self) -> Option<ModuleId> {
        self.stage.as_ref().and_then(Stage::id)
    }

    pub(crate) fn reloads(&self) -> u16 {
        self.reloads
    }

    pub(crate) fn current_mirx_bytes(&self) -> u32 {
        self.current_mirx
            .as_ref()
            .map_or(0, |package| package.as_slice().len() as u32)
    }

    pub(crate) fn current_mirx_slice(&self) -> Option<&[u8]> {
        self.current_mirx.as_ref().map(|package| package.as_slice())
    }

    pub(crate) fn current_mirx_digest(&self) -> (u32, u32) {
        if self.rx.is_loaned() || self.parked.is_some() {
            return (0, 0);
        }
        match self.current_mirx.as_ref() {
            Some(package) if !package.as_slice().is_empty() => {
                (package.as_slice().len() as u32, self.current_mirx_crc32)
            }
            _ => (0, 0),
        }
    }

    /// Mount a local `.mirx` bundle (for example restored from persistent
    /// standalone storage at boot) into `app` using the exact same stage path
    /// as a live upload.
    pub(crate) fn mount_local_mirx<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
        appearance: &mut AppearanceService,
        mirror: &mut MirrorService,
        package: SharedBytes,
    ) -> Result<(), String> {
        let runtime = app
            .world
            .resource::<VmRuntime>()
            .ok_or_else(|| String::from("VM runtime is unavailable"))?;
        let module = probe_module(runtime, &package)?;
        let entry = Entry::get(&module, 0).ok_or_else(|| String::from("unknown preview 0"))?;
        let token = self.default_token.clone();
        let prior = Appearance::capture(app);
        Self::clear_trap(app);
        entry.apply(app, appearance);
        if let Some(stage) = self.stage.as_mut() {
            stage.detach(app);
        }
        let mut report = LivePollReport::default();
        match Stage::start(app, &token, module, 0, None, &mut report) {
            Ok(stage) => {
                if let Some(old) = self.stage.replace(stage) {
                    old.retire(app);
                }
                appearance.clear_overrides();
                self.set_current_mirx(Some(package));
                self.active_token = token;
                self.faulted = false;
                self.reloads = self.reloads.saturating_add(1);
                self.published(app, mirror, &mut report);
                Ok(())
            }
            Err(err) => {
                let msg = self.recover(app, prior, err.0, mirror, &mut report);
                Err(msg)
            }
        }
    }

    pub(crate) fn attach_plugin<B: Surface, F: RendererFactory<B>>(
        &self,
        app: &mut App<B, F>,
        max_bytes: usize,
        profile: mirvm::NativeProfile,
    ) {
        app.add_plugin(
            ModuleResourcesPlugin::from_profile(profile)
                .with_values_budget(MaxSize::Count(1))
                .with_probes_budget(MaxSize::Count(4))
                .with_max_source_bytes(max_bytes),
        );
    }

    pub(super) fn new_session(&mut self, session: u32, max_chunk: u16) {
        self.abort_upload();
        self.id = TransferId { session, number: 0 };
        self.chunk_limit = max_chunk;
        self.receipt = None;
    }

    pub(super) fn admit(
        &mut self,
        msg: ModuleBegin<'_>,
        limits: &LiveLimits,
    ) -> Result<(), StatusCode> {
        let id = msg.transfer;
        if id.session == 0 || id.session != self.id.session || id.number <= self.id.number {
            return Err(StatusCode::OutOfOrder);
        }
        if msg.total_len == 0 || msg.total_len as usize > limits.max_module_bytes {
            return Err(StatusCode::TooLarge);
        }
        self.id = id;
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

    pub(super) fn admit_delta(
        &mut self,
        msg: ModuleDeltaBegin<'_>,
        limits: &LiveLimits,
    ) -> Result<(), StatusCode> {
        let id = msg.transfer;
        if id.session == 0 || id.session != self.id.session || id.number <= self.id.number {
            return Err(StatusCode::OutOfOrder);
        }
        if msg.target_len == 0
            || msg.target_len as usize > limits.max_module_bytes
            || msg.patch_len == 0
            || msg.patch_len as usize > limits.max_module_bytes
        {
            return Err(StatusCode::TooLarge);
        }
        let (active_len, active_crc32) = self.current_mirx_digest();
        if active_len == 0 || active_len != msg.base_len || active_crc32 != msg.base_crc32 {
            return Err(StatusCode::BaseMismatch);
        }
        self.id = id;
        self.receipt = None;
        Ok(())
    }

    pub(super) fn begin_delta(
        &mut self,
        msg: ModuleDeltaBegin<'_>,
        limits: &LiveLimits,
        free: Option<usize>,
        now_ms: u64,
    ) -> StatusCode {
        let Some(base) = self.current_mirx.clone() else {
            return StatusCode::BaseMismatch;
        };
        let token = if msg.token.is_empty() {
            &self.default_token
        } else {
            msg.token
        };
        self.rx
            .begin_delta(
                token,
                base,
                msg.target_len as usize,
                msg.target_crc32,
                msg.patch_len as usize,
                msg.patch_crc32,
                limits,
                free,
                now_ms,
            )
            .err()
            .unwrap_or(StatusCode::Ok)
    }

    pub(super) fn suspend(&mut self, world: &mirui::ecs::World) -> bool {
        let Some(stage) = &self.stage else {
            return false;
        };
        let Some(id) = stage.id() else { return false };
        let Some(snapshot) = Checkpoint::capture(world, id, stage.module_name(), stage.index())
        else {
            return false;
        };
        self.suspended = Some(snapshot);
        self.stage = None;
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
            .set_current_mirx(None)
            .expect("active package")
            .try_into_vec()
        {
            Ok(buffer) => self.rx.lend(buffer),
            Err(package) => {
                self.set_current_mirx(Some(package));
                return false;
            }
        }
        self.parked = Some(parked);
        true
    }

    pub(super) fn needs_resume(&self) -> bool {
        !self.faulted && self.suspended.is_some() && !self.rx.is_active()
    }

    fn unpark(&mut self) -> Result<(), String> {
        if let Some(parked) = self.parked.take() {
            let buffer = match self.set_current_mirx(None) {
                Some(bytes) => bytes.try_into_vec().unwrap_or_default(),
                _ => self.rx.return_loan(),
            };
            let restored = parked.restore(buffer);
            self.set_current_mirx(restored);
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
        self.faulted = true;
        self.unpark()?;
        Self::clear_trap(app);
        let package = self
            .current_mirx
            .as_ref()
            .ok_or("missing suspended package")?;
        let rt = app
            .world
            .resource::<VmRuntime>()
            .ok_or("VM runtime is unavailable")?;
        let module = probe_module(rt, package)?;
        let checkpoint = self.suspended.as_ref().ok_or("missing suspended state")?;
        let stage = Stage::start(
            app,
            &self.active_token,
            module,
            checkpoint.preview,
            Some(checkpoint),
            report,
        )
        .map_err(|e| e.0)?;
        self.stage = Some(stage);
        self.suspended = None;
        self.faulted = false;
        self.published(app, mirror, report);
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
        appearance: &AppearanceService,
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
                let (status, offset) = if msg.transfer != self.id || !self.rx.is_active() {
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
                let status = if msg.transfer == self.id && self.rx.is_active() {
                    self.abort_upload();
                    StatusCode::Ok
                } else {
                    StatusCode::NotFound
                };
                tx.ack_transfer(hdr.seq, ModuleAbort::ID, msg.transfer, status, 0);
                true
            }
            SelectPreview::ID => {
                let Some(msg) =
                    SelectPreview::decode_body(&mut r).filter(|_| r.remaining().is_empty())
                else {
                    tx.ack(hdr.seq, SelectPreview::ID, StatusCode::InvalidPayload, 0);
                    return true;
                };
                let status = if msg.session == 0 || msg.session != self.id.session {
                    StatusCode::OutOfOrder
                } else if self.rx.is_active() {
                    StatusCode::Busy
                } else {
                    self.select_preview(app, msg.index, appearance, mirror, report)
                };
                tx.ack_transfer(
                    hdr.seq,
                    SelectPreview::ID,
                    TransferId {
                        session: msg.session,
                        number: 0,
                    },
                    status,
                    u32::from(msg.index),
                );
                true
            }
            QueryActiveChunks::ID => {
                let Some(msg) = QueryActiveChunks::decode_body(&mut r) else {
                    tx.ack(
                        hdr.seq,
                        QueryActiveChunks::ID,
                        StatusCode::InvalidPayload,
                        0,
                    );
                    return true;
                };
                if self.rx.is_active() {
                    tx.ack(hdr.seq, QueryActiveChunks::ID, StatusCode::Busy, 0);
                    return true;
                }
                let (base_len, base_crc32) = self.current_mirx_digest();
                let Some(base) = self.current_mirx_slice().filter(|_| base_len > 0) else {
                    if msg.start_index > 0 {
                        tx.ack(hdr.seq, QueryActiveChunks::ID, StatusCode::OutOfOrder, 0);
                        return true;
                    }
                    if let Err(status) = tx.send_encoded(|buf| {
                        encode_active_chunks_page(hdr.seq, 0, 0, 0, 0, &[], buf)
                            .ok_or(StatusCode::TooLarge)
                    }) {
                        tx.ack(hdr.seq, QueryActiveChunks::ID, status, 0);
                    }
                    return true;
                };
                let total = mirx_chunk_count(base);
                if (total == 0 && msg.start_index > 0) || (total > 0 && msg.start_index >= total) {
                    tx.ack(
                        hdr.seq,
                        QueryActiveChunks::ID,
                        StatusCode::OutOfOrder,
                        u32::from(total),
                    );
                    return true;
                }
                let res = tx.send_encoded(|buf| {
                    let cap = (buf.len().saturating_sub(ActiveChunksPage::HEADER)
                        / ACTIVE_CHUNK_DIGEST_BYTES)
                        .min(MAX_ACTIVE_CHUNKS_PER_PAGE);
                    if cap == 0 && total > 0 {
                        return Err(StatusCode::TooLarge);
                    }
                    let mut page = [ActiveChunkDigest::default(); MAX_ACTIVE_CHUNKS_PER_PAGE];
                    let mut count = 0usize;
                    let mut idx = msg.start_index;
                    while count < cap && idx < total {
                        let digest =
                            mirx_chunk_digest_at(base, idx).ok_or(StatusCode::InvalidPayload)?;
                        page[count] = digest;
                        count += 1;
                        idx += 1;
                    }
                    encode_active_chunks_page(
                        hdr.seq,
                        base_len,
                        base_crc32,
                        total,
                        msg.start_index,
                        &page[..count],
                        buf,
                    )
                    .ok_or(StatusCode::TooLarge)
                });
                if let Err(status) = res {
                    tx.ack(hdr.seq, QueryActiveChunks::ID, status, 0);
                }
                true
            }
            _ => false,
        }
    }

    fn select_preview<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
        index: u16,
        appearance: &AppearanceService,
        mirror: &mut MirrorService,
        report: &mut LivePollReport,
    ) -> StatusCode {
        if app.is_suspended() {
            return StatusCode::Busy;
        }
        if self.faulted {
            let restored = if self.suspended.is_some() {
                self.resume(app, mirror, report)
            } else if let Some(stage) = self.stage.as_mut() {
                Self::clear_trap(app);
                stage.recover(app, report).map_err(|e| e.0)
            } else {
                return StatusCode::NotFound;
            };
            if let Err(e) = restored {
                mirui::error!(target: "live", "recovery failed: {}", e);
                return StatusCode::VmError;
            }
            self.faulted = false;
            self.published(app, mirror, report);
            if self.stage.as_ref().is_some_and(|s| s.index() == index) {
                return StatusCode::Ok;
            }
        }
        let Some(stage) = self.stage.as_mut() else {
            return StatusCode::NotFound;
        };
        let Some(entry) = stage.entry(index) else {
            return StatusCode::NotFound;
        };
        let prior = Appearance::capture(app);
        Self::clear_trap(app);
        entry.apply(app, appearance);
        match stage.select(app, index, report) {
            Ok(()) => {
                self.faulted = false;
                self.published(app, mirror, report);
                StatusCode::Ok
            }
            Err(err) => {
                let error = self.recover(app, prior, err.0, mirror, report);
                mirui::error!(target: "live", "preview failed: {}", error);
                StatusCode::VmError
            }
        }
    }

    fn clear_trap<B: Surface, F: RendererFactory<B>>(app: &mut App<B, F>) {
        if let Some(rt) = app.world.resource_mut::<VmRuntime>() {
            rt.take_last_trap();
        }
    }

    fn recover<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
        appearance: Appearance,
        err: String,
        mirror: &mut MirrorService,
        report: &mut LivePollReport,
    ) -> String {
        appearance.restore(app);
        Self::clear_trap(app);
        if let Some(stage) = self.stage.as_mut() {
            if let Err(restore) = stage.recover(app, report) {
                self.faulted = true;
                mirror.seed_model_cache(&app.world, None);
                return format!("recovery failed: {} (candidate: {err})", restore.0);
            }
            self.faulted = false;
            mirror.seed_model_cache(&app.world, self.active_module_id());
        } else if app.root().is_some() {
            app.request_redraw();
            report.step = Some(app.try_step());
        }
        err
    }

    fn published<B: Surface, F: RendererFactory<B>>(
        &self,
        app: &App<B, F>,
        mirror: &mut MirrorService,
        report: &mut LivePollReport,
    ) {
        report.force_full_render = true;
        mirror.seed_model_cache(&app.world, self.active_module_id());
    }
}

impl<L: LiveLink> LiveHost<L> {
    pub(super) fn handle_commit<B: Surface, F: RendererFactory<B>>(
        &mut self,
        preview: &mut impl Target<B, F, L>,
        hdr: FrameHeader<'_>,
        report: &mut LivePollReport,
    ) {
        let mut tx = DeviceTx::new(&mut self.link, &mut self.tx_buf, &self.session);
        let free = self.session.free_heap_u32();
        let mut r = WireReader::new(hdr.body);
        let Some(msg) = ModuleCommit::decode_body(&mut r).filter(|_| r.remaining().is_empty())
        else {
            send_err(
                &mut tx,
                hdr.seq,
                TransferId::default(),
                free,
                "invalid commit",
            );
            return;
        };
        let id = msg.transfer;
        if id.session == 0 || id.number == 0 || id != self.transfer.id {
            send_err(&mut tx, hdr.seq, id, free, "stale upload");
        } else if let Some(receipt) = &self.transfer.receipt {
            if receipt.matches(msg) {
                receipt.send(&mut tx, hdr.seq, id, free);
            } else {
                send_err(&mut tx, hdr.seq, id, free, "conflicting commit");
            }
        } else if !self.transfer.is_active() {
            send_err(&mut tx, hdr.seq, id, free, "no active upload");
        } else {
            let result = self.commit(preview, msg, report).map_err(|error| {
                self.transfer.abort_upload();
                if self.transfer.needs_resume()
                    && let Err(restore) =
                        self.transfer
                            .resume(preview.app_mut(), &mut self.mirror, report)
                {
                    return format!("recovery failed: {restore} (candidate: {error})");
                }
                error
            });
            let receipt = Receipt {
                preview: msg.preview_idx,
                dark: msg.dark,
                theme: String::from(msg.theme),
                result,
            };
            let mut tx = DeviceTx::new(&mut self.link, &mut self.tx_buf, &self.session);
            receipt.send(&mut tx, hdr.seq, id, self.session.free_heap_u32());
            self.transfer.receipt = Some(receipt);
        }
    }

    fn commit<B: Surface, F: RendererFactory<B>>(
        &mut self,
        preview: &mut impl Target<B, F, L>,
        msg: ModuleCommit<'_>,
        report: &mut LivePollReport,
    ) -> Result<(String, u16), String> {
        let (token, package) = self
            .transfer
            .rx
            .verify_and_take()
            .map_err(|e| format!("transfer verify failed ({e:?})"))?;
        if self.transfer.parked.is_some() {
            // This exclusive allocation is the loan used to reconstruct the
            // previous package if admission or presentation fails.
            self.transfer.set_current_mirx(Some(package.clone()));
        }
        let app = preview.app_mut();
        if app.is_suspended() {
            return Err(String::from("preview is suspended"));
        }
        let runtime = app
            .world
            .resource::<VmRuntime>()
            .ok_or("VM runtime is unavailable")?;
        let module = probe_module(runtime, &package)?;
        let view = module.view().ok_or("missing module")?;
        let count = view.preview_count();
        let index = msg.preview_idx;
        let entry = Entry::get(&module, index).ok_or_else(|| format!("unknown preview {index}"))?;
        let target = format!("{token}::{}", entry.name);

        // Never evict a live World for a malformed package or unknown
        // entry. After validation a dedicated preview can shed the old
        // project's peak component and layout capacities.
        let same_token = self.transfer.active_token == token;
        let name = view.module_name();
        if let Some(stage) = &self.transfer.stage
            && stage.id().is_some()
            && (!same_token || stage.module_name() != name || !stage.shares_models(runtime, &view))
        {
            preview.release_project(self);
        }
        let app = preview.app_mut();
        let transfer = &mut self.transfer;
        let appearance = &mut self.appearance;
        let mirror = &mut self.mirror;
        let prior = Appearance::capture(app);
        TransferService::clear_trap(app);
        appearance.apply_theme(app, msg.dark, msg.theme);
        entry.apply(app, appearance);
        let result = if let Some(stage) = transfer.stage.as_mut()
            && same_token
            && stage.module_name() == name
        {
            stage.replace(app, module, index, report)
        } else {
            if let Some(stage) = transfer.stage.as_mut() {
                stage.detach(app);
            }
            let saved = transfer
                .suspended
                .as_ref()
                .filter(|s| same_token && s.module_name() == name);
            Stage::start(app, &token, module, index, saved, report).map(|stage| {
                if let Some(old) = transfer.stage.replace(stage) {
                    old.retire(app);
                }
            })
        };
        if let Err(err) = result {
            let error = transfer.recover(app, prior, err.0, mirror, report);
            if transfer.needs_resume() {
                // The failed mount can have filled the new World's pools.
                // Restore the saved project with its original headroom.
                preview.release_project(self);
            }
            return Err(error);
        }

        appearance.clear_overrides();
        transfer.parked = None;
        if let Some(old) = transfer.set_current_mirx(Some(package))
            && transfer.suspended.is_none()
            && let Ok(bytes) = old.try_into_vec()
        {
            transfer.rx.recycle(bytes);
        }
        transfer.suspended = None;
        transfer.active_token = token;
        transfer.faulted = false;
        transfer.reloads = transfer.reloads.saturating_add(1);
        transfer.published(app, mirror, report);
        Ok((target, count))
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
#[path = "../../tests/unit/device/transfer.rs"]
mod tests;
