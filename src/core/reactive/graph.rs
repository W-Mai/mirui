//! Bounded dependency storage for the ambient reactive runtime.
//!
//! A shared source has one identity and one value. Each owner partition keeps
//! only a source proxy, so an owner can subscribe without copying that value.

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use crate::ecs::world::WorldId;

use super::Subscriber;
use super::identity::SlotId;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PartitionKey {
    Shared,
    Owner { world: WorldId, epoch: u64 },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct SourceKey {
    pub(super) partition: PartitionKey,
    pub(super) slot: SlotId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ConsumerKey {
    pub partition: PartitionKey,
    pub slot: SlotId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum CapacityKind {
    Owners,
    Sources,
    Consumers,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PendingKind {
    Any,
    NonComputed,
    Computed,
}

impl PendingKind {
    fn matches(self, target: Subscriber) -> bool {
        match self {
            Self::Any => true,
            Self::NonComputed => !matches!(target, Subscriber::Computed(_)),
            Self::Computed => matches!(target, Subscriber::Computed(_)),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum GraphError {
    Full {
        partition: PartitionKey,
        kind: CapacityKind,
        limit: usize,
    },
    MissingOwner(WorldId),
    DuplicateOwner(WorldId),
    StaleSource,
    StaleConsumer,
    CrossOwner {
        source: PartitionKey,
        consumer: PartitionKey,
    },
    UnownedWidget,
    CapacityOverflow,
    IdentityExhausted,
    Allocation,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct GraphCapacity {
    pub shared_sources: usize,
    pub shared_consumers: usize,
    pub owner_sources: usize,
    pub owner_consumers: usize,
    pub owners: usize,
}

impl GraphCapacity {
    pub const fn new(
        shared_sources: usize,
        shared_consumers: usize,
        owner_sources: usize,
        owner_consumers: usize,
        owners: usize,
    ) -> Self {
        Self {
            shared_sources,
            shared_consumers,
            owner_sources,
            owner_consumers,
            owners,
        }
    }
}

const NO_FREE_SLOT: u32 = u32::MAX;

#[derive(Clone, Copy)]
struct SourceNode {
    generation: u32,
    live: bool,
    next_free: u32,
}

#[derive(Clone, Copy)]
struct ConsumerNode {
    generation: u32,
    live: bool,
    pending: bool,
    target: Subscriber,
    automatic: bool,
    // Zero proves empty; values above the inline capacity require a full scan.
    // When `!live`, `dependency_slots[0]` stores the intrusive free-list `next` link.
    dependency_count: u8,
    dependency_slots: [u32; 2],
}

struct BitGraph {
    sources: Vec<SourceNode>,
    consumers: Vec<ConsumerNode>,
    rows: Vec<u64>,
    pending: VecDeque<SlotId>,
    free_source_head: u32,
    free_consumer_head: u32,
    free_consumer_count: usize,
    source_limit: usize,
    consumer_limit: usize,
    words_per_row: usize,
}

struct BitGraphGrowth {
    sources: Option<Vec<SourceNode>>,
    consumers: Option<Vec<ConsumerNode>>,
    rows: Option<Vec<u64>>,
    pending: Option<VecDeque<SlotId>>,
    source_limit: usize,
    consumer_limit: usize,
    words_per_row: usize,
}

fn slot_capacity(current: usize, required: usize) -> usize {
    if required <= current {
        current
    } else {
        required.max(current.saturating_add(current / 2).min(u32::MAX as usize))
    }
}

struct OwnerPartition {
    key: PartitionKey,
    graph: BitGraph,
    consumer_revision: u64,
    reclamation: Option<[u64; 2]>,
    // Indexed by the shared source slot; None denotes a removed source.
    shared_sources: Vec<Option<SlotId>>,
}

/// One shared partition and independent queues for each World owner.
pub(super) struct ReactiveGraph {
    shared: BitGraph,
    owners: Vec<OwnerPartition>,
    capacity: GraphCapacity,
    next_owner_epoch: u64,
}

impl BitGraph {
    const fn new() -> Self {
        Self {
            sources: Vec::new(),
            consumers: Vec::new(),
            rows: Vec::new(),
            pending: VecDeque::new(),
            free_source_head: NO_FREE_SLOT,
            free_consumer_head: NO_FREE_SLOT,
            free_consumer_count: 0,
            source_limit: 0,
            consumer_limit: 0,
            words_per_row: 0,
        }
    }

    fn try_new(source_limit: usize, consumer_limit: usize) -> Result<Self, GraphError> {
        let mut graph = Self::new();
        let growth = graph.prepare_growth(source_limit, consumer_limit)?;
        graph.apply_growth(growth);
        Ok(graph)
    }

    fn validate_limits(source_limit: usize, consumer_limit: usize) -> Result<(), GraphError> {
        if source_limit > u32::MAX as usize || consumer_limit > u32::MAX as usize {
            return Err(GraphError::CapacityOverflow);
        }
        Ok(())
    }

    fn needs_storage_growth(&self, source_limit: usize, consumer_limit: usize) -> bool {
        self.sources.capacity() < source_limit
            || self.consumers.capacity() < consumer_limit
            || self.pending.capacity() < consumer_limit
            || self.words_per_row < consumer_limit.div_ceil(64)
    }

    fn prepare_growth(
        &self,
        source_limit: usize,
        consumer_limit: usize,
    ) -> Result<BitGraphGrowth, GraphError> {
        Self::validate_limits(source_limit, consumer_limit)?;
        if source_limit < self.source_limit || consumer_limit < self.consumer_limit {
            return Err(GraphError::CapacityOverflow);
        }
        let source_capacity = slot_capacity(self.sources.capacity(), source_limit);
        let consumer_capacity = slot_capacity(self.consumers.capacity(), consumer_limit);
        let words_per_row = self.words_per_row.max(consumer_limit.div_ceil(64));
        let row_words = source_capacity
            .checked_mul(words_per_row)
            .ok_or(GraphError::CapacityOverflow)?;
        let sources = if source_capacity > self.sources.capacity() {
            let mut sources = Vec::new();
            sources
                .try_reserve_exact(source_capacity)
                .map_err(|_| GraphError::Allocation)?;
            sources.extend_from_slice(&self.sources);
            Some(sources)
        } else {
            None
        };
        let consumers = if consumer_capacity > self.consumers.capacity() {
            let mut consumers = Vec::new();
            consumers
                .try_reserve_exact(consumer_capacity)
                .map_err(|_| GraphError::Allocation)?;
            consumers.extend_from_slice(&self.consumers);
            Some(consumers)
        } else {
            None
        };
        let rows = if row_words > self.rows.len() || words_per_row != self.words_per_row {
            let mut rows = Vec::new();
            rows.try_reserve_exact(row_words)
                .map_err(|_| GraphError::Allocation)?;
            rows.resize(row_words, 0);
            for source in 0..self.sources.len() {
                let old = self.row(source);
                let start = source * words_per_row;
                rows[start..start + old.len()].copy_from_slice(old);
            }
            Some(rows)
        } else {
            None
        };
        let pending = if consumer_limit > self.pending.capacity() {
            let mut pending = VecDeque::new();
            pending
                .try_reserve(slot_capacity(self.pending.capacity(), consumer_limit))
                .map_err(|_| GraphError::Allocation)?;
            pending.extend(self.pending.iter().copied());
            Some(pending)
        } else {
            None
        };
        Ok(BitGraphGrowth {
            sources,
            consumers,
            rows,
            pending,
            source_limit,
            consumer_limit,
            words_per_row,
        })
    }

    fn apply_growth(&mut self, growth: BitGraphGrowth) {
        if let Some(sources) = growth.sources {
            self.sources = sources;
        }
        if let Some(consumers) = growth.consumers {
            self.consumers = consumers;
        }
        if let Some(rows) = growth.rows {
            self.rows = rows;
        }
        if let Some(pending) = growth.pending {
            self.pending = pending;
        }
        self.source_limit = growth.source_limit;
        self.consumer_limit = growth.consumer_limit;
        self.words_per_row = growth.words_per_row;
    }

    #[inline]
    fn can_add_source(&self) -> bool {
        self.free_source_head != NO_FREE_SLOT || self.sources.len() < self.source_limit
    }

    #[inline]
    fn can_add_consumer(&self) -> bool {
        self.free_consumer_head != NO_FREE_SLOT || self.consumers.len() < self.consumer_limit
    }

    #[inline]
    fn available_consumer_slots(&self) -> usize {
        self.free_consumer_count + (self.consumer_limit - self.consumers.len())
    }

    fn add_source(&mut self, partition: PartitionKey) -> Result<SlotId, GraphError> {
        let mut reused = None;
        while self.free_source_head != NO_FREE_SLOT {
            let slot = self.free_source_head;
            let node = &mut self.sources[slot as usize];
            self.free_source_head = node.next_free;
            node.next_free = NO_FREE_SLOT;
            if !node.live && node.generation < u32::MAX {
                node.generation += 1;
                node.live = true;
                reused = Some(SlotId {
                    slot,
                    generation: node.generation,
                });
                break;
            }
        }
        let id = if let Some(id) = reused {
            id
        } else {
            if self.sources.len() == self.source_limit {
                return Err(GraphError::Full {
                    partition,
                    kind: CapacityKind::Sources,
                    limit: self.source_limit,
                });
            }
            let slot = self.sources.len() as u32;
            self.sources.push(SourceNode {
                generation: 1,
                live: true,
                next_free: NO_FREE_SLOT,
            });
            SlotId {
                slot,
                generation: 1,
            }
        };
        self.row_mut(id.slot as usize).fill(0);
        Ok(id)
    }

    fn add_consumer(
        &mut self,
        partition: PartitionKey,
        target: Subscriber,
        automatic: bool,
    ) -> Result<SlotId, GraphError> {
        let mut reused = None;
        while self.free_consumer_head != NO_FREE_SLOT {
            let slot = self.free_consumer_head;
            let node = &mut self.consumers[slot as usize];
            self.free_consumer_head = node.dependency_slots[0];
            node.dependency_slots[0] = 0;
            self.free_consumer_count = self.free_consumer_count.saturating_sub(1);
            if !node.live && node.generation < u32::MAX {
                node.generation += 1;
                node.live = true;
                node.pending = false;
                node.target = target;
                node.automatic = automatic;
                debug_assert_eq!(
                    node.dependency_count, 0,
                    "removed consumers have empty columns"
                );
                reused = Some(SlotId {
                    slot,
                    generation: node.generation,
                });
                break;
            }
        }
        let id = if let Some(id) = reused {
            id
        } else {
            if self.consumers.len() == self.consumer_limit {
                return Err(GraphError::Full {
                    partition,
                    kind: CapacityKind::Consumers,
                    limit: self.consumer_limit,
                });
            }
            let slot = self.consumers.len() as u32;
            self.consumers.push(ConsumerNode {
                generation: 1,
                live: true,
                pending: false,
                target,
                automatic,
                dependency_count: 0,
                dependency_slots: [0; 2],
            });
            SlotId {
                slot,
                generation: 1,
            }
        };
        self.clear_column(id.slot as usize);
        Ok(id)
    }

    fn source_is_live(&self, id: SlotId) -> bool {
        self.sources
            .get(id.slot as usize)
            .is_some_and(|node| node.live && node.generation == id.generation)
    }

    fn consumer_is_live(&self, id: SlotId) -> bool {
        self.consumers
            .get(id.slot as usize)
            .is_some_and(|node| node.live && node.generation == id.generation)
    }

    fn remove_source(&mut self, id: SlotId) -> Result<(), GraphError> {
        if !self.source_is_live(id) {
            return Err(GraphError::StaleSource);
        }
        let node = &mut self.sources[id.slot as usize];
        node.live = false;
        if node.generation < u32::MAX {
            node.next_free = self.free_source_head;
            self.free_source_head = id.slot;
        } else {
            node.next_free = NO_FREE_SLOT;
        }
        self.row_mut(id.slot as usize).fill(0);
        Ok(())
    }

    fn renew_source(&mut self, id: SlotId) -> Result<SlotId, GraphError> {
        if !self.source_is_live(id) {
            return Err(GraphError::StaleSource);
        }
        self.row_mut(id.slot as usize).fill(0);
        let node = &mut self.sources[id.slot as usize];
        let Some(generation) = node.generation.checked_add(1) else {
            node.live = false;
            return Err(GraphError::IdentityExhausted);
        };
        node.generation = generation;
        Ok(SlotId {
            slot: id.slot,
            generation,
        })
    }

    fn remove_consumer(&mut self, id: SlotId) -> Result<(), GraphError> {
        self.clear_consumer(id)?;
        let node = &mut self.consumers[id.slot as usize];
        node.live = false;
        node.pending = false;
        if node.generation < u32::MAX {
            node.dependency_slots[0] = self.free_consumer_head;
            self.free_consumer_head = id.slot;
            self.free_consumer_count += 1;
        } else {
            node.dependency_slots[0] = NO_FREE_SLOT;
        }
        self.pending.retain(|queued| *queued != id);
        Ok(())
    }

    fn subscribe(&mut self, source: SlotId, consumer: SlotId) -> Result<(), GraphError> {
        if !self.source_is_live(source) {
            return Err(GraphError::StaleSource);
        }
        if !self.consumer_is_live(consumer) {
            return Err(GraphError::StaleConsumer);
        }
        let index = source.slot as usize * self.words_per_row + consumer.slot as usize / 64;
        let bit = 1u64 << (consumer.slot % 64);
        if self.rows[index] & bit != 0 {
            return Ok(());
        }
        let node = &mut self.consumers[consumer.slot as usize];
        if node.dependency_count as usize <= node.dependency_slots.len() {
            let mut live = 0;
            for index in 0..node.dependency_count as usize {
                let slot = node.dependency_slots[index];
                if self.rows[slot as usize * self.words_per_row + consumer.slot as usize / 64] & bit
                    != 0
                {
                    node.dependency_slots[live] = slot;
                    live += 1;
                }
            }
            if live < node.dependency_slots.len() {
                node.dependency_slots[live] = source.slot;
            }
            node.dependency_count = (live + 1) as u8;
        }
        self.rows[index] |= bit;
        Ok(())
    }

    fn clear_consumer(&mut self, consumer: SlotId) -> Result<(), GraphError> {
        if !self.consumer_is_live(consumer) {
            return Err(GraphError::StaleConsumer);
        }
        self.clear_column(consumer.slot as usize);
        Ok(())
    }

    fn clear_column(&mut self, consumer_slot: usize) {
        let node = &self.consumers[consumer_slot];
        if node.dependency_count == 0 {
            return;
        }
        let word = consumer_slot / 64;
        let mask = !(1u64 << (consumer_slot % 64));
        if node.dependency_count as usize <= node.dependency_slots.len() {
            for source in &node.dependency_slots[..node.dependency_count as usize] {
                self.rows[*source as usize * self.words_per_row + word] &= mask;
            }
        } else {
            for source in 0..self.sources.len() {
                self.rows[source * self.words_per_row + word] &= mask;
            }
        }
        self.consumers[consumer_slot].dependency_count = 0;
    }

    fn row(&self, source_slot: usize) -> &[u64] {
        let start = source_slot * self.words_per_row;
        &self.rows[start..start + self.words_per_row]
    }

    fn row_mut(&mut self, source_slot: usize) -> &mut [u64] {
        let start = source_slot * self.words_per_row;
        &mut self.rows[start..start + self.words_per_row]
    }

    #[allow(dead_code)] // The production traversal API currently has no runtime caller.
    fn for_each_subscriber(
        &self,
        source: SlotId,
        partition: PartitionKey,
        visit: &mut impl FnMut(ConsumerKey, Subscriber),
    ) -> Result<(), GraphError> {
        if !self.source_is_live(source) {
            return Err(GraphError::StaleSource);
        }
        for (word, bits) in self.row(source.slot as usize).iter().copied().enumerate() {
            let mut bits = bits;
            while bits != 0 {
                let slot = word * 64 + bits.trailing_zeros() as usize;
                if let Some(node) = self.consumers.get(slot)
                    && node.live
                {
                    visit(
                        ConsumerKey {
                            partition,
                            slot: SlotId {
                                slot: slot as u32,
                                generation: node.generation,
                            },
                        },
                        node.target,
                    );
                }
                bits &= bits - 1;
            }
        }
        Ok(())
    }

    // The queue reserves one entry per admitted consumer. Each live consumer
    // can be pending only once, and removal unlinks its entry before reuse.
    fn publish_checked(&mut self, source: SlotId, kind: PendingKind) {
        for word in 0..self.words_per_row {
            let mut bits = self.rows[source.slot as usize * self.words_per_row + word];
            while bits != 0 {
                let slot = word * 64 + bits.trailing_zeros() as usize;
                if let Some(node) = self.consumers.get_mut(slot)
                    && node.live
                    && !node.pending
                    && kind.matches(node.target)
                {
                    node.pending = true;
                    debug_assert!(self.pending.len() < self.consumer_limit);
                    debug_assert!(self.pending.len() < self.pending.capacity());
                    self.pending.push_back(SlotId {
                        slot: slot as u32,
                        generation: node.generation,
                    });
                }
                bits &= bits - 1;
            }
        }
    }

    fn take_pending_kind(&mut self, kind: PendingKind) -> Option<(SlotId, Subscriber)> {
        let mut index = 0;
        while index < self.pending.len() {
            let id = self.pending[index];
            let Some(node) = self.consumers.get(id.slot as usize) else {
                self.pending.remove(index);
                continue;
            };
            if !node.live || node.generation != id.generation {
                self.pending.remove(index);
                continue;
            }
            if kind.matches(node.target) {
                self.pending.remove(index);
                let node = &mut self.consumers[id.slot as usize];
                node.pending = false;
                return Some((id, node.target));
            }
            index += 1;
        }
        None
    }

    #[cfg(test)]
    fn reserved_bytes(&self) -> usize {
        self.sources.capacity() * ::core::mem::size_of::<SourceNode>()
            + self.consumers.capacity() * ::core::mem::size_of::<ConsumerNode>()
            + self.rows.capacity() * ::core::mem::size_of::<u64>()
            + self.pending.capacity() * ::core::mem::size_of::<SlotId>()
    }
}

impl ReactiveGraph {
    pub fn owner_worlds(&self) -> impl Iterator<Item = WorldId> + '_ {
        self.owners.iter().map(|owner| match owner.key {
            PartitionKey::Owner { world, .. } => world,
            PartitionKey::Shared => unreachable!("owner partitions have World identities"),
        })
    }

    /// A zero-capacity graph suitable for the ambient runtime's const setup.
    /// Registration requires an explicit structural reserve first.
    pub const fn new() -> Self {
        Self {
            shared: BitGraph::new(),
            owners: Vec::new(),
            capacity: GraphCapacity::new(0, 0, 0, 0, 0),
            next_owner_epoch: 1,
        }
    }

    #[cfg(test)]
    pub fn try_new(capacity: GraphCapacity) -> Result<Self, GraphError> {
        let mut graph = Self::new();
        graph.reserve(capacity)?;
        Ok(graph)
    }

    #[cfg(test)]
    pub fn capacity(&self) -> GraphCapacity {
        self.capacity
    }

    /// Explicit structural growth. All replacement buffers are prepared
    /// before any node, edge, queue, proxy, or logical limit is changed.
    pub fn reserve(&mut self, requested: GraphCapacity) -> Result<(), GraphError> {
        let next = GraphCapacity {
            shared_sources: self.capacity.shared_sources.max(requested.shared_sources),
            shared_consumers: self
                .capacity
                .shared_consumers
                .max(requested.shared_consumers),
            owner_sources: self.capacity.owner_sources.max(requested.owner_sources),
            owner_consumers: self.capacity.owner_consumers.max(requested.owner_consumers),
            owners: self.capacity.owners.max(requested.owners),
        };
        if next == self.capacity {
            return Ok(());
        }
        BitGraph::validate_limits(next.shared_sources, next.shared_consumers)?;
        BitGraph::validate_limits(next.owner_sources, next.owner_consumers)?;
        let shared = if next.shared_sources != self.capacity.shared_sources
            || next.shared_consumers != self.capacity.shared_consumers
        {
            Some(
                self.shared
                    .prepare_growth(next.shared_sources, next.shared_consumers)?,
            )
        } else {
            None
        };
        let grow_owner_graph = next.owner_sources != self.capacity.owner_sources
            || next.owner_consumers != self.capacity.owner_consumers;
        let grow_proxies = next.shared_sources != self.capacity.shared_sources;
        let mut owner_replacements = Vec::new();
        if grow_owner_graph || grow_proxies {
            for (index, owner) in self.owners.iter().enumerate() {
                let graph = if grow_owner_graph
                    && owner
                        .graph
                        .needs_storage_growth(next.owner_sources, next.owner_consumers)
                {
                    Some(
                        owner
                            .graph
                            .prepare_growth(next.owner_sources, next.owner_consumers)?,
                    )
                } else {
                    None
                };
                let shared_sources =
                    if grow_proxies && next.shared_sources > owner.shared_sources.capacity() {
                        let mut links = Vec::new();
                        links
                            .try_reserve_exact(slot_capacity(
                                owner.shared_sources.capacity(),
                                next.shared_sources,
                            ))
                            .map_err(|_| GraphError::Allocation)?;
                        links.extend_from_slice(&owner.shared_sources);
                        Some(links)
                    } else {
                        None
                    };
                if graph.is_some() || shared_sources.is_some() {
                    if owner_replacements.capacity() == 0 {
                        owner_replacements
                            .try_reserve_exact(self.owners.len())
                            .map_err(|_| GraphError::Allocation)?;
                    }
                    owner_replacements.push((index, graph, shared_sources));
                }
            }
        }
        if next.owners != self.capacity.owners {
            self.owners
                .try_reserve_exact(next.owners.saturating_sub(self.owners.len()))
                .map_err(|_| GraphError::Allocation)?;
        }
        if let Some(shared) = shared {
            self.shared.apply_growth(shared);
        }
        for (index, graph, shared_sources) in owner_replacements {
            let owner = &mut self.owners[index];
            if let Some(graph) = graph {
                owner.graph.apply_growth(graph);
            }
            if let Some(shared_sources) = shared_sources {
                owner.shared_sources = shared_sources;
            }
        }
        if grow_owner_graph {
            for owner in &mut self.owners {
                owner.graph.source_limit = next.owner_sources;
                owner.graph.consumer_limit = next.owner_consumers;
            }
        }
        self.capacity = next;
        Ok(())
    }

    /// Prepare one more shared source and its proxy in every existing owner.
    pub fn reserve_for_shared_source(&mut self) -> Result<(), GraphError> {
        let mut next = self.capacity;
        if !self.shared.can_add_source() {
            next.shared_sources = next
                .shared_sources
                .checked_add(1)
                .ok_or(GraphError::CapacityOverflow)?;
        }
        if self
            .owners
            .iter()
            .any(|owner| !owner.graph.can_add_source())
        {
            next.owner_sources = next
                .owner_sources
                .checked_add(1)
                .ok_or(GraphError::CapacityOverflow)?;
        }
        self.reserve(next)
    }

    /// Prepare one more local source for an already registered owner.
    pub fn reserve_for_owner_source(&mut self, world: WorldId) -> Result<(), GraphError> {
        let key = self.owner_key(world)?;
        if self
            .owner_by_key(key)
            .expect("owner key just resolved")
            .graph
            .can_add_source()
        {
            return Ok(());
        }
        let mut next = self.capacity;
        next.owner_sources = next
            .owner_sources
            .checked_add(1)
            .ok_or(GraphError::CapacityOverflow)?;
        self.reserve(next)
    }

    /// Prepare one more consumer in its fixed partition.
    pub fn reserve_for_consumer(&mut self, partition: PartitionKey) -> Result<(), GraphError> {
        let can_add = match partition {
            PartitionKey::Shared => self.shared.can_add_consumer(),
            PartitionKey::Owner { .. } => self
                .owner_by_key(partition)
                .ok_or(GraphError::StaleConsumer)?
                .graph
                .can_add_consumer(),
        };
        if can_add {
            return Ok(());
        }
        let mut next = self.capacity;
        match partition {
            PartitionKey::Shared => {
                next.shared_consumers = next
                    .shared_consumers
                    .checked_add(1)
                    .ok_or(GraphError::CapacityOverflow)?;
            }
            PartitionKey::Owner { .. } => {
                next.owner_consumers = next
                    .owner_consumers
                    .checked_add(1)
                    .ok_or(GraphError::CapacityOverflow)?;
            }
        }
        self.reserve(next)
    }

    /// Keep this many unclaimed consumer slots in every owner partition.
    /// Structural registration calls this before adding owned consumers so
    /// an ownerless Effect can bind to its first model without heap growth.
    pub fn reserve_owner_consumer_headroom(&mut self, headroom: usize) -> Result<(), GraphError> {
        let deficit = self
            .owners
            .iter()
            .map(|owner| headroom.saturating_sub(owner.graph.available_consumer_slots()))
            .max()
            .unwrap_or(0)
            .max(headroom.saturating_sub(self.capacity.owner_consumers));
        if deficit == 0 {
            return Ok(());
        }
        let mut next = self.capacity;
        next.owner_consumers = next
            .owner_consumers
            .checked_add(deficit)
            .ok_or(GraphError::CapacityOverflow)?;
        self.reserve(next)
    }

    /// Keep shared headroom in every owner while reserving one additional
    /// consumer only for `partition`.
    pub fn reserve_owner_consumer_for(
        &mut self,
        partition: PartitionKey,
        shared_headroom: usize,
    ) -> Result<(), GraphError> {
        if !matches!(partition, PartitionKey::Owner { .. })
            || self.owner_by_key(partition).is_none()
        {
            return Err(GraphError::StaleConsumer);
        }
        let deficit = self
            .owners
            .iter()
            .map(|owner| {
                let required = shared_headroom + usize::from(owner.key == partition);
                required.saturating_sub(owner.graph.available_consumer_slots())
            })
            .max()
            .unwrap_or(0)
            .max(shared_headroom.saturating_sub(self.capacity.owner_consumers));
        if deficit == 0 {
            return Ok(());
        }
        let mut next = self.capacity;
        next.owner_consumers = next
            .owner_consumers
            .checked_add(deficit)
            .ok_or(GraphError::CapacityOverflow)?;
        self.reserve(next)
    }

    /// Prepare one more owner, including proxies for existing shared sources.
    pub fn reserve_for_owner(&mut self) -> Result<(), GraphError> {
        let mut next = self.capacity;
        if self.owners.len() == next.owners {
            next.owners = next
                .owners
                .checked_add(1)
                .ok_or(GraphError::CapacityOverflow)?;
        }
        next.owner_sources = next.owner_sources.max(
            self.shared
                .sources
                .iter()
                .filter(|source| source.live)
                .count(),
        );
        self.reserve(next)
    }

    pub fn owner_key(&self, world: WorldId) -> Result<PartitionKey, GraphError> {
        self.owners
            .iter()
            .find(|owner| matches!(owner.key, PartitionKey::Owner { world: id, .. } if id == world))
            .map(|owner| owner.key)
            .ok_or(GraphError::MissingOwner(world))
    }

    pub fn add_owner(&mut self, world: WorldId) -> Result<PartitionKey, GraphError> {
        if self.owner_key(world).is_ok() {
            return Err(GraphError::DuplicateOwner(world));
        }
        if self.owners.len() == self.capacity.owners {
            return Err(GraphError::Full {
                partition: PartitionKey::Shared,
                kind: CapacityKind::Owners,
                limit: self.capacity.owners,
            });
        }
        let next_epoch = self
            .next_owner_epoch
            .checked_add(1)
            .ok_or(GraphError::IdentityExhausted)?;
        let key = PartitionKey::Owner {
            world,
            epoch: self.next_owner_epoch,
        };
        if self
            .shared
            .sources
            .iter()
            .filter(|source| source.live)
            .count()
            > self.capacity.owner_sources
        {
            return Err(GraphError::Full {
                partition: key,
                kind: CapacityKind::Sources,
                limit: self.capacity.owner_sources,
            });
        }
        let mut graph =
            BitGraph::try_new(self.capacity.owner_sources, self.capacity.owner_consumers)?;
        let mut shared_sources = Vec::new();
        shared_sources
            .try_reserve_exact(self.capacity.shared_sources)
            .map_err(|_| GraphError::Allocation)?;
        shared_sources.resize(self.shared.sources.len(), None);
        for (slot, source) in self.shared.sources.iter().enumerate() {
            if source.live {
                let proxy = graph
                    .add_source(key)
                    .expect("shared proxy preflighted against owner source capacity");
                shared_sources[slot] = Some(proxy);
            }
        }
        self.owners.push(OwnerPartition {
            key,
            graph,
            consumer_revision: 0,
            reclamation: None,
            shared_sources,
        });
        self.next_owner_epoch = next_epoch;
        Ok(key)
    }

    pub fn remove_owner(&mut self, world: WorldId) -> bool {
        let Some(index) = self.owners.iter().position(
            |owner| matches!(owner.key, PartitionKey::Owner { world: id, .. } if id == world),
        ) else {
            return false;
        };
        self.owners.swap_remove(index);
        true
    }

    pub fn register_shared_source(&mut self) -> Result<SourceKey, GraphError> {
        if !self.shared.can_add_source() {
            return Err(GraphError::Full {
                partition: PartitionKey::Shared,
                kind: CapacityKind::Sources,
                limit: self.capacity.shared_sources,
            });
        }
        for owner in &self.owners {
            if !owner.graph.can_add_source() {
                return Err(GraphError::Full {
                    partition: owner.key,
                    kind: CapacityKind::Sources,
                    limit: self.capacity.owner_sources,
                });
            }
        }
        let slot = self.shared.add_source(PartitionKey::Shared)?;
        for owner in &mut self.owners {
            let proxy = owner
                .graph
                .add_source(owner.key)
                .expect("shared proxy registration preflighted");
            let index = slot.slot as usize;
            if index == owner.shared_sources.len() {
                owner.shared_sources.push(Some(proxy));
            } else {
                owner.shared_sources[index] = Some(proxy);
            }
        }
        Ok(SourceKey {
            partition: PartitionKey::Shared,
            slot,
        })
    }

    pub fn register_owner_source(&mut self, world: WorldId) -> Result<SourceKey, GraphError> {
        let owner = self.owner_by_world_mut(world)?;
        let slot = owner.graph.add_source(owner.key)?;
        Ok(SourceKey {
            partition: owner.key,
            slot,
        })
    }

    pub fn renew_owner_source(&mut self, source: SourceKey) -> Result<SourceKey, GraphError> {
        let owner = self
            .owner_by_key_mut(source.partition)
            .ok_or(GraphError::StaleSource)?;
        let slot = owner.graph.renew_source(source.slot)?;
        Ok(SourceKey {
            partition: source.partition,
            slot,
        })
    }

    pub fn remove_source(&mut self, source: SourceKey) -> Result<(), GraphError> {
        match source.partition {
            PartitionKey::Shared => {
                if !self.shared.source_is_live(source.slot) {
                    return Err(GraphError::StaleSource);
                }
                for owner in &self.owners {
                    let proxy = owner
                        .shared_sources
                        .get(source.slot.slot as usize)
                        .and_then(|id| *id)
                        .ok_or(GraphError::StaleSource)?;
                    if !owner.graph.source_is_live(proxy) {
                        return Err(GraphError::StaleSource);
                    }
                }
                self.shared.remove_source(source.slot)?;
                for owner in &mut self.owners {
                    let proxy = owner.shared_sources[source.slot.slot as usize]
                        .take()
                        .expect("shared proxy validated");
                    owner.graph.remove_source(proxy)?;
                }
                Ok(())
            }
            PartitionKey::Owner { .. } => self
                .owner_by_key_mut(source.partition)
                .ok_or(GraphError::StaleSource)?
                .graph
                .remove_source(source.slot),
        }
    }

    pub fn register_consumer(
        &mut self,
        partition: PartitionKey,
        target: Subscriber,
    ) -> Result<ConsumerKey, GraphError> {
        self.register_consumer_with_mode(partition, target, true)
    }

    pub fn register_explicit_consumer(
        &mut self,
        partition: PartitionKey,
        target: Subscriber,
    ) -> Result<ConsumerKey, GraphError> {
        self.register_consumer_with_mode(partition, target, false)
    }

    fn register_consumer_with_mode(
        &mut self,
        partition: PartitionKey,
        target: Subscriber,
        automatic: bool,
    ) -> Result<ConsumerKey, GraphError> {
        if partition == PartitionKey::Shared
            && matches!(target, Subscriber::Widget(_) | Subscriber::VisualWidget(_))
        {
            return Err(GraphError::UnownedWidget);
        }
        let graph = self
            .partition_mut(partition)
            .ok_or(GraphError::StaleConsumer)?;
        let slot = graph.add_consumer(partition, target, automatic)?;
        if let Some(owner) = self.owner_by_key_mut(partition) {
            owner.consumer_revision = owner
                .consumer_revision
                .checked_add(1)
                .expect("reactive consumer revision exhausted");
        }
        Ok(ConsumerKey { partition, slot })
    }

    pub(super) fn pending_reclamation(&self, world: WorldId, retirement: u64) -> Option<[u64; 2]> {
        let owner = self.owner_by_key(self.owner_key(world).ok()?)?;
        let stamp = [retirement, owner.consumer_revision];
        (owner.reclamation != Some(stamp)).then_some(stamp)
    }

    pub(super) fn acknowledge_reclamation(&mut self, world: WorldId, stamp: [u64; 2]) {
        if let Ok(owner) = self.owner_by_world_mut(world) {
            owner.reclamation = Some(stamp);
        }
    }

    /// Find a live consumer without allocating a separate target index.
    pub fn find_consumer(
        &self,
        partition: PartitionKey,
        target: Subscriber,
    ) -> Option<ConsumerKey> {
        let graph = self.partition(partition)?;
        graph
            .consumers
            .iter()
            .enumerate()
            .find(|(_, node)| node.live && node.automatic && node.target == target)
            .map(|(slot, node)| ConsumerKey {
                partition,
                slot: SlotId {
                    slot: slot as u32,
                    generation: node.generation,
                },
            })
    }

    pub(super) fn find_widget_consumers(
        &self,
        partition: PartitionKey,
        entity: crate::ecs::Entity,
    ) -> [Option<ConsumerKey>; 2] {
        let Some(graph) = self.partition(partition) else {
            return [None; 2];
        };
        let mut widget = None;
        let mut visual = None;
        for (slot, node) in graph.consumers.iter().enumerate() {
            if !node.live || !node.automatic {
                continue;
            }
            let target = match node.target {
                Subscriber::Widget(target) if target == entity && widget.is_none() => &mut widget,
                Subscriber::VisualWidget(target) if target == entity && visual.is_none() => {
                    &mut visual
                }
                _ => continue,
            };
            *target = Some(ConsumerKey {
                partition,
                slot: SlotId {
                    slot: slot as u32,
                    generation: node.generation,
                },
            });
            if widget.is_some() && visual.is_some() {
                break;
            }
        }
        [widget, visual]
    }

    pub fn find_consumer_matching(
        &self,
        partition: PartitionKey,
        mut matches: impl FnMut(Subscriber) -> bool,
    ) -> Option<ConsumerKey> {
        let graph = self.partition(partition)?;
        graph
            .consumers
            .iter()
            .enumerate()
            .find(|(_, node)| node.live && matches(node.target))
            .map(|(slot, node)| ConsumerKey {
                partition,
                slot: SlotId {
                    slot: slot as u32,
                    generation: node.generation,
                },
            })
    }

    pub fn count_consumers_matching(&self, mut matches: impl FnMut(Subscriber) -> bool) -> usize {
        self.shared
            .consumers
            .iter()
            .chain(
                self.owners
                    .iter()
                    .flat_map(|owner| owner.graph.consumers.iter()),
            )
            .filter(|node| node.live && matches(node.target))
            .count()
    }

    pub fn clear_consumer(&mut self, consumer: ConsumerKey) -> Result<(), GraphError> {
        self.partition_mut(consumer.partition)
            .ok_or(GraphError::StaleConsumer)?
            .clear_consumer(consumer.slot)
    }

    pub fn remove_consumer(&mut self, consumer: ConsumerKey) -> Result<(), GraphError> {
        self.partition_mut(consumer.partition)
            .ok_or(GraphError::StaleConsumer)?
            .remove_consumer(consumer.slot)
    }

    pub fn subscribe(
        &mut self,
        source: SourceKey,
        consumer: ConsumerKey,
    ) -> Result<(), GraphError> {
        match (source.partition, consumer.partition) {
            (PartitionKey::Shared, PartitionKey::Shared) => {
                self.shared.subscribe(source.slot, consumer.slot)
            }
            (PartitionKey::Shared, PartitionKey::Owner { .. }) => {
                if !self.shared.source_is_live(source.slot) {
                    return Err(GraphError::StaleSource);
                }
                let owner = self
                    .owner_by_key_mut(consumer.partition)
                    .ok_or(GraphError::StaleConsumer)?;
                let proxy = owner
                    .shared_sources
                    .get(source.slot.slot as usize)
                    .and_then(|id| *id)
                    .ok_or(GraphError::StaleSource)?;
                owner.graph.subscribe(proxy, consumer.slot)
            }
            (PartitionKey::Owner { .. }, PartitionKey::Owner { .. })
                if source.partition == consumer.partition =>
            {
                self.owner_by_key_mut(source.partition)
                    .ok_or(GraphError::StaleSource)?
                    .graph
                    .subscribe(source.slot, consumer.slot)
            }
            _ => Err(GraphError::CrossOwner {
                source: source.partition,
                consumer: consumer.partition,
            }),
        }
    }

    pub fn publish(&mut self, source: SourceKey) -> Result<(), GraphError> {
        self.publish_kind(source, PendingKind::Any)
    }

    /// Invalidate cached computations without scheduling user callbacks for
    /// a source whose owner is being destroyed.
    pub fn publish_computed_only(&mut self, source: SourceKey) -> Result<(), GraphError> {
        self.publish_kind(source, PendingKind::Computed)
    }

    fn publish_kind(&mut self, source: SourceKey, kind: PendingKind) -> Result<(), GraphError> {
        match source.partition {
            PartitionKey::Shared => {
                if !self.shared.source_is_live(source.slot) {
                    return Err(GraphError::StaleSource);
                }
                for owner in &self.owners {
                    let proxy = owner
                        .shared_sources
                        .get(source.slot.slot as usize)
                        .and_then(|id| *id)
                        .ok_or(GraphError::StaleSource)?;
                    if !owner.graph.source_is_live(proxy) {
                        return Err(GraphError::StaleSource);
                    }
                }
                self.shared.publish_checked(source.slot, kind);
                for owner in &mut self.owners {
                    let proxy = owner.shared_sources[source.slot.slot as usize]
                        .expect("shared proxy validated before publish");
                    owner.graph.publish_checked(proxy, kind);
                }
                Ok(())
            }
            PartitionKey::Owner { .. } => {
                let owner = self
                    .owner_by_key_mut(source.partition)
                    .ok_or(GraphError::StaleSource)?;
                if !owner.graph.source_is_live(source.slot) {
                    return Err(GraphError::StaleSource);
                }
                owner.graph.publish_checked(source.slot, kind);
                Ok(())
            }
        }
    }

    /// Visit live subscribers without building a scratch collection. The
    /// visitor runs while the graph is immutably borrowed; it must not reenter
    /// the ambient reactive runtime or run a user evaluation callback.
    #[allow(dead_code)] // Available for allocation-free source inspection.
    pub fn for_each_subscriber(
        &self,
        source: SourceKey,
        mut visit: impl FnMut(ConsumerKey, Subscriber),
    ) -> Result<(), GraphError> {
        match source.partition {
            PartitionKey::Shared => {
                if !self.shared.source_is_live(source.slot) {
                    return Err(GraphError::StaleSource);
                }
                for owner in &self.owners {
                    let proxy = owner
                        .shared_sources
                        .get(source.slot.slot as usize)
                        .and_then(|id| *id)
                        .ok_or(GraphError::StaleSource)?;
                    if !owner.graph.source_is_live(proxy) {
                        return Err(GraphError::StaleSource);
                    }
                }
                self.shared
                    .for_each_subscriber(source.slot, PartitionKey::Shared, &mut visit)?;
                for owner in &self.owners {
                    let proxy = owner.shared_sources[source.slot.slot as usize]
                        .expect("shared proxy validated before traversal");
                    owner
                        .graph
                        .for_each_subscriber(proxy, owner.key, &mut visit)?;
                }
                Ok(())
            }
            PartitionKey::Owner { .. } => self
                .owners
                .iter()
                .find(|owner| owner.key == source.partition)
                .ok_or(GraphError::StaleSource)?
                .graph
                .for_each_subscriber(source.slot, source.partition, &mut visit),
        }
    }

    #[cfg(test)]
    pub fn take_pending(
        &mut self,
        partition: PartitionKey,
    ) -> Result<Option<(ConsumerKey, Subscriber)>, GraphError> {
        self.take_pending_kind(partition, PendingKind::Any)
    }

    /// Remove one pending item of the requested kind, leaving other kinds in
    /// the bounded queue. In particular, computed invalidations can be drained
    /// before effects or widgets are flushed.
    #[cfg(test)]
    pub fn take_pending_kind(
        &mut self,
        partition: PartitionKey,
        kind: PendingKind,
    ) -> Result<Option<(ConsumerKey, Subscriber)>, GraphError> {
        let graph = self
            .partition_mut(partition)
            .ok_or(GraphError::StaleConsumer)?;
        Ok(graph
            .take_pending_kind(kind)
            .map(|(slot, target)| (ConsumerKey { partition, slot }, target)))
    }

    /// Remove one matching item from any partition without scratch storage.
    pub fn take_pending_any_kind(
        &mut self,
        kind: PendingKind,
    ) -> Option<(ConsumerKey, Subscriber)> {
        if let Some((slot, target)) = self.shared.take_pending_kind(kind) {
            return Some((
                ConsumerKey {
                    partition: PartitionKey::Shared,
                    slot,
                },
                target,
            ));
        }
        for owner in &mut self.owners {
            if let Some((slot, target)) = owner.graph.take_pending_kind(kind) {
                return Some((
                    ConsumerKey {
                        partition: owner.key,
                        slot,
                    },
                    target,
                ));
            }
        }
        None
    }

    /// Find one computed in any partition. The caller must release its runtime
    /// borrow before touching a computed value or publishing its result source.
    pub fn take_pending_computed(&mut self) -> Option<(ConsumerKey, Subscriber)> {
        self.take_pending_any_kind(PendingKind::Computed)
    }

    #[cfg(test)]
    pub fn reserved_bytes(&self) -> usize {
        self.shared.reserved_bytes()
            + self.owners.capacity() * ::core::mem::size_of::<OwnerPartition>()
            + self
                .owners
                .iter()
                .map(|owner| {
                    owner.graph.reserved_bytes()
                        + owner.shared_sources.capacity() * ::core::mem::size_of::<Option<SlotId>>()
                })
                .sum::<usize>()
    }

    fn owner_by_world_mut(&mut self, world: WorldId) -> Result<&mut OwnerPartition, GraphError> {
        self.owners
            .iter_mut()
            .find(|owner| matches!(owner.key, PartitionKey::Owner { world: id, .. } if id == world))
            .ok_or(GraphError::MissingOwner(world))
    }

    fn owner_by_key_mut(&mut self, key: PartitionKey) -> Option<&mut OwnerPartition> {
        self.owners.iter_mut().find(|owner| owner.key == key)
    }

    fn owner_by_key(&self, key: PartitionKey) -> Option<&OwnerPartition> {
        self.owners.iter().find(|owner| owner.key == key)
    }

    fn partition_mut(&mut self, key: PartitionKey) -> Option<&mut BitGraph> {
        match key {
            PartitionKey::Shared => Some(&mut self.shared),
            PartitionKey::Owner { .. } => self.owner_by_key_mut(key).map(|owner| &mut owner.graph),
        }
    }

    fn partition(&self, key: PartitionKey) -> Option<&BitGraph> {
        match key {
            PartitionKey::Shared => Some(&self.shared),
            PartitionKey::Owner { .. } => self.owner_by_key(key).map(|owner| &owner.graph),
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/core/reactive/graph.rs"]
pub(super) mod tests;
