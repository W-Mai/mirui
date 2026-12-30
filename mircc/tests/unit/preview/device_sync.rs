use super::*;

fn node(entity_id: u32, parent_id: u32) -> InspectNode {
    InspectNode {
        entity_id,
        parent_id,
        depth: 0,
        x: 0,
        y: 0,
        w: 10,
        h: 10,
        pad: [0; 4],
        kind: InspectNodeKind::Container,
        id_label: String::new(),
        text_snippet: String::new(),
    }
}

#[test]
fn compute_depths_from_parents_reconstructs_hierarchy_and_guards_cycles() {
    let mut nodes = vec![
        node(1, 0),
        node(2, 1),
        node(3, 2),
        node(4, 1),
        // Orphan parent id outside map stops at depth 1
        node(5, 999),
        // Synthetic cycle 10 <-> 11 must terminate cleanly without hanging
        node(10, 11),
        node(11, 10),
    ];
    compute_depths_from_parents(&mut nodes);
    assert_eq!(nodes[0].depth, 1);
    assert_eq!(nodes[1].depth, 2);
    assert_eq!(nodes[2].depth, 3);
    assert_eq!(nodes[3].depth, 2);
    assert_eq!(nodes[4].depth, 1);
    assert!(nodes[5].depth >= 1 && nodes[5].depth <= 33);
    assert!(nodes[6].depth >= 1 && nodes[6].depth <= 33);
}
