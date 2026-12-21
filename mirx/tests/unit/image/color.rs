use super::*;

#[test]
fn common_rgb_and_indexed_layouts_use_explicit_srgb() {
    for layout in [
        SampleLayout::RGB565,
        SampleLayout::RGB888,
        SampleLayout::RGBA8888,
        SampleLayout::I4,
        SampleLayout::L8,
    ] {
        assert_eq!(ColorDescription::SRGB.validate_for(layout), Ok(()));
    }
    assert_eq!(
        ColorDescription::NONE.validate_for(SampleLayout::RGBA8888),
        Err(ColorDescriptionError::MissingPrimaries)
    );
}

#[test]
fn alpha_layouts_have_no_color_interpretation() {
    assert_eq!(
        ColorDescription::NONE.validate_for(SampleLayout::A4),
        Ok(())
    );
    assert_eq!(
        ColorDescription::SRGB.validate_for(SampleLayout::A8),
        Err(ColorDescriptionError::UnexpectedColorChannels)
    );
}

#[test]
fn yuv_never_infers_matrix_range_or_chroma_siting() {
    assert_eq!(
        ColorDescription::SRGB.validate_for(SampleLayout::NV12),
        Err(ColorDescriptionError::MissingYuvMatrix)
    );

    let missing_range = ColorDescription::new(
        ColorPrimaries::BT709,
        TransferFunction::BT709,
        ColorMatrix::BT709,
        ColorRange::UNSPECIFIED,
        ChromaSiting::LEFT,
        0,
    );
    assert_eq!(
        missing_range.validate_for(SampleLayout::I420),
        Err(ColorDescriptionError::MissingRange)
    );

    let missing_siting = ColorDescription::new(
        ColorPrimaries::BT709,
        TransferFunction::BT709,
        ColorMatrix::BT709,
        ColorRange::LIMITED,
        ChromaSiting::NONE,
        0,
    );
    assert_eq!(
        missing_siting.validate_for(SampleLayout::P010),
        Err(ColorDescriptionError::MissingChromaSiting)
    );
    assert_eq!(
        ColorDescription::BT709_YUV_LIMITED.validate_for(SampleLayout::NV21),
        Ok(())
    );
}

#[test]
fn open_values_and_profile_id_round_trip() {
    let description = ColorDescription::new(
        ColorPrimaries::new(0x81),
        TransferFunction::new(0x82),
        ColorMatrix::new(0x83),
        ColorRange::new(0x84),
        ChromaSiting::new(0x85),
        0xbeef,
    );
    assert_eq!(description.primaries().raw(), 0x81);
    assert_eq!(description.transfer().raw(), 0x82);
    assert_eq!(description.matrix().raw(), 0x83);
    assert_eq!(description.range().raw(), 0x84);
    assert_eq!(description.chroma_siting().raw(), 0x85);
    assert_eq!(description.profile_id(), 0xbeef);
}

#[test]
fn unknown_layout_is_preservable_but_not_typed() {
    let unknown = SampleLayout::new(0x8001);
    assert_eq!(
        ColorDescription::SRGB.validate_for(unknown),
        Err(ColorDescriptionError::UnknownSampleLayout(unknown))
    );
}
