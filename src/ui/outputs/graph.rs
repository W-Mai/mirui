use alloc::vec::Vec;

#[derive(Default)]
pub(crate) struct OutputGraph {
    nodes: Vec<Node>,
    edges: Vec<(usize, usize)>,
    order: Vec<usize>,
}

#[derive(Default)]
struct Node {
    indegree: usize,
    remaining: usize,
}

impl OutputGraph {
    pub(crate) fn clear(&mut self) {
        self.nodes.clear();
        self.edges.clear();
        self.order.clear();
    }

    pub(crate) fn add_node(&mut self) -> usize {
        let index = self.nodes.len();
        self.nodes.push(Node::default());
        self.order.clear();
        // Prepare queue capacity while building, never while resolving.
        self.order.reserve(self.nodes.len());
        index
    }

    pub(crate) fn add_dependency(&mut self, producer: usize, consumer: usize) {
        assert!(producer < self.nodes.len(), "unknown output producer");
        assert!(consumer < self.nodes.len(), "unknown output consumer");
        let edge = (producer, consumer);
        if let Err(index) = self.edges.binary_search(&edge) {
            self.edges.insert(index, edge);
            self.nodes[consumer].indegree += 1;
            self.order.clear();
        }
    }

    /// Resolve a deterministic producer-first order without allocating. Cycles and their dependent successors remain excluded.
    pub(crate) fn resolve(&mut self) -> &[usize] {
        for node in &mut self.nodes {
            node.remaining = node.indegree;
        }
        let edges = &self.edges;
        resolve_nodes(&mut self.nodes, &mut self.order, |current, visit| {
            let start = edges.partition_point(|&(producer, _)| producer < current);
            for &(producer, consumer) in &edges[start..] {
                if producer != current {
                    break;
                }
                visit(consumer);
            }
        });
        &self.order
    }

    /// Resolve dependencies derived from retained state without storing an edge matrix.
    pub(crate) fn resolve_implicit(&mut self, depends: impl Fn(usize, usize) -> bool) -> &[usize] {
        let count = self.nodes.len();
        for (consumer, node) in self.nodes.iter_mut().enumerate() {
            node.remaining = (0..count)
                .filter(|&producer| depends(producer, consumer))
                .count();
        }
        resolve_nodes(&mut self.nodes, &mut self.order, |producer, visit| {
            for consumer in 0..count {
                if depends(producer, consumer) {
                    visit(consumer);
                }
            }
        });
        &self.order
    }

    pub(crate) fn order(&self) -> &[usize] {
        &self.order
    }

    /// Query the last resolution. A blocked node is either cyclic or depends on a cycle; it is not necessarily a cycle member.
    pub(crate) fn is_blocked(&self, index: usize) -> bool {
        self.nodes[index].remaining != 0
    }

    pub(crate) fn dependencies(&self, consumer: usize) -> impl Iterator<Item = usize> + '_ {
        assert!(consumer < self.nodes.len(), "unknown output consumer");
        self.edges
            .iter()
            .filter_map(move |&(producer, target)| (target == consumer).then_some(producer))
    }

    pub(crate) fn consumers(&self, producer: usize) -> impl Iterator<Item = usize> + '_ {
        assert!(producer < self.nodes.len(), "unknown output producer");
        let start = self.edges.partition_point(|&(source, _)| source < producer);
        self.edges[start..]
            .iter()
            .take_while(move |&&(source, _)| source == producer)
            .map(|&(_, consumer)| consumer)
    }
}

fn resolve_nodes(
    nodes: &mut [Node],
    order: &mut Vec<usize>,
    mut successors: impl FnMut(usize, &mut dyn FnMut(usize)),
) {
    order.clear();
    for (index, node) in nodes.iter_mut().enumerate() {
        if node.remaining == 0 {
            order.push(index);
        }
    }

    // The retained order also serves as the ready queue. Sorted edges make
    // each producer's successor order independent of edge insertion order.
    let mut cursor = 0;
    while cursor < order.len() {
        let current = order[cursor];
        cursor += 1;
        successors(current, &mut |consumer| {
            let node = &mut nodes[consumer];
            node.remaining -= 1;
            if node.remaining == 0 {
                order.push(consumer);
            }
        });
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/outputs/graph.rs"]
mod tests;
