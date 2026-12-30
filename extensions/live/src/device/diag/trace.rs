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
    ndjson_cap: usize,
}

impl TraceService {
    pub(super) const fn new() -> Self {
        Self {
            active: None,
            frozen_ndjson: Vec::new(),
            ndjson_cap: 0,
        }
    }

    pub(super) fn start(&mut self, msg: TraceStart, max_budget: usize) -> StatusCode {
        if self.active.is_some() {
            return StatusCode::Busy;
        }
        if max_budget == 0 {
            return StatusCode::Unsupported;
        }
        let total_budget = (msg.budget_bytes as usize).min(max_budget);
        if total_budget == 0 {
            return StatusCode::InvalidPayload;
        }
        self.frozen_ndjson.clear();
        self.frozen_ndjson.shrink_to_fit();

        // Keep simultaneous peak RAM (live `Capture` + drained NDJSON buffer) within `total_budget`
        // whenever `total_budget` is large enough to split; for compact MCU budgets (< 12 KiB),
        // size `Capture` to fit its minimum internal overhead and cap NDJSON export tightly.
        let (capture_budget, ndjson_cap) = if total_budget >= 12_288 {
            let cap = total_budget / 2;
            (cap, total_budget - cap)
        } else {
            (total_budget, (total_budget / 2).max(512).min(total_budget))
        };

        match Capture::new(capture_budget) {
            Ok(mut capture) => {
                if msg.cpu_time {
                    capture.set_thread_cpu_time(true);
                }
                self.ndjson_cap = ndjson_cap;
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
        let cap = self.ndjson_cap.max(512);
        let mut out = Vec::new();
        // Exact pre-reservation avoids power-of-two doubling reallocations and fragmentation.
        if out.try_reserve_exact(cap).is_err() {
            drop(capture);
            return Err(StatusCode::OutOfMemory);
        }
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
        out.shrink_to_fit();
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
        self.ndjson_cap = 0;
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
