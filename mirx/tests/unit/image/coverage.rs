use super::*;
use crate::{
    coding::CodingId,
    image::{ColorDescription, Region, SampleLayout},
    media::{CodingRecord, UnitSelection, UnitSelectionEncoding},
};

fn coding() -> CodingRecord<'static> {
    CodingRecord::new(CodingId::new(19), 1, &[])
}

#[test]
fn matching_area_cannot_hide_an_overlap_and_hole() {
    let surface = SurfaceDescriptor::new(4, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let left = [0, 0, 0, 0, 1, 0, 0, 0];
    let wrong = [1, 0, 0, 0, 3, 0, 0, 0];
    let right = [2, 0, 0, 0, 3, 0, 0, 0];
    let make = |bytes| {
        UnitGroup::builder(surface, coding(), &[1; 2])
            .with_tiles(1, 1)
            .with_selection(UnitSelection::list(4, bytes).unwrap())
            .build()
            .unwrap()
    };
    assert_eq!(
        surface.validate_coverage(&[make(&left), make(&wrong)], &mut CoverageBudget::new(100)),
        Err(CoverageError::Overlap { plane: 0 })
    );
    assert_eq!(
        surface.validate_coverage(&[make(&left), make(&right)], &mut CoverageBudget::new(100)),
        Ok(())
    );
    assert_eq!(
        surface.validate_coverage(&[make(&left)], &mut CoverageBudget::new(100)),
        Err(CoverageError::AreaMismatch {
            plane: 0,
            expected: 4,
            actual: 2
        })
    );
    assert_eq!(
        surface.validate_disjoint_coverage(&[make(&left)], &mut CoverageBudget::new(100)),
        Ok(())
    );
    assert!(
        !Region::new(0, 0, 1, 1)
            .unwrap()
            .intersects(Region::new(1, 0, 1, 1).unwrap())
    );
    assert!(
        !Region::new(0, 0, 0, 1)
            .unwrap()
            .intersects(Region::new(0, 0, 1, 1).unwrap())
    );
}

#[test]
fn different_grids_and_joint_planar_groups_partition_exactly() {
    let surface = SurfaceDescriptor::new(6, 4, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let left = [0, 0, 0, 0, 2, 0, 0, 0];
    let mut right = [0; 48];
    UnitSelectionEncoding::List
        .encode_into(
            24,
            &[3, 4, 5, 9, 10, 11, 15, 16, 17, 21, 22, 23],
            &mut right,
        )
        .unwrap();
    let groups = [
        UnitGroup::builder(surface, coding(), &[1; 2])
            .with_tiles(3, 2)
            .with_selection(UnitSelection::list(4, &left).unwrap())
            .build()
            .unwrap(),
        UnitGroup::builder(surface, coding(), &[1; 12])
            .with_tiles(1, 1)
            .with_selection(UnitSelection::list(24, &right).unwrap())
            .build()
            .unwrap(),
    ];
    assert_eq!(
        surface.validate_coverage(&groups, &mut CoverageBudget::new(100)),
        Ok(())
    );
    let yuv = SurfaceDescriptor::new(
        5,
        3,
        SampleLayout::NV12,
        ColorDescription::BT709_YUV_LIMITED,
    )
    .unwrap();
    let planar = [
        UnitGroup::builder(yuv, coding(), &[1])
            .with_planes(GroupPlanes::Joint(1))
            .build()
            .unwrap(),
        UnitGroup::builder(yuv, coding(), &[1; 6])
            .with_tiles(1, 1)
            .with_planes(GroupPlanes::Plane(1))
            .build()
            .unwrap(),
    ];
    assert_eq!(
        yuv.validate_coverage(&planar, &mut CoverageBudget::new(100)),
        Ok(())
    );
    assert_eq!(
        planar[0].overlaps(planar[1], 0, &mut CoverageBudget::new(10)),
        Ok(false)
    );
    assert_eq!(
        planar[0].overlaps(planar[1], 2, &mut CoverageBudget::new(10)),
        Err(CoverageError::InvalidPlane(2))
    );
}

#[test]
fn huge_sparse_grid_uses_selected_units_instead_of_billions_of_rows() {
    let surface =
        SurfaceDescriptor::new(1, u32::MAX, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let first = [0; 4];
    let last = (u32::MAX - 1).to_le_bytes();
    let upper = UnitGroup::builder(surface, coding(), &[1])
        .with_tiles(1, 1 << 31)
        .with_selection(UnitSelection::list(2, &first).unwrap())
        .build()
        .unwrap();
    let lower = UnitGroup::builder(surface, coding(), &[1])
        .with_tiles(1, 1)
        .with_selection(UnitSelection::list(u32::MAX, &last).unwrap())
        .build()
        .unwrap();
    let mut budget = CoverageBudget::new(3);
    assert_eq!(upper.overlaps(lower, 0, &mut budget), Ok(false));
    assert_eq!(budget.remaining(), 0);
    assert_eq!(
        upper.overlaps(lower, 0, &mut budget),
        Err(CoverageError::BudgetExceeded)
    );
    let whole = UnitGroup::builder(surface, coding(), &[1]).build().unwrap();
    assert_eq!(
        surface.validate_coverage(&[whole], &mut CoverageBudget::new(2)),
        Ok(())
    );
}

#[test]
fn budget_exhaustion_and_surface_mismatch_never_pass_validation() {
    let surface = SurfaceDescriptor::new(1, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
    let group = UnitGroup::builder(surface, coding(), &[1]).build().unwrap();
    let mut budget = CoverageBudget::new(1);
    assert_eq!(
        surface.validate_coverage(&[group], &mut budget),
        Err(CoverageError::BudgetExceeded)
    );
    assert_eq!(budget.remaining(), 0);
    assert_eq!(
        surface.validate_coverage(&[group], &mut CoverageBudget::new(2)),
        Ok(())
    );
    let empty = SurfaceDescriptor::new(0, 1, SampleLayout::A8, ColorDescription::NONE).unwrap();
    assert_eq!(
        empty.validate_coverage(&[], &mut CoverageBudget::new(0)),
        Ok(())
    );
    assert_eq!(
        empty.validate_coverage(&[group], &mut CoverageBudget::new(10)),
        Err(CoverageError::SurfaceMismatch)
    );
    let huge = SurfaceDescriptor::new(u32::MAX, u32::MAX, SampleLayout::A8, ColorDescription::NONE)
        .unwrap();
    let huge_group = UnitGroup::builder(huge, coding(), &[1]).build().unwrap();
    assert_eq!(
        huge.validate_coverage(&[huge_group, huge_group], &mut CoverageBudget::new(10)),
        Err(CoverageError::AreaOverflow)
    );
}
