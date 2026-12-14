//! A process-wide log listener with one bounded queue per attached host.
//! Format borrowed arguments synchronously, but leave all I/O to the host.

use alloc::collections::VecDeque;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::fmt::{self, Write};
use critical_section::Mutex;
use mirui::core::log::{self, Event, Level, Sink, Subscription};

use super::DeviceTx;
use crate::wire::{LiveLink, Log};

const CAPACITY: usize = 4;
const BUSY_DELAY_MS: u64 = 250;

pub(super) fn prefix(s: &str, limit: usize) -> &str {
    let mut end = limit.min(s.len());
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

struct Record {
    level: Level,
    len: u8,
    bytes: [u8; Log::MAX_BYTES],
}

impl Record {
    fn new(level: Level) -> Self {
        Self {
            level,
            len: 0,
            bytes: [0; Log::MAX_BYTES],
        }
    }

    fn text(&self) -> &str {
        core::str::from_utf8(&self.bytes[..usize::from(self.len)]).expect("formatted UTF-8")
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
    active: bool,
    records: VecDeque<Record>,
    dropped: u32,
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
            active: false,
            records: VecDeque::with_capacity(CAPACITY),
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
        let Some(generation) = self.with(|q| q.active.then_some(q.generation)) else {
            return;
        };
        // User formatters may log too. Do not hold a queue borrow across them.
        let mut line = Record::new(event.meta.level);
        if !event.meta.target.is_empty() {
            let _ = write!(line, "[{}] ", prefix(event.meta.target, 48));
        }
        let _ = line.write_fmt(*event.args);
        self.with(|q| {
            if generation != q.generation {
                return;
            }
            if q.records.len() == CAPACITY {
                q.records.pop_front();
                q.dropped = q.dropped.saturating_add(1);
            }
            q.records.push_back(line);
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

    pub(super) fn reset(&mut self, active: bool) {
        self.retry_at = 0;
        self.queue.listener.with(|q| {
            q.generation = q.generation.wrapping_add(1);
            q.active = active;
            q.dropped = 0;
            q.records.clear();
        });
    }

    pub(super) fn poll<L: LiveLink>(&mut self, tx: &mut DeviceTx<'_, L>, now_ms: u64) {
        if now_ms < self.retry_at {
            return;
        }
        // Prefer fresh records. Report losses once the burst has subsided.
        let next = self.queue.listener.with(|q| {
            q.records
                .pop_front()
                .ok_or_else(|| core::mem::take(&mut q.dropped))
        });
        let (line, lost_on_failure) = match next {
            Ok(line) => (line, 1),
            Err(0) => return,
            Err(count) => {
                let mut line = Record::new(Level::Warn);
                let _ = write!(line, "[live] dropped {count} log record");
                if count != 1 {
                    let _ = line.write_str("s");
                }
                (line, count)
            }
        };
        if tx.try_log(line.level as u8, line.text()).is_err() {
            self.retry_at = now_ms.saturating_add(BUSY_DELAY_MS);
            // A failed summary represents the same losses, plus any new ones
            // recorded by the sink while this frame was in flight.
            self.queue
                .listener
                .with(|q| q.dropped = q.dropped.saturating_add(lost_on_failure));
        }
    }
}
