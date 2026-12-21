use super::*;
use crate::{
    coding::CodingId,
    image::{ColorDescription, SampleLayout},
    media::{UnitIndexEncoding, UnitSelectionEncoding},
};

fn surface() -> SurfaceDescriptor {
    SurfaceDescriptor::new(
        5,
        3,
        SampleLayout::NV12,
        ColorDescription::BT709_YUV_LIMITED,
    )
    .unwrap()
}
fn coding() -> CodingRecord<'static> {
    CodingRecord::new(CodingId::new(0x1234), 7, &[8, 9])
}

#[test]
fn sparse_joint_units_share_coding_and_derive_chroma_edges() {
    let mut selected = [0; 12];
    UnitSelectionEncoding::List
        .encode_into(6, &[0, 2, 5], &mut selected)
        .unwrap();
    let mut ranges = [0; 16];
    UnitIndexEncoding::Offsets
        .encode_into(&[3, 2, 3], crate::ByteAlignment::ONE, &mut ranges)
        .unwrap();
    let data = [1, 2, 3, 4, 5, 6, 7, 8];
    let group = UnitGroup::builder(surface(), coding(), &data)
        .with_tiles(2, 2)
        .with_selection(UnitSelection::list(6, &selected).unwrap())
        .with_index(UnitIndex::offsets(&ranges).unwrap())
        .with_reference(ReferenceMode::Previous)
        .build()
        .unwrap();
    assert_eq!(group.len(), 3);
    assert_eq!(group.grid().len(), 6);
    assert!(group.cell(1).is_none());
    assert_eq!(group.get(2), group.cell(5));
    let edge = group.get(2).unwrap();
    assert_eq!(edge.region(), Region::new(4, 2, 1, 1).unwrap());
    assert_eq!(edge.plane_region(1), Some(Region::new(2, 1, 1, 1).unwrap()));
    assert_eq!(edge.plane_region(2), None);
    assert_eq!(edge.data_range(), 5..8);
    assert_eq!(edge.data(), &[6, 7, 8]);
    assert_eq!(edge.data().as_ptr(), data[5..].as_ptr());
    assert_eq!(edge.coding(), coding());
    assert_eq!(edge.reference(), ReferenceMode::Previous);
    assert!(group.iter().map(|unit| unit.cell()).eq([0, 2, 5]));
    assert_eq!(group.iter().nth_back(1), group.get(1));
    assert_eq!(group.iter().nth(2), group.get(2));
    assert_eq!(group.iter().count(), 3);
    assert_eq!(group.iter().last(), group.get(2));
    let mut exhausted = group.iter();
    assert_eq!(exhausted.nth(usize::MAX), None);
    assert_eq!(exhausted.next_back(), None);
}

#[test]
fn only_selected_planes_constrain_joint_boundaries() {
    assert!(matches!(
        UnitGroup::builder(surface(), coding(), &[1; 6])
            .with_tiles(3, 1)
            .build(),
        Err(UnitGroupError::Region(_))
    ));
    let luma = UnitGroup::builder(surface(), coding(), &[1; 6])
        .with_tiles(3, 1)
        .with_planes(GroupPlanes::Joint(1))
        .build()
        .unwrap();
    assert_eq!(luma.len(), 6);
    assert_eq!(
        luma.get(5).unwrap().region(),
        Region::new(3, 2, 2, 1).unwrap()
    );
    assert_eq!(luma.get(5).unwrap().plane_region(1), None);
    let chroma = UnitGroup::builder(surface(), coding(), &[1; 6])
        .with_tiles(1, 1)
        .with_planes(GroupPlanes::Plane(1))
        .build()
        .unwrap();
    assert_eq!((chroma.grid().width(), chroma.grid().height()), (3, 2));
    assert_eq!(
        chroma.get(5).unwrap().region(),
        Region::new(2, 1, 1, 1).unwrap()
    );
    assert_eq!(
        chroma.get(5).unwrap().plane_region(1),
        Some(Region::new(2, 1, 1, 1).unwrap())
    );
    assert_eq!(chroma.get(5).unwrap().plane_region(0), None);
    for planes in [
        GroupPlanes::Joint(0),
        GroupPlanes::Joint(4),
        GroupPlanes::Plane(2),
    ] {
        assert_eq!(
            UnitGroup::builder(surface(), coding(), &[1])
                .with_planes(planes)
                .build(),
            Err(UnitGroupError::InvalidPlanes(planes))
        );
    }
}

#[test]
fn omitted_maps_and_empty_groups_have_unambiguous_ranges() {
    let whole = UnitGroup::builder(surface(), coding(), &[1, 2, 3])
        .build()
        .unwrap();
    assert_eq!(whole.len(), 1);
    assert_eq!(
        whole.get(0).unwrap().region(),
        Region::new(0, 0, 5, 3).unwrap()
    );
    assert_eq!(whole.get(0).unwrap().data_range(), 0..3);
    assert_eq!(
        whole.get(0).unwrap().reference(),
        ReferenceMode::Independent
    );
    let empty = UnitGroup::builder(surface(), coding(), &[])
        .with_selection(UnitSelection::list(1, &[]).unwrap())
        .build()
        .unwrap();
    assert!(empty.is_empty());
    assert_eq!(empty.get(0), None);
    let empty_surface =
        SurfaceDescriptor::new(0, u32::MAX, SampleLayout::A8, ColorDescription::NONE).unwrap();
    assert!(
        UnitGroup::builder(empty_surface, coding(), &[])
            .build()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        UnitGroup::builder(empty_surface, coding(), &[1]).build(),
        Err(UnitGroupError::UnreferencedData)
    );
    assert_eq!(
        UnitGroup::builder(surface(), coding(), &[]).build(),
        Err(UnitGroupError::EmptyUnit { ordinal: 0 })
    );
    assert!(matches!(
        UnitGroup::builder(surface(), coding(), &[1])
            .with_selection(UnitSelection::all(2).unwrap())
            .build(),
        Err(UnitGroupError::CellCountMismatch { .. })
    ));
    assert!(matches!(
        UnitGroup::builder(surface(), coding(), &[1])
            .with_index(UnitIndex::fixed(2, 1, crate::ByteAlignment::ONE).unwrap())
            .build(),
        Err(UnitGroupError::UnitCountMismatch { .. })
    ));
    assert!(matches!(
        UnitGroup::builder(surface(), coding(), &[1])
            .with_index(UnitIndex::fixed(1, 2, crate::ByteAlignment::ONE).unwrap())
            .build(),
        Err(UnitGroupError::DataLengthMismatch { .. })
    ));
    assert_eq!(
        UnitGroup::builder(surface(), coding(), &[1; 7])
            .with_tiles(2, 2)
            .build(),
        Err(UnitGroupError::UnequalFixedUnits)
    );
}

#[test]
fn aligned_offsets_never_imply_aligned_input_addresses() {
    #[repr(align(64))]
    struct Buffer([u8; 130]);
    let data = Buffer([1; 130]);
    let surface = SurfaceDescriptor::new(2, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let aligned = UnitGroup::builder(surface, coding(), &data.0[..128])
        .with_tiles(1, 1)
        .with_input_alignment(crate::ByteAlignment::new(64).unwrap())
        .build()
        .unwrap();
    assert!(aligned.data_addresses_are_aligned());
    assert!(aligned.iter().all(DecodeUnitRef::data_address_is_aligned));
    let unaligned = UnitGroup::builder(surface, coding(), &data.0[1..129])
        .with_tiles(1, 1)
        .with_input_alignment(crate::ByteAlignment::new(64).unwrap())
        .build()
        .unwrap();
    assert!(!unaligned.data_addresses_are_aligned());
    assert!(!unaligned.get(1).unwrap().data_address_is_aligned());
    assert_eq!(unaligned.get(1).unwrap().data_range(), 64..128);
    assert!(matches!(
        UnitGroup::builder(surface, coding(), &data.0[..126])
            .with_tiles(1, 1)
            .with_index(UnitIndex::fixed(2, 63, crate::ByteAlignment::ONE).unwrap())
            .with_input_alignment(crate::ByteAlignment::new(64).unwrap())
            .build(),
        Err(UnitGroupError::UnalignedUnit {
            ordinal: 1,
            offset: 63,
            alignment,
        }) if alignment == 64
    ));
    assert!(crate::ByteAlignment::new(3).is_err());
}

#[test]
fn group_alignment_is_the_only_source_of_inter_unit_gaps() {
    let surface = SurfaceDescriptor::new(2, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let data = [1; 69];
    let index = UnitIndex::fixed(2, 5, crate::ByteAlignment::new(64).unwrap()).unwrap();
    assert!(matches!(
        UnitGroup::builder(surface, coding(), &data)
            .with_tiles(1, 1)
            .with_index(index)
            .build(),
        Err(UnitGroupError::NonCanonicalUnitStart {
            ordinal: 1,
            expected: 5,
            actual: 64
        })
    ));
    let group = UnitGroup::builder(surface, coding(), &data)
        .with_tiles(1, 1)
        .with_index(index)
        .with_input_alignment(crate::ByteAlignment::new(64).unwrap())
        .build()
        .unwrap();
    assert_eq!(group.get(0).unwrap().data_range(), 0..5);
    assert_eq!(group.get(1).unwrap().data_range(), 64..69);
}
