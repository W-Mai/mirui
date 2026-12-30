//! Sequential chunk receiver with heap-reserve guard and idle watchdog support.

use super::storage::Staging;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use mirui::core::resource::SharedBytes;

use super::super::LiveLimits;
use crate::wire::{DeltaDecoder, DeltaError, DeltaFeedError, StatusCode, crc32, crc32c};

enum RxMode {
    Full,
    Delta {
        base: SharedBytes,
        decoder: DeltaDecoder,
        expected_target_len: usize,
        expected_target_crc32: u32,
        patch_history: Vec<u8>,
    },
}

fn ring_matches(
    ring: &[u8],
    received: usize,
    offset: usize,
    data: &[u8],
) -> Result<bool, StatusCode> {
    if ring.is_empty() || offset < received.saturating_sub(ring.len()) {
        return Err(StatusCode::OutOfOrder);
    }
    let start = offset % ring.len();
    let n = data.len().min(ring.len() - start);
    Ok(ring[start..start + n] == data[..n] && ring[..data.len() - n] == data[n..])
}

fn ring_push(ring: &mut [u8], end: usize, data: &[u8]) {
    if ring.is_empty() || data.is_empty() {
        return;
    }
    let size = ring.len();
    let n = size.min(data.len());
    let start = (end - n) % size;
    let tail = &data[data.len() - n..];
    let split = n.min(size - start);
    ring[start..start + split].copy_from_slice(&tail[..split]);
    ring[..n - split].copy_from_slice(&tail[split..]);
}

pub(super) struct RxTransfer {
    active: bool,
    token: String,
    expected_len: usize,
    expected_crc32: u32,
    received: usize,
    last_activity_ms: u64,
    buf: Vec<u8>,
    loaned: bool,
    staging: Option<Box<dyn Staging>>,
    ram_limit: usize,
    mapped: bool,
    crc: u32,
    mode: RxMode,
}

impl RxTransfer {
    pub(super) fn new() -> Self {
        Self {
            active: false,
            token: String::new(),
            expected_len: 0,
            expected_crc32: 0,
            received: 0,
            last_activity_ms: 0,
            buf: Vec::new(),
            loaned: false,
            staging: None,
            ram_limit: usize::MAX,
            mapped: false,
            crc: u32::MAX,
            mode: RxMode::Full,
        }
    }

    pub(super) fn set_storage(&mut self, store: impl Staging + 'static, ram_limit: usize) {
        self.ram_limit = ram_limit;
        self.staging = Some(Box::new(store));
    }

    fn close_writer(&mut self) {
        if self.mapped
            && let Some(store) = self.staging.as_mut()
        {
            store.abort();
        }
        self.mapped = false;
    }

    pub(super) fn is_active(&self) -> bool {
        self.active
    }

    pub(super) fn is_loaned(&self) -> bool {
        self.loaned
    }

    pub(super) fn received(&self) -> usize {
        self.received
    }

    pub(super) fn is_stalled(&self, now_ms: u64, timeout_ms: u32) -> bool {
        self.active && now_ms.saturating_sub(self.last_activity_ms) >= u64::from(timeout_ms)
    }

    pub(super) fn abort(&mut self) {
        self.close_writer();
        self.mode = RxMode::Full;
        self.active = false;
        self.received = 0;
        self.expected_len = 0;
        self.buf.clear();
        if !self.loaned {
            self.buf.shrink_to_fit();
        }
    }

    /// Save one retired allocation for the next edit. The active VM module
    /// keeps its own immutable allocation throughout the transfer.
    pub(super) fn recycle(&mut self, mut bytes: Vec<u8>) {
        debug_assert!(!self.active);
        bytes.clear();
        self.buf = bytes;
    }

    /// Keep this allocation even on cancellation so rollback cannot fail
    /// because the allocator split the only block large enough for the VM.
    pub(super) fn lend(&mut self, bytes: Vec<u8>) {
        self.recycle(bytes);
        self.loaned = true;
    }

    pub(super) fn return_loan(&mut self) -> Vec<u8> {
        self.loaned = false;
        core::mem::take(&mut self.buf)
    }

    // Keep a slot while at least half of it is useful. Apply the same bound
    // when deciding whether a fresh slot can cover future larger edits.
    fn fits_slot(len: usize, capacity: usize) -> bool {
        len <= capacity && len >= capacity.div_ceil(2)
    }

    pub(super) fn begin(
        &mut self,
        token: &str,
        total_len: usize,
        expected_crc32: u32,
        limits: &LiveLimits,
        free_heap: Option<usize>,
        now_ms: u64,
    ) -> Result<(), StatusCode> {
        if total_len == 0 || total_len > limits.max_module_bytes {
            self.abort();
            return Err(StatusCode::TooLarge);
        }
        self.close_writer();
        self.mode = RxMode::Full;
        self.buf.clear();
        self.token.clear();
        self.active = false;
        self.received = 0;
        self.crc = u32::MAX;
        if self.token.try_reserve_exact(token.len()).is_err() {
            self.abort();
            return Err(StatusCode::OutOfMemory);
        }
        let max_ram = self.ram_limit.min(limits.max_module_bytes);
        let reserve = limits.min_free_heap_reserve;
        let capacity = self.buf.capacity();
        let reuse = Self::fits_slot(total_len, capacity);
        if self.loaned && total_len > capacity {
            self.abort();
            return Err(StatusCode::OutOfMemory);
        }
        if !self.loaned && (!reuse || total_len > max_ram) {
            self.buf = Vec::new();
        }
        // The heap sample excludes the receive allocation. Only credit it
        // once, and only when it has actually been released.
        let available = free_heap.map(|n| n.saturating_add(capacity - self.buf.capacity()));
        let room =
            |bytes: usize| available.is_none_or(|free| free >= reserve.saturating_add(bytes));
        let additional = total_len.saturating_sub(self.buf.capacity());
        if !room(0) {
            self.abort();
            return Err(StatusCode::OutOfMemory);
        }
        if self.buf.capacity() == 0
            && Self::fits_slot(total_len, max_ram)
            && available.is_some()
            && room(max_ram)
        {
            let _ = self.buf.try_reserve_exact(max_ram);
        }
        if total_len <= max_ram && room(additional) && self.buf.try_reserve_exact(total_len).is_ok()
        {
            self.buf.resize(total_len, 0);
        } else if !self.loaned
            && let Some(store) = self.staging.as_mut()
        {
            // A sequential writer cannot seek into an uncommitted value.
            // Keep exactly one negotiated window to compare a retransmission.
            let history = total_len.min(
                usize::from(limits.window_size.max(1)) * usize::from(limits.max_chunk_bytes.max(1)),
            );
            if !room(history) || self.buf.try_reserve_exact(history).is_err() {
                return Err(StatusCode::OutOfMemory);
            }
            self.buf.resize(history, 0);
            if let Err(e) = store.open() {
                self.buf = Vec::new();
                return Err(e);
            }
            self.mapped = true;
        } else {
            self.abort();
            return Err(StatusCode::OutOfMemory);
        }
        self.token.push_str(token);
        self.expected_len = total_len;
        self.expected_crc32 = expected_crc32;
        self.received = 0;
        self.last_activity_ms = now_ms;
        self.mode = RxMode::Full;
        self.active = true;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn begin_delta(
        &mut self,
        token: &str,
        base: SharedBytes,
        target_len: usize,
        expected_target_crc32: u32,
        patch_len: usize,
        expected_patch_crc32: u32,
        limits: &LiveLimits,
        free_heap: Option<usize>,
        now_ms: u64,
    ) -> Result<(), StatusCode> {
        if self.loaned {
            return Err(StatusCode::BaseMismatch);
        }
        if target_len == 0
            || target_len > limits.max_module_bytes
            || patch_len == 0
            || patch_len > limits.max_module_bytes
        {
            self.abort();
            return Err(StatusCode::TooLarge);
        }
        self.close_writer();
        self.mode = RxMode::Full;
        self.buf.clear();
        self.token.clear();
        self.active = false;
        self.received = 0;
        self.crc = u32::MAX;
        if self.token.try_reserve_exact(token.len()).is_err() {
            self.abort();
            return Err(StatusCode::OutOfMemory);
        }
        let max_ram = self.ram_limit.min(limits.max_module_bytes);
        let reserve = limits.min_free_heap_reserve;
        let capacity = self.buf.capacity();
        let reuse = Self::fits_slot(target_len, capacity);
        if !reuse || target_len > max_ram {
            self.buf = Vec::new();
        }
        let available = free_heap.map(|n| n.saturating_add(capacity - self.buf.capacity()));
        let room =
            |bytes: usize| available.is_none_or(|free| free >= reserve.saturating_add(bytes));
        let history_len = patch_len.min(
            usize::from(limits.window_size.max(1)) * usize::from(limits.max_chunk_bytes.max(1)),
        );
        let additional = target_len.saturating_sub(self.buf.capacity());
        if !room(history_len) {
            self.abort();
            return Err(StatusCode::OutOfMemory);
        }
        let mut patch_history = Vec::new();
        if patch_history.try_reserve_exact(history_len).is_err() {
            self.abort();
            return Err(StatusCode::OutOfMemory);
        }
        patch_history.resize(history_len, 0);

        if self.buf.capacity() == 0
            && Self::fits_slot(target_len, max_ram)
            && available.is_some()
            && room(max_ram.saturating_add(history_len))
        {
            let _ = self.buf.try_reserve_exact(max_ram);
        }
        if target_len <= max_ram
            && room(additional.saturating_add(history_len))
            && self.buf.try_reserve_exact(target_len).is_ok()
        {
            self.buf.resize(target_len, 0);
        } else if let Some(store) = self.staging.as_mut() {
            self.buf = Vec::new();
            if let Err(e) = store.open() {
                self.abort();
                return Err(e);
            }
            self.mapped = true;
        } else {
            self.abort();
            return Err(StatusCode::OutOfMemory);
        }
        self.token.push_str(token);
        self.expected_len = patch_len;
        self.expected_crc32 = expected_patch_crc32;
        self.received = 0;
        self.last_activity_ms = now_ms;
        self.mode = RxMode::Delta {
            base,
            decoder: DeltaDecoder::new(target_len),
            expected_target_len: target_len,
            expected_target_crc32,
            patch_history,
        };
        self.active = true;
        Ok(())
    }

    pub(super) fn write_chunk(
        &mut self,
        offset: usize,
        data: &[u8],
        now_ms: u64,
    ) -> Result<usize, StatusCode> {
        if !self.active {
            return Err(StatusCode::NotFound);
        }
        if offset > self.received {
            return Err(StatusCode::OutOfOrder);
        }
        let end = offset.checked_add(data.len()).ok_or(StatusCode::TooLarge)?;
        if end > self.expected_len {
            return Err(StatusCode::TooLarge);
        }
        if data.is_empty() {
            return Err(StatusCode::InvalidPayload);
        }
        // A lost ACK may cause a complete prefix to be sent again. Never
        // rewrite it or advance the idle watchdog for a duplicate.
        if end <= self.received {
            let same = match &self.mode {
                RxMode::Delta { patch_history, .. } => {
                    ring_matches(patch_history, self.received, offset, data)?
                }
                RxMode::Full if self.mapped => {
                    ring_matches(&self.buf, self.received, offset, data)?
                }
                RxMode::Full => self.buf[offset..end] == *data,
            };
            return if same {
                Ok(self.received)
            } else {
                Err(StatusCode::InvalidPayload)
            };
        }
        if offset != self.received {
            return Err(StatusCode::OutOfOrder);
        }
        match &mut self.mode {
            RxMode::Full => {
                if self.mapped {
                    let store = self.staging.as_mut().ok_or(StatusCode::StorageError)?;
                    if let Err(err) = store.write(data) {
                        self.abort();
                        return Err(err);
                    }
                    ring_push(&mut self.buf, end, data);
                } else {
                    self.buf[offset..end].copy_from_slice(data);
                }
            }
            RxMode::Delta {
                base,
                decoder,
                patch_history,
                ..
            } => {
                let feed_res = if self.mapped {
                    let store = self.staging.as_mut().ok_or(StatusCode::StorageError)?;
                    decoder.feed(data, base.as_slice(), |slice| store.write(slice))
                } else {
                    let buf = &mut self.buf;
                    let mut out_pos = decoder.written();
                    decoder.feed(data, base.as_slice(), |slice| {
                        let out_end = out_pos
                            .checked_add(slice.len())
                            .ok_or(StatusCode::TooLarge)?;
                        let dst = buf.get_mut(out_pos..out_end).ok_or(StatusCode::TooLarge)?;
                        dst.copy_from_slice(slice);
                        out_pos = out_end;
                        Ok(())
                    })
                };
                if let Err(err) = feed_res {
                    let status = match err {
                        DeltaFeedError::Delta(_) => StatusCode::InvalidPayload,
                        DeltaFeedError::Sink(s) => s,
                    };
                    self.abort();
                    return Err(status);
                }
                ring_push(patch_history, end, data);
            }
        }
        self.crc = crate::wire::cobs::update_crc32(self.crc, data);
        self.received = end;
        self.last_activity_ms = now_ms;
        Ok(self.received)
    }

    pub(super) fn verify_and_take(&mut self) -> Result<(String, SharedBytes), StatusCode> {
        if !self.active {
            return Err(StatusCode::NotFound);
        }
        if self.received < self.expected_len {
            return Err(StatusCode::Incomplete);
        }
        if !self.crc != self.expected_crc32 {
            self.abort();
            return Err(StatusCode::CrcMismatch);
        }
        let (final_len, final_crc, is_delta) =
            match core::mem::replace(&mut self.mode, RxMode::Full) {
                RxMode::Full => (self.expected_len, self.expected_crc32, false),
                RxMode::Delta {
                    decoder,
                    expected_target_len,
                    expected_target_crc32,
                    ..
                } => {
                    let actual_target_crc = match decoder.finish() {
                        Ok(c) => c,
                        Err(DeltaError::TargetIncomplete) => {
                            self.abort();
                            return Err(StatusCode::Incomplete);
                        }
                        Err(_) => {
                            self.abort();
                            return Err(StatusCode::InvalidPayload);
                        }
                    };
                    if actual_target_crc != expected_target_crc32 {
                        self.abort();
                        return Err(StatusCode::CrcMismatch);
                    }
                    (expected_target_len, expected_target_crc32, true)
                }
            };
        self.active = false;
        let package = if self.mapped {
            self.mapped = false;
            self.buf = Vec::new();
            let bytes = self
                .staging
                .as_mut()
                .ok_or(StatusCode::StorageError)?
                .finish()?;
            let actual_crc = if is_delta {
                crc32c(&bytes)
            } else {
                crc32(&bytes)
            };
            if bytes.len() != final_len || actual_crc != final_crc {
                return Err(StatusCode::StorageError);
            }
            bytes
        } else {
            SharedBytes::from(self.return_loan())
        };
        Ok((core::mem::take(&mut self.token), package))
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/device/transfer/rx.rs"]
mod tests;
