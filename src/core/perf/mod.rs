//! Bounded span recording and export. A capture has one consumer; additional producer threads register before tracing. All timestamps use `core::time`, which need not share the epoch of an application's custom `MonoClock`.

mod buffer;
mod decision;
#[cfg(any(feature = "perf", test))]
pub(crate) use decision::decision;
pub use decision::{DecisionOutcome, DecisionStorage, ResourceDecision, ResourceKind};
pub(crate) mod cpu;
mod observer;
mod record;
mod scope;
#[cfg(any(all(feature = "perf", feature = "sdl-gpu"), all(test, feature = "std")))]
pub(crate) use observer::transfer;
pub(crate) use observer::{report as observe_report, report_context};
pub use record::{
    ClockDomain, FeedbackKind, PlatformTimestamp, Record, RecordData, ScopeKind, SubmissionId,
    SubmissionOutcome, TransferKind, format_record,
};
pub(crate) use scope::{accepted, operation};
pub use scope::{display_presented, feedback, submission, wait};

fn invalid_scope(epoch: u64) {
    imp::invalid_scope(epoch);
}
#[cfg(not(feature = "std"))]
#[path = "embedded.rs"]
mod imp;
#[cfg(feature = "std")]
#[path = "host.rs"]
mod imp;

use alloc::{string::String, vec::Vec};
pub use buffer::TraceStatus;
use core::fmt::{self, Write};
pub use imp::{is_enabled, register_thread};
pub use mirui_macros::{trace_fn, trace_span};

pub(crate) fn thread_cpu_time_enabled() -> bool {
    imp::thread_cpu_time()
}
#[cfg(all(feature = "perf", target_has_atomic = "32"))]
use core::sync::atomic::{AtomicU32, Ordering};

/// Platform-safe 32-bit wrapping counter for walk probes.
///
/// Uses lock-free `AtomicU32` when the target provides 32-bit atomics, and
/// falls back to `critical_section::Mutex<Cell<u32>>` (zero `unsafe`) on
/// single-core MCUs without RV32A / atomic RMW instructions (such as
/// `riscv32imc-unknown-none-elf` / ESP32-C3).
#[cfg(feature = "perf")]
struct WalkCounter {
    #[cfg(target_has_atomic = "32")]
    inner: AtomicU32,
    #[cfg(not(target_has_atomic = "32"))]
    inner: critical_section::Mutex<core::cell::Cell<u32>>,
}

#[cfg(feature = "perf")]
impl WalkCounter {
    const fn new() -> Self {
        Self {
            #[cfg(target_has_atomic = "32")]
            inner: AtomicU32::new(0),
            #[cfg(not(target_has_atomic = "32"))]
            inner: critical_section::Mutex::new(core::cell::Cell::new(0)),
        }
    }

    #[inline(always)]
    fn add(&self, delta: u32) {
        #[cfg(target_has_atomic = "32")]
        {
            self.inner.fetch_add(delta, Ordering::Relaxed);
        }
        #[cfg(not(target_has_atomic = "32"))]
        {
            critical_section::with(|cs| {
                let cell = self.inner.borrow(cs);
                cell.set(cell.get().wrapping_add(delta));
            });
        }
    }

    #[inline(always)]
    fn load(&self) -> u32 {
        #[cfg(target_has_atomic = "32")]
        {
            self.inner.load(Ordering::Relaxed)
        }
        #[cfg(not(target_has_atomic = "32"))]
        {
            critical_section::with(|cs| self.inner.borrow(cs).get())
        }
    }

    #[inline(always)]
    fn swap_zero(&self) -> u32 {
        #[cfg(target_has_atomic = "32")]
        {
            self.inner.swap(0, Ordering::Relaxed)
        }
        #[cfg(not(target_has_atomic = "32"))]
        {
            critical_section::with(|cs| self.inner.borrow(cs).replace(0))
        }
    }
}

/// Diagnostic-only counters for the tree walks performed per frame
/// (visible-dirty probes, dirty collection, paint acknowledgement, layout
/// refresh, region rendering), for proving which walks actually run.
///
/// Counters are recorded only when the `perf` feature is enabled; in
/// default builds the instrumentation call sites compile away and
/// [`take_walk_probe_stats`] / [`peek_walk_probe_stats`] return all zeros.
/// Counts are `u32` and wrap on overflow; callers should take (reset)
/// regularly — e.g. once per batch of presented frames — and normalize by
/// frame count themselves. On targets with 32-bit atomics counters use
/// `AtomicU32`; on `no_std` targets without 32-bit atomic RMW (such as
/// `riscv32imc` / ESP32-C3) they fall back to `critical_section`.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct WalkProbeStats {
    /// Storage entities examined by `has_visible_dirty` (for both the
    /// `Dirty` and `VisualDirty` probes), stopping at the first visible
    /// match per call. Zero when the queried storage is empty/absent.
    pub visible_dirty_candidates: u32,
    /// Iterations of the ancestor walk in `is_visible_descendant`: one per
    /// entity checked (the candidate itself, then each parent) per
    /// candidate examined.
    pub visible_dirty_ancestor_steps: u32,
    /// Entries into the full dirty-collection walk
    /// (`collect_full_dirty_damage`).
    pub collect_full_calls: u32,
    /// Entries into `collect_dirty_walk`, including the root call and any
    /// call that returns immediately on an exhausted entity index.
    pub collect_full_nodes: u32,
    /// Entries into `scan_subtree_dirty` (offscreen-subtree scans during
    /// full collection), including immediate-return calls.
    pub collect_subtree_scan_nodes: u32,
    /// Entries into `try_collect_paint_only_damage`, including calls that
    /// bail to the full walk on a subtree-transforming dirty.
    pub collect_paint_only_calls: u32,
    /// Entries yielded by the `VisualDirty` storage iterator in the
    /// paint-only collector, up to and including a bailing
    /// transforms-subtree entry if one occurs.
    pub collect_paint_only_candidates: u32,
    /// Pushes into `snapshot.visual_dirty_updates` by the paint-only
    /// collector. A later transforms-subtree bail clears the vec but does
    /// not retract these counts.
    pub collect_paint_only_updates: u32,
    /// Entries into a full acknowledge walk (`acknowledge_full_snapshot`,
    /// or the layout fallback in `acknowledge_layout_fallback`).
    pub ack_full_calls: u32,
    /// Entries into `seed_prev_rect_walk`, including immediate-return calls.
    pub ack_full_nodes: u32,
    /// Entries into the paint-only acknowledge branch of `acknowledge_paint`.
    pub ack_paint_only_calls: u32,
    /// Alive entries of `snapshot.visual_dirty_updates` actually applied
    /// (coverage written, `VisualDirty` acknowledged) by the paint-only
    /// acknowledge branch.
    pub ack_paint_only_updates: u32,
    /// Nodes visited by `refresh_stable_layout_tree` or committed on the
    /// O(dirty) local-leaf fast path (`try_update_local_leaf_geometry`).
    pub layout_refresh_nodes: u32,
    /// Drawn regions / full-render passes (`draw_prepared_region` and
    /// `render_full_with`).
    pub render_regions: u32,
    /// Nodes taken in `draw_visible_tree_offset`'s iterative loop: one
    /// per node visit, including nodes that then skip or return.
    pub render_node_entries: u32,
    /// Snapshot nodes culled during paint (hidden, out-of-clip, blocked,
    /// zero-opacity, or satisfied by an offscreen cache blit): the summed
    /// entity-index advance across culled subtrees. Does not count two-pass
    /// exiting-child deferral or occlusion probes.
    pub render_skipped_nodes: u32,
    /// Actual `view.paint` invocations across both `render_views` and
    /// `dispatch_after_children_views`.
    pub render_view_paints: u32,
}

/// One [`WalkCounter`] plus its unit-probe function per entry.
/// `render_skipped_nodes` is excluded (its probe adds a
/// caller-supplied count) and is declared by hand after the invocation.
macro_rules! walk_probe_counters {
    ($($stat:ident => $probe:ident),+ $(,)?) => {
        $(
            #[cfg(feature = "perf")]
            static $stat: WalkCounter = WalkCounter::new();

            #[cfg(feature = "perf")]
            #[inline(always)]
            pub(crate) fn $probe() {
                $stat.add(1);
            }
        )+
    };
}

#[cfg(feature = "perf")]
static WALK_PROBE_RENDER_SKIPPED_NODES: WalkCounter = WalkCounter::new();

walk_probe_counters! {
    WALK_PROBE_VISIBLE_DIRTY_CANDIDATES => probe_visible_dirty_candidate,
    WALK_PROBE_VISIBLE_DIRTY_ANCESTOR_STEPS => probe_visible_dirty_ancestor_step,
    WALK_PROBE_COLLECT_FULL_CALLS => probe_collect_full_call,
    WALK_PROBE_COLLECT_FULL_NODES => probe_collect_full_node,
    WALK_PROBE_COLLECT_SUBTREE_SCAN_NODES => probe_collect_subtree_scan_node,
    WALK_PROBE_COLLECT_PAINT_ONLY_CALLS => probe_collect_paint_only_call,
    WALK_PROBE_COLLECT_PAINT_ONLY_CANDIDATES => probe_collect_paint_only_candidate,
    WALK_PROBE_COLLECT_PAINT_ONLY_UPDATES => probe_collect_paint_only_update,
    WALK_PROBE_ACK_FULL_CALLS => probe_ack_full_call,
    WALK_PROBE_ACK_FULL_NODES => probe_ack_full_node,
    WALK_PROBE_ACK_PAINT_ONLY_CALLS => probe_ack_paint_only_call,
    WALK_PROBE_ACK_PAINT_ONLY_UPDATES => probe_ack_paint_only_update,
    WALK_PROBE_LAYOUT_REFRESH_NODES => probe_layout_refresh_node,
    WALK_PROBE_RENDER_REGIONS => probe_render_region,
    WALK_PROBE_RENDER_NODE_ENTRIES => probe_render_node_entry,
    WALK_PROBE_RENDER_VIEW_PAINTS => probe_render_view_paint,
}

/// Non-destructively reads all walk-probe counters accumulated since the
/// previous [`take_walk_probe_stats`] call. Without the `perf` feature this
/// returns all zeros.
pub fn peek_walk_probe_stats() -> WalkProbeStats {
    #[cfg(feature = "perf")]
    let stats = WalkProbeStats {
        visible_dirty_candidates: WALK_PROBE_VISIBLE_DIRTY_CANDIDATES.load(),
        visible_dirty_ancestor_steps: WALK_PROBE_VISIBLE_DIRTY_ANCESTOR_STEPS.load(),
        collect_full_calls: WALK_PROBE_COLLECT_FULL_CALLS.load(),
        collect_full_nodes: WALK_PROBE_COLLECT_FULL_NODES.load(),
        collect_subtree_scan_nodes: WALK_PROBE_COLLECT_SUBTREE_SCAN_NODES.load(),
        collect_paint_only_calls: WALK_PROBE_COLLECT_PAINT_ONLY_CALLS.load(),
        collect_paint_only_candidates: WALK_PROBE_COLLECT_PAINT_ONLY_CANDIDATES.load(),
        collect_paint_only_updates: WALK_PROBE_COLLECT_PAINT_ONLY_UPDATES.load(),
        ack_full_calls: WALK_PROBE_ACK_FULL_CALLS.load(),
        ack_full_nodes: WALK_PROBE_ACK_FULL_NODES.load(),
        ack_paint_only_calls: WALK_PROBE_ACK_PAINT_ONLY_CALLS.load(),
        ack_paint_only_updates: WALK_PROBE_ACK_PAINT_ONLY_UPDATES.load(),
        layout_refresh_nodes: WALK_PROBE_LAYOUT_REFRESH_NODES.load(),
        render_regions: WALK_PROBE_RENDER_REGIONS.load(),
        render_node_entries: WALK_PROBE_RENDER_NODE_ENTRIES.load(),
        render_skipped_nodes: WALK_PROBE_RENDER_SKIPPED_NODES.load(),
        render_view_paints: WALK_PROBE_RENDER_VIEW_PAINTS.load(),
    };
    #[cfg(not(feature = "perf"))]
    let stats = WalkProbeStats::default();
    stats
}

/// Atomically returns all walk-probe counters accumulated since the
/// previous call and resets them to zero. Without the `perf` feature this
/// is a no-op returning all zeros.
pub fn take_walk_probe_stats() -> WalkProbeStats {
    #[cfg(feature = "perf")]
    let stats = WalkProbeStats {
        visible_dirty_candidates: WALK_PROBE_VISIBLE_DIRTY_CANDIDATES.swap_zero(),
        visible_dirty_ancestor_steps: WALK_PROBE_VISIBLE_DIRTY_ANCESTOR_STEPS.swap_zero(),
        collect_full_calls: WALK_PROBE_COLLECT_FULL_CALLS.swap_zero(),
        collect_full_nodes: WALK_PROBE_COLLECT_FULL_NODES.swap_zero(),
        collect_subtree_scan_nodes: WALK_PROBE_COLLECT_SUBTREE_SCAN_NODES.swap_zero(),
        collect_paint_only_calls: WALK_PROBE_COLLECT_PAINT_ONLY_CALLS.swap_zero(),
        collect_paint_only_candidates: WALK_PROBE_COLLECT_PAINT_ONLY_CANDIDATES.swap_zero(),
        collect_paint_only_updates: WALK_PROBE_COLLECT_PAINT_ONLY_UPDATES.swap_zero(),
        ack_full_calls: WALK_PROBE_ACK_FULL_CALLS.swap_zero(),
        ack_full_nodes: WALK_PROBE_ACK_FULL_NODES.swap_zero(),
        ack_paint_only_calls: WALK_PROBE_ACK_PAINT_ONLY_CALLS.swap_zero(),
        ack_paint_only_updates: WALK_PROBE_ACK_PAINT_ONLY_UPDATES.swap_zero(),
        layout_refresh_nodes: WALK_PROBE_LAYOUT_REFRESH_NODES.swap_zero(),
        render_regions: WALK_PROBE_RENDER_REGIONS.swap_zero(),
        render_node_entries: WALK_PROBE_RENDER_NODE_ENTRIES.swap_zero(),
        render_skipped_nodes: WALK_PROBE_RENDER_SKIPPED_NODES.swap_zero(),
        render_view_paints: WALK_PROBE_RENDER_VIEW_PAINTS.swap_zero(),
    };
    #[cfg(not(feature = "perf"))]
    let stats = WalkProbeStats::default();
    stats
}

#[cfg(feature = "perf")]
#[inline(always)]
pub(crate) fn probe_add_render_skipped_nodes(count: u32) {
    WALK_PROBE_RENDER_SKIPPED_NODES.add(count);
}

/// Default bytes per registered producer, including export and aggregation workspace. The workspace is shared by the capture, so additional producers conservatively leave the same allowance unused.
pub const DEFAULT_TRACE_BUDGET: usize = if cfg!(feature = "std") {
    128 * 1024
} else {
    8 * 1024
};
const BATCH: usize = 8;

#[derive(Clone, Copy, Debug)]
pub struct PerfEvent {
    pub name: &'static str,
    pub start_ns: u64,
    pub end_ns: u64,
    pub depth: u8,
}
impl PerfEvent {
    const EMPTY: Self = Self {
        name: "",
        start_ns: 0,
        end_ns: 0,
        depth: 0,
    };
}

/// Capture-local logical track. Empty drain batches carry the track's status exactly once per drain. A logical track is not an operating-system thread identifier.
#[derive(Clone, Copy, Debug)]
pub struct BatchInfo {
    pub capture: u64,
    pub track: u64,
    /// Native process ID, or zero when identities are local to the exported source.
    pub process: u32,
    pub os_thread: Option<u64>,
    pub registered_tracks: u64,
    pub status: TraceStatus,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaptureError {
    InUse,
    Capacity,
    Inactive,
    Exhausted,
}

/// One span. Disabled guards never become active after a capture is started.
pub struct Guard {
    ticket: Option<imp::Ticket>,
    name: &'static str,
    start_ns: u64,
    depth: u8,
    valid_clock: bool,
    // A scope must close on its originating thread.
    _thread: core::marker::PhantomData<*mut ()>,
}

macro_rules! perf_detail_span {
    ($name:literal) => {
        #[cfg(feature = "perf")]
        $crate::trace_span!($name);
    };
    ($name:literal, $body:block) => {{
        #[cfg(feature = "perf")]
        {
            $crate::trace_span!($name, $body)
        }
        #[cfg(not(feature = "perf"))]
        {
            $body
        }
    }};
}
pub(crate) use perf_detail_span;

#[cold]
#[inline(never)]
pub fn enter(name: &'static str) -> Guard {
    let entry = imp::enter();
    let start = entry
        .as_ref()
        .and_then(|_| crate::core::time::try_clock_now_ns());
    let (ticket, depth) = entry.map_or((None, 0), |(ticket, depth)| (Some(ticket), depth));
    Guard {
        ticket,
        name,
        start_ns: start.unwrap_or(0),
        depth,
        valid_clock: start.is_some(),
        _thread: core::marker::PhantomData,
    }
}

impl Guard {
    #[cold]
    #[inline(never)]
    fn finish(&mut self, ticket: imp::Ticket) {
        let end = crate::core::time::try_clock_now_ns();
        let event = PerfEvent {
            name: self.name,
            start_ns: self.start_ns,
            end_ns: end.unwrap_or(0),
            depth: self.depth,
        };
        if imp::exit(ticket, event, self.valid_clock && end.is_some()) {
            crate::core::log::dispatch_span(&crate::core::log::SpanRecord {
                name: event.name,
                start_ns: event.start_ns,
                end_ns: event.end_ns,
                depth: event.depth,
            });
        }
    }
}

impl Drop for Guard {
    #[inline(always)]
    fn drop(&mut self) {
        if let Some(ticket) = self.ticket.take() {
            self.finish(ticket);
        }
    }
}

pub fn clock_now_ns() -> u64 {
    crate::core::time::clock_now_ns()
}

/// Inclusive wall totals. Parent and child totals overlap and must not be added together.
#[derive(Clone, Copy, Default)]
pub struct StageStat {
    pub name: &'static str,
    pub count: u32,
    pub total_ns: u64,
    pub last_ns: u64,
    pub min_ns: u64,
    pub max_ns: u64,
}

/// Cumulative capture losses. Open scopes can legitimately cross drain boundaries; they prevent a drain batch from being described as a complete tree.
#[derive(Clone, Copy, Debug, Default)]
pub struct CaptureStatus {
    pub dropped: u64,
    pub invalid: u64,
    pub aggregation_dropped: u64,
    pub encoding_dropped: u64,
    pub open_scopes: u64,
    pub registered_tracks: u64,
}

/// Sole consumer of the existing trace stream. Storage is prepared once, recording drops on capacity, and draining reuses workspace without holding a producer lock across sinks.
pub struct Capture {
    epoch: u64,
    scratch: [Record; BATCH],
    encoded: String,
    stats: Vec<StageStat>,
    status: CaptureStatus,
    allocated_bytes: usize,
    capacity: usize,
    _thread: core::marker::PhantomData<*mut ()>,
}

impl Capture {
    /// Start a capture and register this thread. Fails rather than taking an existing consumer's stream. Budgets cover recorder payloads, scratch, encoding, aggregation and registration overhead; allocator headers and user-owned sinks are excluded.
    pub fn new(budget: usize) -> Result<Self, CaptureError> {
        let fixed = core::mem::size_of::<Self>() + imp::OVERHEAD;
        let available = budget.checked_sub(fixed).ok_or(CaptureError::Capacity)?;
        let encoding = (available / 8).min(4096);
        let aggregates = (available / 8 / core::mem::size_of::<StageStat>()).min(128);
        if encoding < 512 || aggregates == 0 {
            return Err(CaptureError::Capacity);
        }
        let mut encoded = String::new();
        encoded
            .try_reserve_exact(encoding)
            .map_err(|_| CaptureError::Capacity)?;
        let mut stats: Vec<StageStat> = Vec::new();
        stats
            .try_reserve_exact(aggregates)
            .map_err(|_| CaptureError::Capacity)?;
        let overhead =
            fixed + encoded.capacity() + stats.capacity() * core::mem::size_of::<StageStat>();
        let capacity = budget.checked_sub(overhead).ok_or(CaptureError::Capacity)?
            / core::mem::size_of::<Record>();
        if capacity == 0 {
            return Err(CaptureError::Capacity);
        }
        let epoch = imp::start(capacity)?;
        Ok(Self {
            epoch,
            scratch: [Record::EMPTY; BATCH],
            encoded,
            stats,
            status: CaptureStatus::default(),
            allocated_bytes: overhead + capacity * core::mem::size_of::<Record>(),
            capacity,
            _thread: core::marker::PhantomData,
        })
    }

    pub fn id(&self) -> u64 {
        self.epoch
    }

    /// Enable CPU reads at coarse diagnostic scopes. Unsupported platforms keep the measurement unavailable.
    pub fn set_thread_cpu_time(&mut self, enabled: bool) {
        imp::set_thread_cpu_time(self.epoch, enabled);
    }
    pub fn accounted_bytes_per_thread(&self) -> usize {
        self.allocated_bytes
    }
    pub fn event_capacity(&self) -> usize {
        self.capacity
    }
    pub fn status(&self) -> CaptureStatus {
        self.status
    }
    pub fn stage_stats(&self) -> &[StageStat] {
        &self.stats
    }
    pub fn sort_stage_stats(&mut self) {
        crate::core::sort::heapsort_by(&mut self.stats, |a, b| b.total_ns.cmp(&a.total_ns));
    }
    pub fn clear_stage_stats(&mut self) {
        self.stats.clear();
    }

    /// Stop new spans without discarding buffered records. Outstanding guards become incomplete; they cannot write into a subsequent capture. Drain before dropping to export the tail.
    pub fn stop(&mut self) {
        imp::stop(self.epoch);
    }

    /// Drain a bounded snapshot from each registered producer. The borrowed slice is valid only during the callback. User-retained copies and custom sink memory are outside the recorder budget.
    pub fn drain_events(&mut self, mut visitor: impl FnMut(BatchInfo, &[Record])) {
        self.status.open_scopes = 0;
        let status = &mut self.status;
        imp::drain(self.epoch, &mut self.scratch, &mut |info, events| {
            if events.is_empty() {
                record_status(status, info);
            }
            visitor(info, events);
        });
    }

    /// Aggregate inclusive spans and optionally export bounded newline-delimited JSON batches. Raw records, aggregation and encoding share the configured budget. A sink can receive multiple batches per operation.
    pub fn drain(&mut self, mut sink: Option<&mut dyn FnMut(&str)>) {
        let start = crate::core::time::try_clock_now_ns();
        let mut aggregate_cost = Some(0);
        let mut encode_cost = Some(0);
        let sink_cost = core::cell::Cell::new(Some(0));
        let has_sink = sink.is_some();
        let mut timed_sink = |batch: &str| {
            let mut cost = sink_cost.get();
            observer::measure(&mut cost, || {
                if let Some(sink) = &mut sink {
                    sink(batch);
                }
            });
            sink_cost.set(cost);
        };
        let mut sink = has_sink.then_some(&mut timed_sink as &mut dyn FnMut(&str));
        let mut business_records = false;
        self.status.open_scopes = 0;
        let status = &mut self.status;
        let stats = &mut self.stats;
        let encoded = &mut self.encoded;
        imp::drain(self.epoch, &mut self.scratch, &mut |info, events| {
            business_records |= events
                .iter()
                .any(|event| !matches!(event.data, RecordData::Observation { .. }));
            if events.is_empty() {
                record_status(status, info);
                if sink.is_some() {
                    observer::measure(&mut encode_cost, || {
                        encode_record(encoded, &mut sink, status, |w| format_status(info, w))
                    });
                }
            }
            observer::measure(&mut aggregate_cost, || {
                for event in events {
                    if let Some(span) = event.span() {
                        accumulate(stats, span, status);
                    }
                }
            });
            if sink.is_some() {
                observer::measure(&mut encode_cost, || {
                    for event in events {
                        encode_record(encoded, &mut sink, status, |w| {
                            format_record(info, event, w)
                        });
                    }
                });
            }
        });
        observer::measure(&mut encode_cost, || {
            if sink.is_some() {
                let snapshot = *status;
                encode_record(encoded, &mut sink, status, |w| {
                    write!(
                        w,
                        r#"{{"name":"trace.capture","ph":"M","pid":{},"tid":0,"args":{{"capture":{},"bytes_per_thread":{},"registered_tracks":{},"dropped":{},"invalid":{},"aggregation_dropped":{},"encoding_dropped":{},"open_scopes":{},"observer_delivery":"next-drain; final sink uncovered"}}}}"#,
                        process_id(),
                        self.epoch,
                        self.allocated_bytes,
                        snapshot.registered_tracks,
                        snapshot.dropped,
                        snapshot.invalid,
                        snapshot.aggregation_dropped,
                        snapshot.encoding_dropped,
                        snapshot.open_scopes
                    )
                });
            }
            flush_encoded(encoded, &mut sink);
        });
        // A drain of observer records alone must terminate rather than recursively trace its own export.
        if business_records && imp::is_enabled() {
            let total = start
                .zip(crate::core::time::try_clock_now_ns())
                .and_then(|(a, b)| b.checked_sub(a));
            let encoding = encode_cost
                .zip(sink_cost.get())
                .and_then(|(a, b)| a.checked_sub(b));
            let draining = total
                .zip(aggregate_cost)
                .zip(encode_cost)
                .and_then(|((a, b), c)| a.checked_sub(b)?.checked_sub(c));
            for (name, cost) in [
                ("probe.drain", draining),
                ("probe.aggregate", aggregate_cost),
                ("probe.encode", encoding),
                ("probe.sink", sink_cost.get()),
            ] {
                observer::record(name, cost);
            }
        }
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        imp::release(self.epoch);
    }
}

fn record_status(status: &mut CaptureStatus, info: BatchInfo) {
    status.dropped = status.dropped.saturating_add(info.status.dropped);
    status.invalid = status.invalid.saturating_add(info.status.invalid);
    status.open_scopes += u64::from(info.status.open_scopes);
    status.registered_tracks = info.registered_tracks;
}

fn accumulate(stats: &mut Vec<StageStat>, event: &PerfEvent, status: &mut CaptureStatus) {
    let duration = event.end_ns - event.start_ns;
    if let Some(stat) = stats.iter_mut().find(|s| s.name == event.name) {
        let Some(count) = stat.count.checked_add(1) else {
            status.aggregation_dropped += 1;
            return;
        };
        let Some(total) = stat.total_ns.checked_add(duration) else {
            status.aggregation_dropped += 1;
            return;
        };
        stat.count = count;
        stat.total_ns = total;
        stat.last_ns = duration;
        stat.min_ns = stat.min_ns.min(duration);
        stat.max_ns = stat.max_ns.max(duration);
    } else if stats.len() < stats.capacity() {
        stats.push(StageStat {
            name: event.name,
            count: 1,
            total_ns: duration,
            last_ns: duration,
            min_ns: duration,
            max_ns: duration,
        });
    } else {
        status.aggregation_dropped = status.aggregation_dropped.saturating_add(1);
    }
}

struct Bounded<'a>(&'a mut String);
impl Write for Bounded<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if s.len() > self.0.capacity() - self.0.len() {
            return Err(fmt::Error);
        }
        self.0.push_str(s);
        Ok(())
    }
}
fn flush_encoded(encoded: &mut String, sink: &mut Option<&mut dyn FnMut(&str)>) {
    if !encoded.is_empty() {
        if let Some(sink) = sink {
            sink(encoded);
        }
        encoded.clear();
    }
}
fn encode_record(
    encoded: &mut String,
    sink: &mut Option<&mut dyn FnMut(&str)>,
    status: &mut CaptureStatus,
    write: impl Fn(&mut Bounded<'_>) -> fmt::Result,
) {
    let start = encoded.len();
    if write(&mut Bounded(encoded))
        .and_then(|()| Bounded(encoded).write_char('\n'))
        .is_ok()
    {
        return;
    }
    encoded.truncate(start);
    flush_encoded(encoded, sink);
    if write(&mut Bounded(encoded))
        .and_then(|()| Bounded(encoded).write_char('\n'))
        .is_err()
    {
        encoded.clear();
        status.encoding_dropped = status.encoding_dropped.saturating_add(1);
    }
}

/// Fractional microseconds preserve nanosecond precision without floating-point timestamp rounding.
pub fn format_chrome_event(
    info: BatchInfo,
    sequence: u64,
    event: &PerfEvent,
    w: &mut impl Write,
) -> fmt::Result {
    w.write_str(r#"{"name":""#)?;
    write_json_escaped(event.name, w)?;
    let duration = event.end_ns.saturating_sub(event.start_ns);
    write!(
        w,
        r#"","cat":"mirui.wall","ph":"X","pid":{},"tid":{},"ts":{}.{:03},"dur":{}.{:03},"args":{{"capture":{},"sequence":{},"depth":{},"clock":"mirui.core","instrumented":true}}}}"#,
        info.process,
        info.track,
        event.start_ns / 1000,
        event.start_ns % 1000,
        duration / 1000,
        duration % 1000,
        info.capture,
        sequence,
        event.depth
    )
}

fn format_status(info: BatchInfo, w: &mut impl Write) -> fmt::Result {
    write!(
        w,
        r#"{{"name":"trace.status","ph":"M","pid":{},"tid":{},"args":{{"schema":1,"capture":{},"logical_track":{},"registered_tracks":{},"dropped":{},"invalid":{},"open_scopes":{},"closed":{},"thread_cpu":"{}","gpu":"unavailable","display":"native-feedback-only","os_thread":"#,
        info.process,
        info.track,
        info.capture,
        info.track,
        info.registered_tracks,
        info.status.dropped,
        info.status.invalid,
        info.status.open_scopes,
        info.status.closed,
        cpu::capability()
    )?;
    if let Some(id) = info.os_thread {
        write!(w, "{id}")?;
    } else {
        w.write_str("null")?;
    }
    write!(
        w,
        r#", "process_identity":"{}"}}}}"#,
        if info.process == 0 {
            "source-local"
        } else {
            "native"
        }
    )
}

fn write_json_escaped(s: &str, w: &mut impl Write) -> fmt::Result {
    for c in s.chars() {
        match c {
            '"' => w.write_str(r#"\""#)?,
            '\\' => w.write_str(r"\\")?,
            '\n' => w.write_str(r"\n")?,
            '\r' => w.write_str(r"\r")?,
            '\t' => w.write_str(r"\t")?,
            c if (c as u32) < 0x20 => write!(w, "\\u{:04x}", c as u32)?,
            c => w.write_char(c)?,
        }
    }
    Ok(())
}

fn process_id() -> u32 {
    #[cfg(all(feature = "std", not(target_arch = "wasm32")))]
    {
        std::process::id()
    }
    #[cfg(any(not(feature = "std"), target_arch = "wasm32"))]
    {
        0
    }
}

#[cfg(all(test, feature = "std"))]
#[path = "../../../tests/unit/core/perf/tests.rs"]
pub(crate) mod tests;
