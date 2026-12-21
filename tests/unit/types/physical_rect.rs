use super::*;

#[test]
fn intersection_is_half_open_and_bounded() {
    let target = PhysicalRect::from_size(8, 6);
    assert_eq!(
        target.intersection(PhysicalRect::new(5, 4, 10, 10).unwrap()),
        PhysicalRect::new(5, 4, 3, 2)
    );
    assert_eq!(
        target.intersection(PhysicalRect::new(8, 0, 2, 6).unwrap()),
        None
    );
    assert_eq!(target.intersection(PhysicalRect::EMPTY), None);
    let edge = PhysicalRect::new(u16::MAX - 1, 0, 1, 1).unwrap();
    assert_eq!(edge.intersection(edge), Some(edge));
}

#[test]
fn rejects_edges_outside_the_u16_target_domain() {
    assert!(PhysicalRect::new(u16::MAX, 0, 1, 1).is_none());
    assert!(PhysicalRect::new(0, u16::MAX, 1, 1).is_none());
    assert_eq!(
        PhysicalRect::new(3, 5, 7, 11),
        Some(PhysicalRect {
            x: 3,
            y: 5,
            width: 7,
            height: 11,
        })
    );
}

#[test]
fn union_handles_empty_and_disjoint_rects() {
    let a = PhysicalRect::new(4, 6, 10, 8).unwrap();
    let b = PhysicalRect::new(20, 2, 5, 12).unwrap();
    assert_eq!(PhysicalRect::EMPTY.union(a), a);
    assert_eq!(a.union(PhysicalRect::EMPTY), a);
    assert_eq!(a.union(b), PhysicalRect::new(4, 2, 21, 12).unwrap());
}
