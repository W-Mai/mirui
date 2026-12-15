//! Sequential chunk receiver with heap-reserve guard and idle watchdog support.

use alloc::string::String;
use alloc::vec::Vec;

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
        }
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
        self.active = false;
        self.received = 0;
        self.expected_len = 0;
        self.buf.clear();
        self.buf.shrink_to_fit();
    }

    /// Save one retired allocation for the next edit. The active VM module
    /// keeps its own immutable allocation throughout the transfer.
    pub(super) fn recycle(&mut self, mut bytes: Vec<u8>) {
        debug_assert!(!self.active);
        bytes.clear();
        self.buf = bytes;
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
        // A retired buffer is already deducted from the heap probe. Return it
        // before growing, or when a much smaller application takes its place.
        let mut available = free_heap;
        if !self.active && (total_len > self.buf.capacity() || self.buf.capacity() / 2 > total_len)
        {
            available = available.map(|n| n.saturating_add(self.buf.capacity()));
            self.buf = Vec::new();
        }
        let additional = if !self.active && total_len <= self.buf.capacity() {
            0
        } else {
            total_len
        };
        if let Some(free) = available
            && additional.saturating_add(limits.min_free_heap_reserve) > free
        {
            self.abort();
            return Err(StatusCode::OutOfMemory);
        }
        self.buf.clear();
        self.token.clear();
        // Reservations are relative to length, which is now zero. Geometric
        // growth on a restarted transfer can exceed the negotiated heap budget.
        if self.buf.try_reserve_exact(total_len).is_err()
            || self.token.try_reserve_exact(token.len()).is_err()
        {
            self.abort();
            return Err(StatusCode::OutOfMemory);
        }
        self.buf.resize(total_len, 0);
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
        self.buf[offset..end].copy_from_slice(data);
        if end > self.received {
            self.received = end;
        }
        self.last_activity_ms = now_ms;
        Ok(self.received)
    }

    pub(super) fn verify_and_take(&mut self) -> Result<(String, mirvm::ModuleBytes), StatusCode> {
        if !self.active {
            return Err(StatusCode::NotFound);
        }
        if self.received < self.expected_len {
            return Err(StatusCode::Incomplete);
        }
        if crc32(&self.buf[..self.expected_len]) != self.expected_crc32 {
            self.abort();
            return Err(StatusCode::CrcMismatch);
        }
        self.active = false;
        // Keep the receive allocation when sharing the package with the VM.
        let package = mirvm::ModuleBytes::from(core::mem::take(&mut self.buf));
        Ok((core::mem::take(&mut self.token), package))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retired_buffer_is_charged_only_once_and_released_on_abort() {
        let limits = LiveLimits::mcu_256k();
        let mut rx = RxTransfer::new();
        let size = limits.max_module_bytes;
        let reserve = limits.min_free_heap_reserve;
        let old = alloc::vec![0xff;size];
        let ptr = old.as_ptr();
        rx.recycle(old);
        rx.begin("watch", size, 0, &limits, Some(reserve), 1)
            .unwrap();
        assert_eq!(rx.buf.as_ptr(), ptr);
        assert!(rx.buf.iter().all(|&b| b == 0));
        rx.abort();
        assert_eq!(rx.buf.capacity(), 0);
        rx.recycle(alloc::vec![0;size]);
        assert_eq!(
            rx.begin("watch", size, 0, &limits, Some(reserve - 1), 2),
            Err(StatusCode::OutOfMemory)
        );
        assert_eq!(rx.buf.capacity(), 0);
        rx.recycle(alloc::vec![0;size]);
        rx.begin("clock", 128, 0, &limits, Some(reserve), 3)
            .unwrap();
        assert_eq!(rx.buf.capacity(), 128);
    }

    #[test]
    fn largest_mcu_package_reuses_the_receive_allocation() {
        let limits = LiveLimits::mcu_256k();
        let max = 48 * 1024;
        assert_eq!(limits.max_module_bytes, max);
        let mut rx = RxTransfer::new();
        let payload = alloc::vec![0x5a; max];
        let available = max + limits.min_free_heap_reserve;
        rx.begin("watch", max, crc32(&payload), &limits, Some(available), 0)
            .unwrap();
        let start = rx.buf.as_ptr();
        for (i, chunk) in payload.chunks(256).enumerate() {
            rx.write_chunk(i * 256, chunk, 1).unwrap();
        }
        let (_, package) = rx.verify_and_take().unwrap();
        assert_eq!(rx.buf.capacity(), 0);
        assert!(!rx.is_active());
        assert_eq!(package.as_slice().as_ptr(), start);
        let mounted = package.clone();
        drop(package);
        rx.begin("second", 8, 0, &limits, None, 2).unwrap();
        assert_eq!(mounted.as_slice().as_ptr(), start);
        assert_eq!(mounted.as_slice(), payload);
    }

    #[test]
    fn replacing_an_incomplete_transfer_reserves_the_entire_new_length() {
        let limits = LiveLimits::mcu_256k();
        let mut rx = RxTransfer::new();
        let old = 16 * 1024;
        let new = old + 1;
        rx.begin("old", old, 0, &limits, None, 0).unwrap();
        rx.write_chunk(0, b"first", 1).unwrap();
        let available = new + limits.min_free_heap_reserve;
        rx.begin("new", new, 0, &limits, Some(available), 2)
            .unwrap();
        assert_eq!(rx.received(), 0);
        assert_eq!(rx.buf.len(), new);
        assert!(
            rx.buf.capacity() <= limits.max_module_bytes,
            "reserved {} bytes",
            rx.buf.capacity()
        );
        assert!(rx.buf.iter().all(|b| *b == 0));
        assert_eq!(
            rx.begin("oom", new, 0, &limits, Some(available - 1), 3),
            Err(StatusCode::OutOfMemory)
        );
        assert!(!rx.is_active());
        assert_eq!(rx.buf.capacity(), 0);
        assert_eq!(
            rx.begin("limit", limits.max_module_bytes + 1, 0, &limits, None, 4),
            Err(StatusCode::TooLarge)
        );
        rx.begin("retry", 2, crc32(b"ok"), &limits, None, 5)
            .unwrap();
        rx.write_chunk(0, b"ok", 6).unwrap();
        let (token, bytes) = rx.verify_and_take().unwrap();
        assert_eq!(token, "retry");
        assert_eq!(bytes.as_slice(), b"ok");
    }
}
