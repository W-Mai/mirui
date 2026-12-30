//! Bounded on-demand Perfetto / Chrome-trace NDJSON capture service.

use alloc::vec::Vec;

use mirui::core::perf::{Capture, CaptureError};

use crate::device::channel::DeviceTx;
use crate::wire::{
    LiveLink, QueryTracePage, StatusCode, TracePage, TraceStart, TraceStop, WireMessage,
};

pub(super) struct TraceService {
    active: Option<Capture>,
    frozen_ndjson: Vec<u8>,
    budget_cap: usize,
}

impl TraceService {
    pub(super) const fn new() -> Self {
        Self {
            active: None,
            frozen_ndjson: Vec::new(),
            budget_cap: 0,
        }
    }

    pub(super) fn start(&mut self, msg: TraceStart, max_budget: usize) -> StatusCode {
        if self.active.is_some() {
            return StatusCode::Busy;
        }
        if max_budget == 0 {
            return StatusCode::Unsupported;
        }
        let requested = (msg.budget_bytes as usize).clamp(1024, max_budget);
        self.frozen_ndjson.clear();
        self.frozen_ndjson.shrink_to_fit();
        match Capture::new(requested) {
            Ok(mut capture) => {
                if msg.cpu_time {
                    capture.set_thread_cpu_time(true);
                }
                self.budget_cap = requested;
                self.active = Some(capture);
                StatusCode::Ok
            }
            Err(CaptureError::InUse) => StatusCode::Busy,
            Err(CaptureError::Capacity | CaptureError::Exhausted) => StatusCode::OutOfMemory,
            Err(CaptureError::Inactive) => StatusCode::NotFound,
        }
    }

    pub(super) fn stop(&mut self) -> Result<u32, StatusCode> {
        let Some(mut capture) = self.active.take() else {
            return Err(StatusCode::NotFound);
        };
        capture.stop();
        let cap = self.budget_cap.max(1024);
        let mut out = Vec::new();
        // Drain formatted Chrome-trace JSON lines strictly bounded by `cap`.
        let mut sink = |line: &str| {
            let need = line.len() + 1;
            if out.len().saturating_add(need) <= cap {
                out.extend_from_slice(line.as_bytes());
                out.push(b'\n');
            }
        };
        capture.drain(Some(&mut sink));
        drop(capture);
        let total = u32::try_from(out.len()).unwrap_or(u32::MAX);
        self.frozen_ndjson = out;
        Ok(total)
    }

    pub(super) fn send_page<L: LiveLink>(
        &mut self,
        tx: &mut DeviceTx<'_, L>,
        req_seq: u16,
        query: QueryTracePage,
    ) {
        if self.active.is_some() {
            tx.ack(req_seq, QueryTracePage::ID, StatusCode::Busy, 0);
            return;
        }
        let total = self.frozen_ndjson.len();
        let offset = query.offset as usize;
        if offset > total {
            tx.ack(req_seq, QueryTracePage::ID, StatusCode::InvalidPayload, 0);
            return;
        }
        let data_ref = &self.frozen_ndjson;
        let res = tx.send_encoded(|buf| {
            let max_data = buf.len().saturating_sub(TracePage::HEADER);
            if max_data == 0 && offset < total {
                return Err(StatusCode::TooLarge);
            }
            let end = offset.saturating_add(max_data).min(total);
            let eof = end == total;
            let page = TracePage {
                offset: offset as u32,
                total: total as u32,
                eof,
                data: &data_ref[offset..end],
            };
            crate::wire::encode_message(req_seq, &page, buf).ok_or(StatusCode::TooLarge)
        });
        if let Err(status) = res {
            tx.ack(req_seq, QueryTracePage::ID, status, 0);
        }
    }

    pub(super) fn reset(&mut self) {
        self.active = None;
        self.frozen_ndjson.clear();
        self.frozen_ndjson.shrink_to_fit();
    }

    pub(super) fn handle_stop<L: LiveLink>(&mut self, tx: &mut DeviceTx<'_, L>, req_seq: u16) {
        match self.stop() {
            Ok(bytes) => tx.ack(req_seq, TraceStop::ID, StatusCode::Ok, bytes),
            Err(status) => tx.ack(req_seq, TraceStop::ID, status, 0),
        }
    }
}
