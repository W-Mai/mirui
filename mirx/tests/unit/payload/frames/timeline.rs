use super::*;
use crate::frames::{FrameEncodingSet, FrameSequence, FramesEncoder};
use crate::{
    PayloadLimits,
    image::{ColorDescription, SampleLayout, SurfaceDescriptor},
};

fn timeline(play_count: u32) -> alloc::vec::Vec<u8> {
    let sequence = FrameSequence::new(3, 1_000, 40)
        .unwrap()
        .with_play_count(play_count);
    let surface = SurfaceDescriptor::new(1, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let mut encoder = FramesEncoder::new(sequence, surface)
        .unwrap()
        .with_profiles(FrameEncodingSet::lossless().with_delta(false))
        .unwrap();
    encoder.push_with_duration(&[1], 40).unwrap();
    encoder.push_with_duration(&[2], 75).unwrap();
    encoder.push_with_duration(&[3], 20).unwrap();
    encoder.finish().unwrap().into_payload()
}

#[test]
fn finite_variable_timeline_uses_half_open_frame_and_play_boundaries() {
    let bytes = timeline(2);
    let timeline = FramesView::open(&bytes, &PayloadLimits::HOST)
        .unwrap()
        .timeline();
    assert_eq!(timeline.timescale_hz(), 1_000);
    assert_eq!(timeline.cycle_duration_ticks(), 135);
    assert_eq!(timeline.total_duration_ticks(), Some(270));
    assert_eq!(
        timeline.locate(0),
        Some(FramePosition {
            frame: 0,
            play: 0,
            elapsed_ticks: 0,
        })
    );
    assert_eq!(timeline.locate(39).unwrap().frame(), 0);
    assert_eq!(
        timeline.locate(40),
        Some(FramePosition {
            frame: 1,
            play: 0,
            elapsed_ticks: 0,
        })
    );
    assert_eq!(timeline.locate(114).unwrap().elapsed_ticks(), 74);
    assert_eq!(timeline.locate(115).unwrap().frame(), 2);
    assert_eq!(timeline.locate(134).unwrap().elapsed_ticks(), 19);
    assert_eq!(
        timeline.locate(135),
        Some(FramePosition {
            frame: 0,
            play: 1,
            elapsed_ticks: 0,
        })
    );
    assert_eq!(timeline.locate(269).unwrap().frame(), 2);
    assert_eq!(timeline.locate(270), None);
}

#[test]
fn unbounded_timeline_keeps_large_play_ordinals() {
    let bytes = timeline(0);
    let timeline = FramesView::open(&bytes, &PayloadLimits::HOST)
        .unwrap()
        .timeline();
    assert_eq!(timeline.total_duration_ticks(), None);
    let position = timeline.locate(u64::MAX).unwrap();
    assert_eq!(position.play(), u64::MAX / 135);
    assert_eq!(position.elapsed_ticks(), 65);
    assert_eq!(position.frame(), 1);
}
