use super::*;

fn encode(surface: SurfaceDescriptor) -> [u8; SURFACE_RECORD_LEN] {
    surface.encode_record()
}

#[test]
fn tight_byte_len_sums_derived_plane_strides() {
    let surface = SurfaceDescriptor::new(
        5,
        3,
        SampleLayout::NV12,
        ColorDescription::BT709_YUV_LIMITED,
    )
    .unwrap();
    assert_eq!(surface.tight_byte_len(), Some(15 + 12));
}

#[test]
fn descriptor_derives_planes_without_storing_a_count() {
    let surface = SurfaceDescriptor::new(
        319,
        181,
        SampleLayout::NV12,
        ColorDescription::BT709_YUV_LIMITED,
    )
    .unwrap();
    assert_eq!(surface.plane_count(), 2);
    assert_eq!(surface.planes().len(), 2);
    assert_eq!(
        (
            surface.plane(0).unwrap().width(),
            surface.plane(0).unwrap().height()
        ),
        (319, 181)
    );
    assert_eq!(
        (
            surface.plane(1).unwrap().width(),
            surface.plane(1).unwrap().height()
        ),
        (160, 91)
    );
}

#[test]
fn common_srgb_and_square_pixels_use_zero_wire_defaults() {
    let surface =
        SurfaceDescriptor::new(48, 32, SampleLayout::RGBA8888, ColorDescription::SRGB).unwrap();
    let bytes = encode(surface);
    assert_eq!(&bytes[12..24], &[0; 12]);
    assert_eq!(SurfaceDescriptor::from_record(&bytes), Ok(surface));
}

#[test]
fn explicit_yuv_color_and_pixel_aspect_round_trip() {
    let surface = SurfaceDescriptor::new(
        720,
        480,
        SampleLayout::I420,
        ColorDescription::BT709_YUV_LIMITED.with_profile_id(7),
    )
    .unwrap()
    .with_flags(SurfaceFlags::from_bits_retain(0xa501))
    .with_pixel_aspect(8, 9)
    .unwrap();
    let bytes = encode(surface);
    assert_eq!(bytes[12], ColorRange::LIMITED.raw());
    assert_eq!(bytes[15], ColorMatrix::BT709.raw());
    assert_eq!(bytes[16], ChromaSiting::LEFT.raw());
    assert_eq!(SurfaceDescriptor::from_record(&bytes), Ok(surface));
}

#[test]
fn yuv_record_cannot_omit_color_interpretation() {
    let mut bytes = [0; SURFACE_RECORD_LEN];
    write_u32_le(&mut bytes, 0, 16);
    write_u32_le(&mut bytes, 4, 16);
    write_u16_le(&mut bytes, 8, SampleLayout::NV12.raw());
    assert_eq!(
        SurfaceDescriptor::from_record(&bytes),
        Err(SurfaceRecordError::InvalidSurface(SurfaceError::Color(
            ColorDescriptionError::MissingPrimaries
        )))
    );
}

#[test]
fn unknown_layout_and_bad_aspect_are_rejected_from_typed_surfaces() {
    assert_eq!(
        SurfaceDescriptor::new(1, 1, SampleLayout::new(0x8001), ColorDescription::SRGB,),
        Err(SurfaceError::Color(
            ColorDescriptionError::UnknownSampleLayout(SampleLayout::new(0x8001))
        ))
    );

    let surface = SurfaceDescriptor::new(1, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
    assert_eq!(
        surface.with_pixel_aspect(1, 0),
        Err(SurfaceError::InvalidPixelAspect {
            numerator: 1,
            denominator: 0,
        })
    );
}

#[test]
fn record_boundaries_and_reserved_bytes_are_checked() {
    let surface = SurfaceDescriptor::new(2, 2, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let bytes = encode(surface);
    for available in 0..SURFACE_RECORD_LEN {
        assert_eq!(
            SurfaceDescriptor::from_record(&bytes[..available]),
            Err(SurfaceRecordError::Truncated {
                needed: SURFACE_RECORD_LEN,
                available,
            })
        );
    }

    for offset in [17, 24, 25, 26, 27, 28, 29, 30, 31] {
        let mut reserved = bytes;
        reserved[offset] = 1;
        assert_eq!(
            SurfaceDescriptor::from_record(&reserved),
            Err(SurfaceRecordError::ReservedNonZero { offset })
        );
    }
}
