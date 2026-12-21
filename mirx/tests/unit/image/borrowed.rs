use super::*;
use crate::payload::image::ImageMeta;

#[test]
fn packed_projection_keeps_envelope_promises_out_of_flat_demotion() {
    let surface = SurfaceDescriptor::new(1, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let payload = RawImageAsset::new(surface, &[&[7]]).encode().unwrap();
    assert!(RawImageView::open(&payload).unwrap().packed().is_some());
    for (offset, value) in [(1, 0x80), (crate::media::MEDIA_HEADER_LEN + 2, 0x81)] {
        let mut changed = payload.clone();
        changed[offset] = value;
        super::super::test_support::refresh_crc(&mut changed);
        let raw = RawImageView::open(&changed).unwrap();
        assert_eq!(raw.view().plane(0).unwrap().bytes(), &[7]);
        assert!(raw.packed().is_none());
        let mut document = crate::Document::new();
        let id = document
            .push_raw(crate::document::RawChunkInput::new(
                crate::ChunkType::IMAGE,
                changed,
            ))
            .unwrap();
        document.set_primary(id).unwrap();
        assert_eq!(
            document.demote_to_flat(),
            Err(crate::document::EditError::NotRepresentableAsFlat)
        );
    }
}

#[test]
fn coded_sections_stay_opaque_to_raw_access() {
    let surface = SurfaceDescriptor::new(1, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let mut payload = RawImageAsset::new(surface, &[&[7]]).encode().unwrap();
    payload[crate::media::MEDIA_HEADER_LEN] = crate::media::MediaSectionKind::CODINGS.raw() as u8;
    super::super::test_support::refresh_crc(&mut payload);
    assert!(crate::media::MediaPayload::open(&payload).is_ok());
    assert_eq!(
        RawImageView::open(&payload),
        Err(super::super::RawImageViewError::UnexpectedSection(
            crate::media::MediaSectionKind::CODINGS
        ))
    );
}

#[test]
fn decoded_view_outlives_temporary_metadata_without_copying_pixels() {
    let y = [1; 15];
    let uv = [2; 12];
    let surface = SurfaceDescriptor::new(
        5,
        3,
        SampleLayout::NV12,
        ColorDescription::BT709_YUV_LIMITED,
    )
    .unwrap();
    let view = {
        let planes: &[&[u8]] = &[&y, &uv];
        RawImageAsset::new(surface, planes).view().unwrap()
    };
    assert_eq!(view.plane(0).unwrap().bytes().as_ptr(), y.as_ptr());
    assert_eq!(view.plane(1).unwrap().bytes().as_ptr(), uv.as_ptr());
    let mut planes = view.planes();
    assert_eq!(planes.len(), 2);
    assert_eq!(planes.next_back().unwrap().bytes(), uv);
    assert_eq!(planes.next().unwrap().bytes(), y);
    assert_eq!(planes.len(), 0);
    assert_eq!(planes.next_back(), None);
    assert_eq!(planes.next(), None);
}

#[test]
fn packed_alpha_and_palette_are_distinct_surface_components() {
    for format in [ColorFormat::RGB565A8, ColorFormat::I1] {
        let stride = format.minimum_stride(3).unwrap() + 2;
        let main = alloc::vec![0; (stride * 2) as usize];
        let extra = alloc::vec![0; format.extra_size(3, 2, stride).unwrap() as usize];
        let packed = FlatImageView::from_validated_planes(
            ImageMeta {
                width: 3,
                height: 2,
                stride,
                format,
            },
            &main,
            Some(&extra),
        );
        let view = packed.surface().unwrap();
        assert_eq!(view.plane(0).unwrap().memory().stride(), stride);
        assert_eq!(view.plane(0).unwrap().bytes().as_ptr(), main.as_ptr());
        if format == ColorFormat::RGB565A8 {
            assert_eq!(view.plane_count(), 2);
            assert_eq!(view.plane(1).unwrap().memory().stride(), 3);
            assert_eq!(view.plane(1).unwrap().bytes().as_ptr(), extra.as_ptr());
            assert!(view.color_table().is_none());
        } else {
            assert_eq!(view.plane_count(), 1);
            assert_eq!(
                view.color_table().unwrap().as_bytes().as_ptr(),
                extra.as_ptr()
            );
        }
    }
}

#[test]
fn every_known_layout_fits_inline_plane_metadata() {
    for id in 0..=u16::MAX {
        let layout = SampleLayout::new(id);
        if let Some(count) = layout.plane_count() {
            assert!(usize::from(count) <= MAX_PLANES);
        }
    }
}
