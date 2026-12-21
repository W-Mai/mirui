use super::*;

fn sample(kind: FrameOperation, phase: FramePhase, value: u64) -> FrameTimings {
    let mut sample = FrameTimings::new(kind, true);
    sample.record(phase, Some(0), Some(value));
    sample
}

#[test]
fn absent_zero_and_invalid_are_distinct() {
    let mut t = sample(FrameOperation::Draw, FramePhase::Render, 0);
    assert_eq!(t.render_ns(), Some(0));
    assert_eq!(t.input_ns(), None);
    assert_eq!(t.phase_wall_ns(), Some(0));
    t.record(FramePhase::Flush, Some(2), Some(1));
    assert!(t.has_phase(FramePhase::Flush));
    assert!(!t.clock_valid());
    assert_eq!(t.render_ns(), None);
    assert_eq!(t.phase_wall_ns(), None);
}

#[test]
fn ring_filters_scope_and_phase_set_without_allocating() {
    let mut ring = FrameStats::default();
    let allocations = crate::test_support::tracked_allocations(|| {
        for value in 1..=300 {
            ring.push(&sample(FrameOperation::Draw, FramePhase::Render, value));
        }
        ring.summary(
            FrameOperation::Draw,
            FramePhases::default().with(FramePhase::Render),
        );
    });
    assert_eq!(allocations, 0);
    let s = ring
        .summary(
            FrameOperation::Draw,
            FramePhases::default().with(FramePhase::Render),
        )
        .unwrap();
    assert_eq!(
        (s.count, s.min_ns, s.max_ns, s.avg_ns, s.p99_ns),
        (256, 45, 300, 172, 298)
    );
    assert!(
        ring.summary(
            FrameOperation::Update,
            FramePhases::default().with(FramePhase::Render)
        )
        .is_none()
    );
    assert!(
        ring.summary(
            FrameOperation::Draw,
            FramePhases::default().with(FramePhase::Flush)
        )
        .is_none()
    );
}

#[test]
fn nearest_rank_matches_sorted_reference_for_every_window_length() {
    let phases = FramePhases::default().with(FramePhase::Render);
    let mut ring = FrameStats::default();
    let mut reference = alloc::vec::Vec::new();
    for i in 0..256u64 {
        let value = (i * 47) % 101;
        ring.push(&sample(FrameOperation::Draw, FramePhase::Render, value));
        reference.push(value);
        reference.sort_unstable();
        let rank = (reference.len() * 99).div_ceil(100) - 1;
        assert_eq!(
            ring.summary(FrameOperation::Draw, phases).unwrap().p99_ns,
            reference[rank]
        );
    }
}
