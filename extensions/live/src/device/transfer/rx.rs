//! Sequential chunk receiver with heap-reserve guard and idle watchdog support.

use super::storage::Staging;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use mirui::core::resource::SharedBytes;

use super::super::LiveLimits;
use crate::wire::{StatusCode, crc32};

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

    pub(super) fn received(&self) -> usize {
        self.received
    }

    pub(super) fn is_stalled(&self, now_ms: u64, timeout_ms: u32) -> bool {
        self.active && now_ms.saturating_sub(self.last_activity_ms) >= u64::from(timeout_ms)
    }

    pub(super) fn abort(&mut self) {
        self.close_writer();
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
            let same = if self.mapped {
                if offset < self.received.saturating_sub(self.buf.len()) {
                    return Err(StatusCode::OutOfOrder);
                }
                let start = offset % self.buf.len();
                let n = data.len().min(self.buf.len() - start);
                self.buf[start..start + n] == data[..n] && self.buf[..data.len() - n] == data[n..]
            } else {
                self.buf[offset..end] == *data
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
        if self.mapped {
            let store = self.staging.as_mut().ok_or(StatusCode::StorageError)?;
            if let Err(err) = store.write(data) {
                self.abort();
                return Err(err);
            }
            let size = self.buf.len();
            let n = size.min(data.len());
            let start = (end - n) % size;
            let tail = &data[data.len() - n..];
            let split = n.min(size - start);
            self.buf[start..start + split].copy_from_slice(&tail[..split]);
            self.buf[..n - split].copy_from_slice(&tail[split..]);
        } else {
            self.buf[offset..end].copy_from_slice(data);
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
        self.active = false;
        let package = if self.mapped {
            self.mapped = false;
            self.buf = Vec::new();
            let bytes = self
                .staging
                .as_mut()
                .ok_or(StatusCode::StorageError)?
                .finish()?;
            if bytes.len() != self.expected_len || crc32(&bytes) != self.expected_crc32 {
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
