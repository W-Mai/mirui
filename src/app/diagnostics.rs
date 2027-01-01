//! Cross-subsystem diagnostics snapshot: ECS storage accounting, text
//! cache residency, and walk-probe counters in one capture.
//!
//! Capture is diagnostic-only: it allocates one `Vec` for the storage
//! list and reads the walk counters without resetting them (call
//! [`crate::core::perf::take_walk_probe_stats`] or
//! [`DiagnosticsSnapshot::capture_and_take_walks`] when resetting per
//! measurement window). Numbers describe *retained capacity*, which is what
//! an allocator holds. Capacities are retained until an explicit opt-in
//! shrink (`World::shrink_all_storages`), so they describe the steady-state
//! footprint a heap probe sees. Owned model collections are not enumerable
//! from a `World` or `App`, so they are not aggregated here; use
//! `capacity_bytes`/`live_bytes` on the model collection types directly
//! (see [`DiagnosticsSnapshot::capture`]).

use alloc::vec::Vec;
use core::fmt;

use crate::core::perf::{WalkProbeStats, peek_walk_probe_stats, take_walk_probe_stats};
use crate::ecs::{StorageStats, World};

/// Point-in-time diagnostics capture taken from a [`World`].
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiagnosticsSnapshot {
    /// Currently alive entities.
    pub entities_alive: usize,
    /// Bytes retained by all component storages at current capacity.
    pub storage_capacity_bytes: usize,
    /// Live payload bytes across all component storages.
    pub storage_live_bytes: usize,
    /// Text layout cache resident bytes (0 when no text geometry output is installed).
    pub text_cache_bytes: usize,
    /// Per-storage accounting, largest retained capacity first.
    pub storages: Vec<StorageStats>,
    /// Walk counters captured with this snapshot (all zero unless the
    /// `perf` feature counted walks since the previous reset).
    pub walk: WalkProbeStats,
}

impl DiagnosticsSnapshot {
    fn capture_with_walk(world: &World, walk: WalkProbeStats) -> Self {
        let storages = world.storage_snapshot();
        let storage_capacity_bytes = storages
            .iter()
            .fold(0usize, |acc, s| acc.saturating_add(s.capacity_bytes));
        let storage_live_bytes = storages
            .iter()
            .fold(0usize, |acc, s| acc.saturating_add(s.live_bytes));
        Self {
            entities_alive: world.live_entity_count(),
            storage_capacity_bytes,
            storage_live_bytes,
            text_cache_bytes: crate::text::geometry::text_layout_cache_bytes(world),
            storages,
            walk,
        }
    }

    /// Capture from a world without resetting the global walk counters.
    ///
    /// Owned model collections (`ModelList`/`ModelMap` nested inside
    /// user models) are not reachable from a `World`/`App` — there is
    /// no owned-model registry — so they are not aggregated here.
    /// Per-collection totals are available via
    /// `capacity_bytes`/`live_bytes` on those types directly.
    pub fn capture(world: &World) -> Self {
        Self::capture_with_walk(world, peek_walk_probe_stats())
    }

    /// Capture from a world and atomically drain (reset to zero) the global
    /// walk counters for per-window profiling.
    pub fn capture_and_take_walks(world: &World) -> Self {
        Self::capture_with_walk(world, take_walk_probe_stats())
    }

    /// Render one `DIAG ...` summary line, one `WALK ...` counter line,
    /// and one line per storage (largest retained capacity first).
    pub fn format(&self, out: &mut dyn fmt::Write) -> fmt::Result {
        let w = &self.walk;
        writeln!(
            out,
            "DIAG entities={} storages={} live={}B cap={}B text={}B",
            self.entities_alive,
            self.storages.len(),
            self.storage_live_bytes,
            self.storage_capacity_bytes,
            self.text_cache_bytes,
        )?;
        writeln!(
            out,
            "WALK cand={} anc={} full={}/{} subscan={} po={}/{}/{} ack={}/{} poack={}/{} layout={} render={}/{} skip={} paints={}",
            w.visible_dirty_candidates,
            w.visible_dirty_ancestor_steps,
            w.collect_full_calls,
            w.collect_full_nodes,
            w.collect_subtree_scan_nodes,
            w.collect_paint_only_calls,
            w.collect_paint_only_candidates,
            w.collect_paint_only_updates,
            w.ack_full_calls,
            w.ack_full_nodes,
            w.ack_paint_only_calls,
            w.ack_paint_only_updates,
            w.layout_refresh_nodes,
            w.render_regions,
            w.render_node_entries,
            w.render_skipped_nodes,
            w.render_view_paints,
        )?;
        for (i, s) in self.storages.iter().enumerate() {
            #[cfg(feature = "std")]
            writeln!(
                out,
                "  #{} entries={} live={}B cap={}B {}",
                i, s.entries, s.live_bytes, s.capacity_bytes, s.type_name
            )?;
            #[cfg(not(feature = "std"))]
            writeln!(
                out,
                "  #{} entries={} live={}B cap={}B",
                i, s.entries, s.live_bytes, s.capacity_bytes
            )?;
        }
        Ok(())
    }
}

impl<B: crate::surface::Surface, F> crate::app::App<B, F> {
    /// Capture a diagnostics snapshot of this app's world (see
    /// [`DiagnosticsSnapshot::capture`]). Owned model collections
    /// nested inside user models cannot be aggregated here: `App`
    /// has no owned-model registry to iterate (models are per-type
    /// `RegisteredModel` components in the world).
    pub fn diagnostics_snapshot(&self) -> DiagnosticsSnapshot {
        DiagnosticsSnapshot::capture(&self.world)
    }

    /// Capture a diagnostics snapshot and atomically drain global walk counters.
    pub fn diagnostics_snapshot_and_take_walks(&self) -> DiagnosticsSnapshot {
        DiagnosticsSnapshot::capture_and_take_walks(&self.world)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/app/diagnostics.rs"]
mod tests;
