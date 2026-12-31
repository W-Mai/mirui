//! A process-wide log listener with one bounded live queue and one bounded
//! pre-connect boot/runtime history ring per attached host.
//! Format borrowed arguments synchronously, but leave all I/O to the host.

use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::fmt::{self, Write};
use critical_section::Mutex;
use mirui::core::log::{self, Event, Level, Sink, Subscription};

use super::DeviceTx;
use crate::wire::{LiveLink, Log, QueryLogHistory, StatusCode, WireMessage};

// Two bytes of framing (length and level) plus UTF-8. Reserve the same
// storage as four full lines for live bursts, and 2 KiB for retained boot history.
const HEADER: usize = 2;
const QUEUE_BYTES: usize = 4 * (HEADER + Log::MAX_BYTES);
const HISTORY_BYTES: usize = 2048;
const BUSY_DELAY_MS: u64 = 250;

pub(super) fn prefix(s: &str, limit: usize) -> &str {
    let mut end = limit.min(s.len());
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

struct Record {
    level: u8,
    len: u8,
    bytes: [u8; Log::MAX_BYTES],
}

impl Record {
    fn new(level: Level) -> Self {
        Self {
            level: level as u8,
            len: 0,
            bytes: [0; Log::MAX_BYTES],
        }
    }

    fn text(&self) -> &str {
        let end = usize::from(self.len).min(self.bytes.len());
        core::str::from_utf8(&self.bytes[..end]).unwrap_or("")
    }
}

impl Write for Record {
    fn write_str(&mut self, value: &str) -> fmt::Result {
        let start = usize::from(self.len);
        let part = prefix(value, self.bytes.len() - start);
        let end = start + part.len();
        self.bytes[start..end].copy_from_slice(part.as_bytes());
        self.len = end as u8;
        // Stop at the first truncation, including for multi-part formatters.
        if part.len() < value.len() {
            Err(fmt::Error)
        } else {
            Ok(())
        }
    }
}

struct Queue {
    generation: u32,
    live_active: bool,
    records: VecDeque<u8>,
    history: VecDeque<u8>,
    history_start: u64,
    head: u32,
    dropped: u32,
}

impl Queue {
    fn discard_front(&mut self) {
        let size = HEADER + usize::from(self.records[0]);
        self.records.drain(..size);
        self.head = self.head.wrapping_add(1);
    }

    fn enqueue_history(&mut self, line: &Record) {
        let len = usize::from(line.len).min(Log::MAX_BYTES);
        let needed = HEADER + len;
        if needed > HISTORY_BYTES {
            return;
        }
        while self.history.len() + needed > HISTORY_BYTES {
            let Some(&front_len) = self.history.front() else {
                break;
            };
            let size = (HEADER + usize::from(front_len)).min(self.history.len());
            self.history.drain(..size);
            self.history_start = self.history_start.saturating_add(size as u64);
        }
        self.history.extend([len as u8, line.level]);
        self.history.extend(&line.bytes[..len]);
    }

    fn enqueue(&mut self, line: &Record) {
        self.enqueue_history(line);
        if !self.live_active {
            return;
        }
        let len = usize::from(line.len);
        while self.records.len() + HEADER + len > QUEUE_BYTES {
            self.discard_front();
            self.dropped = self.dropped.saturating_add(1);
        }
        self.records.extend([line.len, line.level]);
        self.records.extend(&line.bytes[..len]);
    }

    fn front(&self) -> Option<Record> {
        let len = *self.records.front()?;
        let mut line = Record {
            level: self.records[1],
            len,
            bytes: [0; Log::MAX_BYTES],
        };
        for (to, from) in line
            .bytes
            .iter_mut()
            .zip(self.records.range(HEADER..HEADER + usize::from(len)))
        {
            *to = *from;
        }
        Some(line)
    }

    fn history_record_at_pos(&self, cursor: u64) -> Option<(Record, u64)> {
        let aligned = cursor.max(self.history_start);
        let byte_offset = usize::try_from(aligned - self.history_start).ok()?;
        if byte_offset.checked_add(HEADER)? > self.history.len() {
            return None;
        }
        let len = self.history[byte_offset];
        if usize::from(len) > Log::MAX_BYTES {
            return None;
        }
        let level = self.history[byte_offset + 1];
        let start = byte_offset + HEADER;
        let end = start.checked_add(usize::from(len))?;
        if end > self.history.len() {
            return None;
        }
        let mut line = Record {
            level,
            len,
            bytes: [0; Log::MAX_BYTES],
        };
        for (to, from) in line.bytes.iter_mut().zip(self.history.range(start..end)) {
            *to = *from;
        }
        let next_pos = aligned.saturating_add((HEADER + usize::from(len)) as u64);
        Some((line, next_pos))
    }
}

// The registry requires Send + Sync, including on targets without atomic
// reference counts. Each host reserves one slot until its listener is gone.
static QUEUES: Mutex<RefCell<Vec<Option<Queue>>>> = Mutex::new(RefCell::new(Vec::new()));

#[derive(Clone, Copy)]
struct Listener(usize);

impl Listener {
    fn with<T>(&self, f: impl FnOnce(&mut Queue) -> T) -> T {
        critical_section::with(|cs| {
            let mut slots = QUEUES.borrow(cs).borrow_mut();
            f(slots[self.0].as_mut().expect("attached log queue"))
        })
    }
}

struct Lease {
    listener: Listener,
}

impl Lease {
    fn new() -> Self {
        let queue = Queue {
            generation: 0,
            live_active: false,
            records: VecDeque::with_capacity(QUEUE_BYTES),
            history: VecDeque::with_capacity(HISTORY_BYTES),
            history_start: 0,
            head: 0,
            dropped: 0,
        };
        critical_section::with(|cs| {
            let mut slots = QUEUES.borrow(cs).borrow_mut();
            let i = slots.iter().position(Option::is_none).unwrap_or_else(|| {
                slots.reserve_exact(1);
                slots.push(None);
                slots.len() - 1
            });
            slots[i] = Some(queue);
            Self {
                listener: Listener(i),
            }
        })
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        drop(critical_section::with(|cs| {
            QUEUES.borrow(cs).borrow_mut()[self.listener.0].take()
        }));
    }
}

impl Sink for Listener {
    fn emit(&self, event: &Event<'_>) {
        // User formatters may log too. Do not hold a queue borrow across them.
        let generation = self.with(|q| q.generation);
        let mut line = Record::new(event.meta.level);
        if !event.meta.target.is_empty() {
            let _ = write!(line, "[{}] ", prefix(event.meta.target, 48));
        }
        let _ = line.write_fmt(*event.args);
        self.with(|q| {
            if generation != q.generation {
                // Still retain startup/boot history across generation switches.
                q.enqueue_history(&line);
                return;
            }
            q.enqueue(&line);
        });
    }
}

pub(super) struct LogRelay {
    // Drop the listener before its slot can be reused.
    _subscription: Subscription,
    queue: Lease,
    retry_at: u64,
}

impl LogRelay {
    pub(super) fn new() -> Self {
        let queue = Lease::new();
        Self {
            _subscription: log::subscribe(queue.listener),
            queue,
            retry_at: 0,
        }
    }

    /// Reset the live streaming queue on handshake transitions while preserving
    /// retained pre-connect boot/runtime log history for `QueryLogHistory`.
    pub(super) fn reset(&mut self, active: bool) {
        self.retry_at = 0;
        self.queue.listener.with(|q| {
            q.generation = q.generation.wrapping_add(1);
            q.live_active = active;
            q.dropped = 0;
            q.records.clear();
            q.head = q.head.wrapping_add(1);
        });
    }

    /// Retain an explicitly sent `LiveHost::send_log` line inside the bounded
    /// pre-connect / recent log history ring for `QueryLogHistory`.
    pub(super) fn record_external(&self, level: u8, msg: &str) {
        let trimmed = prefix(msg, Log::MAX_BYTES);
        let mut line = Record {
            level,
            len: trimmed.len() as u8,
            bytes: [0; Log::MAX_BYTES],
        };
        line.bytes[..trimmed.len()].copy_from_slice(trimmed.as_bytes());
        self.queue.listener.with(|q| q.enqueue_history(&line));
    }

    /// Replay retained pre-connect and recent runtime log records in chronological order.
    pub(super) fn replay_history<L: LiveLink>(&self, tx: &mut DeviceTx<'_, L>, req_seq: u16) {
        let mut cursor = self.queue.listener.with(|q| q.history_start);
        let mut count = 0u32;
        while let Some((record, next_cursor)) = self
            .queue
            .listener
            .with(|q| q.history_record_at_pos(cursor))
        {
            cursor = next_cursor;
            if tx.try_log(record.level, record.text()).is_err() {
                tx.ack(req_seq, QueryLogHistory::ID, StatusCode::Busy, count);
                return;
            }
            count = count.saturating_add(1);
        }
        tx.ack(req_seq, QueryLogHistory::ID, StatusCode::Ok, count);
    }

    pub(super) fn poll<L: LiveLink>(&mut self, tx: &mut DeviceTx<'_, L>, now_ms: u64) {
        if now_ms < self.retry_at {
            return;
        }
        // Prefer fresh records. Report losses once the burst has subsided.
        let (head, record, dropped) = self.queue.listener.with(|q| (q.head, q.front(), q.dropped));
        let reporting_drops = record.is_none();
        let line = match record {
            Some(line) => line,
            None if dropped == 0 => return,
            None => {
                let mut summary = Record::new(Level::Warn);
                let _ = write!(summary, "[live] dropped {dropped} log record");
                if dropped != 1 {
                    let _ = summary.write_str("s");
                }
                summary
            }
        };
        if tx.try_log(line.level, line.text()).is_err() {
            self.retry_at = now_ms.saturating_add(BUSY_DELAY_MS);
            return;
        }
        // I/O runs outside the critical section. Logging from the transport
        // can evict the old head while its frame is being sent.
        self.queue.listener.with(|q| {
            if reporting_drops {
                q.dropped = q.dropped.saturating_sub(dropped);
            } else if q.head == head {
                q.discard_front();
            } else {
                q.dropped = q.dropped.saturating_sub(1);
            }
        });
    }
}
