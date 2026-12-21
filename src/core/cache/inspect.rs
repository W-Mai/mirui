use super::algorithm::Algorithm;
use super::budget::MaxSize;
use super::core::Cache;
use super::lookup::Lookup;
use super::stats::CacheStats;

/// Type-erased read-only view over a single cache instance. Consumers
/// (registry, dump tools, plugins) iterate `&dyn CacheInspect` without
/// caring about the concrete `K / V / A / L` parameters.
pub trait CacheInspect: 'static {
    fn cache_name(&self) -> &'static str;
    fn cache_stats(&self) -> &CacheStats;
    fn cache_len(&self) -> usize;
    fn cache_max_size(&self) -> &MaxSize;
}

impl<K, V, A, L> CacheInspect for Cache<K, V, A, L>
where
    K: 'static,
    V: 'static,
    A: Algorithm + 'static,
    L: Lookup<K> + 'static,
{
    fn cache_name(&self) -> &'static str {
        self.name().unwrap_or("<unnamed>")
    }
    fn cache_stats(&self) -> &CacheStats {
        self.stats()
    }
    fn cache_len(&self) -> usize {
        self.len()
    }
    fn cache_max_size(&self) -> &MaxSize {
        self.max_size()
    }
}

/// One entry point over multiple caches owned by the same container
/// (e.g. a backend with label + shape caches). Consumers iterate once
/// instead of poking each cache field by name. Default returns an
/// empty iterator so backends without caches need no override.
pub trait InspectCaches {
    fn inspect_caches(&self) -> impl Iterator<Item = (&'static str, &dyn CacheInspect)> + '_ {
        core::iter::empty()
    }
}

/// Owned snapshot of a single cache's observable state. `World`
/// resource carries a `Vec` of these so plugins / systems can read
/// stats without holding a live borrow into the backend.
#[derive(Debug, Clone, Copy)]
pub struct CacheStatsSnapshot {
    pub name: &'static str,
    pub stats: CacheStats,
    pub len: usize,
    pub max_size: MaxSize,
}

impl CacheStatsSnapshot {
    pub fn capture(cache: &dyn CacheInspect) -> Self {
        Self {
            name: cache.cache_name(),
            stats: *cache.cache_stats(),
            len: cache.cache_len(),
            max_size: *cache.cache_max_size(),
        }
    }
}

/// World resource: latest cache snapshots, refreshed by `App::run`
/// each rendered frame before `post_render`. Operation timings are published after business hooks and platform maintenance complete.
#[derive(Debug, Default)]
pub struct CacheRegistry {
    snapshots: alloc::vec::Vec<CacheStatsSnapshot>,
}

impl CacheRegistry {
    #[cfg(test)]
    pub(crate) fn refresh(&mut self, snapshots: impl Iterator<Item = CacheStatsSnapshot>) {
        self.snapshots.clear();
        self.snapshots.extend(snapshots);
        if self.snapshots.is_empty() {
            self.snapshots = alloc::vec::Vec::new();
        }
    }

    pub(crate) fn refresh_with(
        &mut self,
        fill: impl FnOnce(&mut alloc::vec::Vec<CacheStatsSnapshot>),
    ) {
        self.snapshots.clear();
        fill(&mut self.snapshots);
        if self.snapshots.is_empty() {
            self.snapshots = alloc::vec::Vec::new();
        }
    }

    pub fn snapshots(&self) -> &[CacheStatsSnapshot] {
        &self.snapshots
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/core/cache/inspect.rs"]
mod tests;
