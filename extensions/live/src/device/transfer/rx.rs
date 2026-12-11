//! Sequential chunk receiver with heap-reserve guard and idle watchdog support.

use alloc::rc::Rc;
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
        if let Some(free) = free_heap
            && total_len.saturating_add(limits.min_free_heap_reserve) > free
        {
            self.abort();
            return Err(StatusCode::OutOfMemory);
        }
        self.buf.clear();
        if self.buf.capacity() < total_len
            && self
                .buf
                .try_reserve(total_len - self.buf.capacity())
                .is_err()
        {
            self.abort();
            return Err(StatusCode::OutOfMemory);
        }
        self.buf.resize(total_len, 0);
        self.token.clear();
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

    pub(super) fn verify_and_take(&mut self) -> Result<(String, Rc<[u8]>), StatusCode> {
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
        let rc: Rc<[u8]> = Rc::from(&self.buf[..self.expected_len]);
        let token = self.token.clone();
        self.buf.clear();
        self.buf.shrink_to_fit();
        Ok((token, rc))
    }
}
