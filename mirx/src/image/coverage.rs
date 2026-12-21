use super::units::GroupLayout;
use super::{GroupPlanes, SurfaceDescriptor, TileGrid, UnitGroup};

/// Remaining bounded operations for allocation-free surface coverage validation.
///
/// One operation is a group/pair visit, selected-unit visit, or spatial query.
/// Indexed queries have the bounded lookup costs of UnitSelection. No budget
/// exhaustion is treated as valid coverage; callers can retry with more work.
/// Constant-space encoded group validation also charges its documented
/// conservative record/index re-resolution costs through this budget.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CoverageBudget {
    remaining: u64,
}

impl CoverageBudget {
    pub const fn new(operations: u64) -> Self {
        Self {
            remaining: operations,
        }
    }
    pub const fn remaining(self) -> u64 {
        self.remaining
    }
    fn spend(&mut self) -> Result<(), CoverageError> {
        self.spend_many(1)
    }
    pub(crate) fn spend_many(&mut self, operations: u64) -> Result<(), CoverageError> {
        self.remaining = self
            .remaining
            .checked_sub(operations)
            .ok_or(CoverageError::BudgetExceeded)?;
        Ok(())
    }
}

impl SurfaceDescriptor {
    /// Checks exact plane coverage with O(1) memory and explicit work limits.
    /// This does not validate checksums, coding support or reference availability.
    pub fn validate_coverage(
        self,
        groups: &[UnitGroup<'_>],
        budget: &mut CoverageBudget,
    ) -> Result<(), CoverageError> {
        self.validate_coverage_by(groups.len(), |index, _| Ok(groups[index].layout()), budget)
    }

    /// Checks that every group targets this surface and no selected units overlap.
    ///
    /// Unlike [`Self::validate_coverage`], holes are permitted. This is the
    /// coverage rule for a frame that retains unchanged samples from a previous
    /// canvas.
    pub fn validate_disjoint_coverage(
        self,
        groups: &[UnitGroup<'_>],
        budget: &mut CoverageBudget,
    ) -> Result<(), CoverageError> {
        self.validate_disjoint_coverage_by(
            groups.len(),
            |index, _| Ok(groups[index].layout()),
            budget,
        )
    }

    pub(crate) fn validate_coverage_by<'a>(
        self,
        count: usize,
        group_at: impl Fn(usize, &mut CoverageBudget) -> Result<GroupLayout<'a>, CoverageError>,
        budget: &mut CoverageBudget,
    ) -> Result<(), CoverageError> {
        for index in 0..count {
            budget.spend()?;
            let group = group_at(index, budget)?;
            if group.surface != self {
                return Err(CoverageError::SurfaceMismatch);
            }
        }
        for plane in 0..self.plane_count() {
            let geometry = self.plane(plane).unwrap();
            let expected = u64::from(geometry.width()) * u64::from(geometry.height());
            let mut actual = 0u64;
            for index in 0..count {
                budget.spend()?;
                let group = group_at(index, budget)?;
                actual = actual
                    .checked_add(group.covered_area(plane, budget)?)
                    .ok_or(CoverageError::AreaOverflow)?;
            }
            if actual != expected {
                return Err(CoverageError::AreaMismatch {
                    plane,
                    expected,
                    actual,
                });
            }
            for index in 0..count {
                let group = group_at(index, budget)?;
                for other in index + 1..count {
                    if group.overlaps(group_at(other, budget)?, plane, budget)? {
                        return Err(CoverageError::Overlap { plane });
                    }
                }
            }
        }
        Ok(())
    }

    pub(crate) fn validate_disjoint_coverage_by<'a>(
        self,
        count: usize,
        group_at: impl Fn(usize, &mut CoverageBudget) -> Result<GroupLayout<'a>, CoverageError>,
        budget: &mut CoverageBudget,
    ) -> Result<(), CoverageError> {
        for index in 0..count {
            budget.spend()?;
            let group = group_at(index, budget)?;
            if group.surface != self {
                return Err(CoverageError::SurfaceMismatch);
            }
        }
        for plane in 0..self.plane_count() {
            for index in 0..count {
                let group = group_at(index, budget)?;
                for other in index + 1..count {
                    if group.overlaps(group_at(other, budget)?, plane, budget)? {
                        return Err(CoverageError::Overlap { plane });
                    }
                }
            }
        }
        Ok(())
    }
}

impl UnitGroup<'_> {
    /// Reports overlap in one plane, including groups using different tile sizes.
    pub fn overlaps(
        self,
        other: Self,
        plane: u8,
        budget: &mut CoverageBudget,
    ) -> Result<bool, CoverageError> {
        self.layout().overlaps(other.layout(), plane, budget)
    }
}

impl GroupLayout<'_> {
    /// Reports overlap in one plane, including groups using different tile sizes.
    pub(crate) fn overlaps(
        self,
        other: Self,
        plane: u8,
        budget: &mut CoverageBudget,
    ) -> Result<bool, CoverageError> {
        budget.spend()?;
        if self.surface != other.surface {
            return Err(CoverageError::SurfaceMismatch);
        }
        if plane >= self.surface.plane_count() {
            return Err(CoverageError::InvalidPlane(plane));
        }
        if self.selection.is_empty() || other.selection.is_empty() {
            return Ok(false);
        }
        let (Some(grid), Some(other_grid)) = (self.plane_grid(plane), other.plane_grid(plane))
        else {
            return Ok(false);
        };
        if self.selection.len() == grid.len() || other.selection.len() == other_grid.len() {
            return Ok(true);
        }
        let (small, small_grid, large, large_grid) =
            if self.selection.len() <= other.selection.len() {
                (self, grid, other, other_grid)
            } else {
                (other, other_grid, self, grid)
            };
        if small_grid == large_grid {
            for cell in small.selection.iter() {
                budget.spend()?;
                if large.selection.contains(cell) {
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        for cell in small.selection.iter() {
            budget.spend()?;
            let region = small_grid.get(cell as usize).unwrap();
            let first_row = region.y() / large_grid.tile_height();
            let end_row = region.bottom().div_ceil(large_grid.tile_height());
            if (end_row - first_row) as usize > large.selection.len() {
                for other_cell in large.selection.iter() {
                    budget.spend()?;
                    if region.intersects(large_grid.get(other_cell as usize).unwrap()) {
                        return Ok(true);
                    }
                }
            } else {
                let first_column = region.x() / large_grid.tile_width();
                let end_column = region.right().div_ceil(large_grid.tile_width());
                for row in first_row..end_row {
                    budget.spend()?;
                    let start = row * large_grid.columns() + first_column;
                    let end = row * large_grid.columns() + end_column;
                    if large.selection.range(start..end).unwrap().len() != 0 {
                        return Ok(true);
                    }
                }
            }
        }
        Ok(false)
    }

    fn plane_grid(self, plane: u8) -> Option<TileGrid> {
        if !self.planes.contains(plane) {
            return None;
        }
        let geometry = self.surface.plane(plane)?;
        let first = self.grid.get(0)?;
        let first = match self.planes {
            GroupPlanes::Joint(_) => first.for_plane(self.surface, plane).ok()?,
            GroupPlanes::Plane(_) => first,
        };
        TileGrid::new(
            geometry.width(),
            geometry.height(),
            first.width(),
            first.height(),
        )
        .ok()
    }

    fn covered_area(self, plane: u8, budget: &mut CoverageBudget) -> Result<u64, CoverageError> {
        let Some(grid) = self.plane_grid(plane) else {
            return Ok(0);
        };
        if self.selection.len() == grid.len() {
            return Ok(u64::from(grid.width()) * u64::from(grid.height()));
        }
        let mut area = 0u64;
        for cell in self.selection.iter() {
            budget.spend()?;
            let region = grid.get(cell as usize).unwrap();
            area += u64::from(region.width()) * u64::from(region.height());
        }
        Ok(area)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum CoverageError {
    BudgetExceeded,
    SurfaceMismatch,
    InvalidPlane(u8),
    AreaOverflow,
    AreaMismatch {
        plane: u8,
        expected: u64,
        actual: u64,
    },
    Overlap {
        plane: u8,
    },
}

#[cfg(test)]
#[path = "../../tests/unit/image/coverage.rs"]
mod tests;
