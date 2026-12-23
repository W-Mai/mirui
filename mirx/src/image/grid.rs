use core::iter::FusedIterator;

use super::SurfaceDescriptor;

/// Unsigned sample coordinates with checked, exclusive right and bottom edges.
///
/// Coordinates are surface pixels until projected with `for_plane`, then plane
/// elements. Indexed and alpha sub-byte layouts remain sample coordinates;
/// this type does not round them to byte addresses or storage strides.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Region {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

impl Region {
    pub fn new(x: u32, y: u32, width: u32, height: u32) -> Result<Self, RegionError> {
        x.checked_add(width)
            .ok_or(RegionError::CoordinateOverflow)?;
        y.checked_add(height)
            .ok_or(RegionError::CoordinateOverflow)?;
        Ok(Self {
            x,
            y,
            width,
            height,
        })
    }

    pub const fn x(self) -> u32 {
        self.x
    }
    pub const fn y(self) -> u32 {
        self.y
    }
    pub const fn width(self) -> u32 {
        self.width
    }
    pub const fn height(self) -> u32 {
        self.height
    }
    pub const fn right(self) -> u32 {
        self.x + self.width
    }
    pub const fn bottom(self) -> u32 {
        self.y + self.height
    }
    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// Tests positive-area intersection; touching edges and empty regions do not overlap.
    pub const fn intersects(self, other: Self) -> bool {
        super::math::region_intersects(
            self.x,
            self.y,
            self.width,
            self.height,
            other.x,
            other.y,
            other.width,
            other.height,
        )
    }

    /// Returns the positive-area intersection in the same coordinate space.
    pub fn intersection(self, other: Self) -> Option<Self> {
        let (x, y, width, height) = super::math::region_intersection(
            self.x,
            self.y,
            self.width,
            self.height,
            other.x,
            other.y,
            other.width,
            other.height,
        )?;
        Some(Self {
            x,
            y,
            width,
            height,
        })
    }

    /// Maps an exact surface region into one plane's element coordinates.
    ///
    /// Interior boundaries must align to subsampling. Only the outer surface
    /// edge may round upward for odd chroma dimensions; arbitrary regions are
    /// never silently expanded into neighboring samples.
    pub fn for_plane(self, surface: SurfaceDescriptor, index: u8) -> Result<Self, RegionError> {
        self.check_bounds(surface.width(), surface.height())?;
        let plane = surface
            .plane(index)
            .ok_or(RegionError::InvalidPlane(index))?;
        let x_multiple = 1u32 << plane.subsample_x_log2();
        let y_multiple = 1u32 << plane.subsample_y_log2();
        let horizontal = Self::project_axis(self.x, self.width, surface.width(), x_multiple);
        let vertical = Self::project_axis(self.y, self.height, surface.height(), y_multiple);
        let (Some((x, width)), Some((y, height))) = (horizontal, vertical) else {
            return Err(RegionError::UnalignedPlaneRegion {
                index,
                x_multiple,
                y_multiple,
            });
        };
        Self::new(x, y, width, height)
    }

    fn project_axis(start: u32, length: u32, extent: u32, multiple: u32) -> Option<(u32, u32)> {
        if length == 0 {
            return Some((start / multiple, 0));
        }
        let end = start + length;
        if start % multiple != 0 || (end != extent && end % multiple != 0) {
            return None;
        }
        let projected = start / multiple;
        Some((projected, end.div_ceil(multiple) - projected))
    }

    fn check_bounds(self, width: u32, height: u32) -> Result<(), RegionError> {
        if self.right() > width || self.bottom() > height {
            return Err(RegionError::OutOfBounds);
        }
        Ok(())
    }
}

impl SurfaceDescriptor {
    /// Checks exact logical surface bounds without clipping or rounding.
    pub fn region(self, x: u32, y: u32, width: u32, height: u32) -> Result<Region, RegionError> {
        let region = Region::new(x, y, width, height)?;
        region.check_bounds(self.width(), self.height())?;
        Ok(region)
    }

    /// Derives one shared grid whose tiles partition every sample plane.
    /// Interior tile edges cannot split a chroma element.
    pub fn tile_grid(self, tile_width: u32, tile_height: u32) -> Result<TileGrid, TileGridError> {
        let grid = TileGrid::new(self.width(), self.height(), tile_width, tile_height)?;
        if !grid.is_empty() {
            for (index, plane) in self.planes().enumerate() {
                let x_multiple = 1u32 << plane.subsample_x_log2();
                let y_multiple = 1u32 << plane.subsample_y_log2();
                if (grid.columns > 1 && tile_width % x_multiple != 0)
                    || (grid.rows > 1 && tile_height % y_multiple != 0)
                {
                    return Err(TileGridError::UnalignedPlaneBoundary {
                        index: index as u8,
                        x_multiple,
                        y_multiple,
                    });
                }
            }
        }
        Ok(grid)
    }
}

/// A row-major regular grid; rectangles are derived instead of stored per tile.
///
/// `new` operates in the supplied coordinate space. Use a surface's `tile_grid`
/// method for joint-plane grids with checked chroma boundaries.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TileGrid {
    width: u32,
    height: u32,
    tile_width: u32,
    tile_height: u32,
    columns: u32,
    rows: u32,
    count: usize,
}

impl TileGrid {
    pub fn new(
        width: u32,
        height: u32,
        tile_width: u32,
        tile_height: u32,
    ) -> Result<Self, TileGridError> {
        if tile_width == 0 || tile_height == 0 {
            return Err(TileGridError::EmptyTile);
        }
        let columns = width.div_ceil(tile_width);
        let rows = height.div_ceil(tile_height);
        let count = columns
            .checked_mul(rows)
            .ok_or(TileGridError::TooManyTiles)?;
        let count = usize::try_from(count).map_err(|_| TileGridError::TooManyTiles)?;
        Ok(Self {
            width,
            height,
            tile_width,
            tile_height,
            columns,
            rows,
            count,
        })
    }

    pub const fn width(self) -> u32 {
        self.width
    }
    pub const fn height(self) -> u32 {
        self.height
    }
    pub const fn tile_width(self) -> u32 {
        self.tile_width
    }
    pub const fn tile_height(self) -> u32 {
        self.tile_height
    }
    pub const fn columns(self) -> u32 {
        self.columns
    }
    pub const fn rows(self) -> u32 {
        self.rows
    }
    pub const fn len(self) -> usize {
        self.count
    }
    pub const fn is_empty(self) -> bool {
        self.count == 0
    }

    /// Resolves an ordinal in constant time and clips only the outer edge tile.
    pub fn get(self, index: usize) -> Option<Region> {
        if index >= self.count {
            return None;
        }
        let (x, y, width, height) = super::math::tile_grid_cell(
            self.width,
            self.height,
            self.tile_width,
            self.tile_height,
            self.columns,
            self.rows,
            index as u32,
        );
        Some(Region {
            x,
            y,
            width,
            height,
        })
    }

    pub fn iter(self) -> Tiles {
        Tiles {
            grid: self,
            front: 0,
            back: self.count,
        }
    }
}

/// Exact-size tile iteration with constant-time forward and backward skips.
#[derive(Clone, Debug)]
pub struct Tiles {
    grid: TileGrid,
    front: usize,
    back: usize,
}

impl Iterator for Tiles {
    type Item = Region;

    fn next(&mut self) -> Option<Self::Item> {
        if self.front == self.back {
            return None;
        }
        let index = self.front;
        self.front += 1;
        self.grid.get(index)
    }

    fn nth(&mut self, n: usize) -> Option<Self::Item> {
        if n >= self.len() {
            self.front = self.back;
            return None;
        }
        self.front += n;
        self.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len(), Some(self.len()))
    }
    fn count(self) -> usize {
        self.len()
    }
    fn last(mut self) -> Option<Self::Item> {
        self.next_back()
    }
}

impl DoubleEndedIterator for Tiles {
    fn next_back(&mut self) -> Option<Self::Item> {
        if self.front == self.back {
            return None;
        }
        self.back -= 1;
        self.grid.get(self.back)
    }

    fn nth_back(&mut self, n: usize) -> Option<Self::Item> {
        if n >= self.len() {
            self.front = self.back;
            return None;
        }
        self.back -= n;
        self.next_back()
    }
}

impl ExactSizeIterator for Tiles {
    fn len(&self) -> usize {
        self.back - self.front
    }
}
impl FusedIterator for Tiles {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum RegionError {
    CoordinateOverflow,
    OutOfBounds,
    InvalidPlane(u8),
    UnalignedPlaneRegion {
        index: u8,
        x_multiple: u32,
        y_multiple: u32,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum TileGridError {
    EmptyTile,
    TooManyTiles,
    UnalignedPlaneBoundary {
        index: u8,
        x_multiple: u32,
        y_multiple: u32,
    },
}

#[cfg(test)]
#[path = "../../tests/unit/image/grid.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../proofs/kani/image/grid.rs"]
mod kani_proofs;
