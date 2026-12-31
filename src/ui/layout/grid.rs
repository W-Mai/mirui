//! Sparse `Grid` configuration (`GridColumns`, `GridConfig`, `GridItem`) and
//! demand-installed runtime helpers.
//!
//! Ordinary non-grid nodes carry 0 bytes of grid state. When an application never
//! instantiates a `Grid` or sets grid properties, [`ensure_grid_runtime`] is never
//! reached and Fat LTO strips the grid solver from the binary (0 B Flash).

use alloc::vec::Vec;

use crate::ecs::{Entity, World};
use crate::types::{Dimension, Fixed};

use super::style::{dim_word, mix_hash};
use super::track::Track;

const INLINE_TRACKS: usize = 8;

/// Column template for [`Grid`](crate::ui::widgets::Grid).
///
/// Supports equal-count grids (`columns: 3`), adaptive grids (`columns: Track::adaptive(250)`),
/// and heterogeneous track lists (`columns: [Track::auto(), Track::flex(1), Track::flex(2)]`)
/// with zero heap allocation up to 8 explicit tracks.
#[mirui::native(opaque)]
#[derive(Clone, Debug)]
pub struct GridColumns(GridColumnsRepr);

#[derive(Clone, Debug)]
enum GridColumnsRepr {
    Count(u16),
    Adaptive { min: Fixed, max: Fixed },
    Static(&'static [Track]),
    Inline([Track; INLINE_TRACKS], u8),
    Owned(Vec<Track>),
}

impl Default for GridColumns {
    #[inline]
    fn default() -> Self {
        Self(GridColumnsRepr::Count(1))
    }
}

#[mirui::native]
impl GridColumns {
    /// Fixed number of equal `1fr` columns (clamped to at least 1).
    #[inline]
    pub const fn count(n: u16) -> Self {
        Self(GridColumnsRepr::Count(if n == 0 { 1 } else { n }))
    }

    /// Adaptive equal-width columns of at least `min` pixels.
    #[inline]
    pub const fn adaptive(min: i32) -> Self {
        Self(GridColumnsRepr::Adaptive {
            min: Fixed::from_int(min),
            max: Fixed::ZERO,
        })
    }

    /// Adaptive equal-width columns clamped to `[min, max]` pixels (`max <= 0` = unbounded).
    #[inline]
    pub const fn adaptive_range(min: i32, max: i32) -> Self {
        Self(GridColumnsRepr::Adaptive {
            min: Fixed::from_int(min),
            max: Fixed::from_int(max),
        })
    }

    /// Build a column list from a borrowed slice of [`Track`]s.
    ///
    /// Stores up to 8 tracks inline with zero heap allocation.
    pub fn from_tracks(tracks: &[Track]) -> Self {
        if tracks.is_empty() {
            return Self::default();
        }
        if tracks.len() == 1
            && let Some(&Track::Adaptive { min, max }) = tracks.first()
        {
            return Self(GridColumnsRepr::Adaptive { min, max });
        }
        if tracks.len() <= INLINE_TRACKS {
            let mut buf = [Track::Auto; INLINE_TRACKS];
            for (dst, &src) in buf.iter_mut().zip(tracks.iter()) {
                *dst = src;
            }
            Self(GridColumnsRepr::Inline(buf, tracks.len() as u8))
        } else {
            Self(GridColumnsRepr::Owned(tracks.to_vec()))
        }
    }
}

impl GridColumns {
    /// Borrow static track slice without copying or allocating.
    #[inline]
    pub const fn from_static(tracks: &'static [Track]) -> Self {
        if tracks.is_empty() {
            Self(GridColumnsRepr::Count(1))
        } else if tracks.len() == 1 {
            match tracks[0] {
                Track::Adaptive { min, max } => Self(GridColumnsRepr::Adaptive { min, max }),
                _ => Self(GridColumnsRepr::Static(tracks)),
            }
        } else {
            Self(GridColumnsRepr::Static(tracks))
        }
    }

    #[inline]
    pub(crate) fn as_view(&self) -> GridColumnsView<'_> {
        match &self.0 {
            GridColumnsRepr::Count(n) => GridColumnsView::Count((*n).max(1)),
            GridColumnsRepr::Adaptive { min, max } => GridColumnsView::Adaptive {
                min: *min,
                max: *max,
            },
            GridColumnsRepr::Static(tracks) => GridColumnsView::Tracks(tracks),
            GridColumnsRepr::Inline(buf, len) => GridColumnsView::Tracks(&buf[..usize::from(*len)]),
            GridColumnsRepr::Owned(tracks) => GridColumnsView::Tracks(tracks.as_slice()),
        }
    }

    #[inline]
    pub(crate) fn hash_into(&self, mut h: u64) -> u64 {
        match self.as_view() {
            GridColumnsView::Count(n) => {
                h = mix_hash(h, 1);
                mix_hash(h, u64::from(n))
            }
            GridColumnsView::Adaptive { min, max } => {
                h = mix_hash(h, 2);
                h = mix_hash(h, min.to_bits() as u32 as u64);
                mix_hash(h, max.to_bits() as u32 as u64)
            }
            GridColumnsView::Tracks(tracks) => {
                h = mix_hash(h, 3 | ((tracks.len() as u64) << 3));
                for &track in tracks {
                    h = hash_track(h, track);
                }
                h
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum GridColumnsView<'a> {
    Count(u16),
    Adaptive { min: Fixed, max: Fixed },
    Tracks(&'a [Track]),
}

#[inline]
const fn hash_track(mut h: u64, track: Track) -> u64 {
    match track {
        Track::Fixed(v) => mix_hash(h, 1 | ((v.to_bits() as u32 as u64) << 3)),
        Track::Percent(v) => mix_hash(h, 2 | ((v.to_bits() as u32 as u64) << 3)),
        Track::Auto => mix_hash(h, 3),
        Track::Flex { weight, min, max } => {
            h = mix_hash(h, 4 | ((weight.to_bits() as u32 as u64) << 3));
            h = mix_hash(h, min.to_bits() as u32 as u64);
            mix_hash(h, max.to_bits() as u32 as u64)
        }
        Track::Adaptive { min, max } => {
            h = mix_hash(h, 5 | ((min.to_bits() as u32 as u64) << 3));
            mix_hash(h, max.to_bits() as u32 as u64)
        }
    }
}

#[mirui::native]
impl PartialEq for GridColumns {
    fn eq(&self, other: &Self) -> bool {
        match (self.as_view(), other.as_view()) {
            (GridColumnsView::Count(a), GridColumnsView::Count(b)) => a == b,
            (
                GridColumnsView::Adaptive { min: a0, max: a1 },
                GridColumnsView::Adaptive { min: b0, max: b1 },
            ) => a0 == b0 && a1 == b1,
            (GridColumnsView::Tracks(a), GridColumnsView::Tracks(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for GridColumns {}

#[mirui::native]
impl From<u16> for GridColumns {
    #[inline]
    fn from(n: u16) -> Self {
        Self::count(n)
    }
}

#[mirui::native]
impl From<i32> for GridColumns {
    #[inline]
    fn from(n: i32) -> Self {
        let clamped = n.clamp(1, i32::from(u16::MAX)) as u16;
        Self::count(clamped)
    }
}

#[mirui::native]
impl From<Track> for GridColumns {
    #[inline]
    fn from(track: Track) -> Self {
        match track {
            Track::Adaptive { min, max } => Self(GridColumnsRepr::Adaptive { min, max }),
            other => Self(GridColumnsRepr::Inline(
                [
                    other,
                    Track::Auto,
                    Track::Auto,
                    Track::Auto,
                    Track::Auto,
                    Track::Auto,
                    Track::Auto,
                    Track::Auto,
                ],
                1,
            )),
        }
    }
}

impl From<&'static [Track]> for GridColumns {
    #[inline]
    fn from(tracks: &'static [Track]) -> Self {
        Self::from_static(tracks)
    }
}

impl<const N: usize> From<&'static [Track; N]> for GridColumns {
    #[inline]
    fn from(tracks: &'static [Track; N]) -> Self {
        Self::from_static(tracks.as_slice())
    }
}

impl<const N: usize> From<[Track; N]> for GridColumns {
    #[inline]
    fn from(tracks: [Track; N]) -> Self {
        Self::from_tracks(&tracks)
    }
}

impl From<Vec<Track>> for GridColumns {
    #[inline]
    fn from(tracks: Vec<Track>) -> Self {
        if tracks.len() <= INLINE_TRACKS {
            Self::from_tracks(&tracks)
        } else {
            Self(GridColumnsRepr::Owned(tracks))
        }
    }
}

/// Sparse container component attached only to [`Grid`](crate::ui::widgets::Grid) entities.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridConfig {
    pub columns: GridColumns,
    pub row_height: Dimension,
}

impl Default for GridConfig {
    #[inline]
    fn default() -> Self {
        Self {
            columns: GridColumns::default(),
            row_height: Dimension::Auto,
        }
    }
}

impl crate::ecs::Component for GridConfig {}

impl GridConfig {
    #[inline]
    pub(crate) fn hash_into_with_row_height(&self, h: u64, row_height: Dimension) -> u64 {
        let h = self.columns.hash_into(h);
        mix_hash(h, dim_word(row_height))
    }
}

/// Sparse per-child grid placement component (`col_span`).
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridItem {
    pub col_span: u16,
}

impl Default for GridItem {
    #[inline]
    fn default() -> Self {
        Self { col_span: 1 }
    }
}

impl crate::ecs::Component for GridItem {}

impl GridItem {
    #[inline]
    pub const fn col_span(span: u16) -> Self {
        Self {
            col_span: if span == 0 { 1 } else { span },
        }
    }
}

/// Install the demand-driven [`GridRuntime`](super::GridRuntime) driver once per `World`.
///
/// Only reachable from grid construction / property setters, preserving 0 B Flash DCE
/// when an application never constructs a `Grid`.
#[inline]
pub(crate) fn ensure_grid_runtime(world: &mut World) {
    if world.resource::<super::GridRuntime>().is_none() {
        world.watch_component_revision::<GridConfig>();
        world.watch_component_revision::<GridItem>();
        world.insert_resource(super::GridRuntime(&super::solver::grid::GRID_DRIVER));
    }
}

/// Attach a default [`GridConfig`] to `entity` and ensure [`GridRuntime`](super::GridRuntime).
pub(crate) fn init_grid_config(world: &mut World, entity: Entity) {
    ensure_grid_runtime(world);
    if !world.has::<GridConfig>(entity) {
        world.insert(entity, GridConfig::default());
    }
}

/// Set or update [`GridConfig::columns`] on `entity`. Returns `true` when the value changed.
pub(crate) fn set_grid_columns(world: &mut World, entity: Entity, columns: GridColumns) -> bool {
    ensure_grid_runtime(world);
    if let Some(cfg) = world.get_mut::<GridConfig>(entity) {
        if cfg.columns == columns {
            return false;
        }
        cfg.columns = columns;
        return true;
    }
    world.insert(
        entity,
        GridConfig {
            columns,
            row_height: Dimension::Auto,
        },
    );
    true
}

/// Set or update [`GridConfig::row_height`] on `entity`. Returns `true` when the value changed.
pub(crate) fn set_grid_row_height(
    world: &mut World,
    entity: Entity,
    row_height: Dimension,
) -> bool {
    ensure_grid_runtime(world);
    if let Some(cfg) = world.get_mut::<GridConfig>(entity) {
        if cfg.row_height == row_height {
            return false;
        }
        cfg.row_height = row_height;
        return true;
    }
    world.insert(
        entity,
        GridConfig {
            columns: GridColumns::default(),
            row_height,
        },
    );
    true
}

/// Set or clear [`GridItem::col_span`] on `entity`. Returns `true` when the value changed.
pub(crate) fn set_col_span(world: &mut World, entity: Entity, span: u16) -> bool {
    let span = span.max(1);
    if span == 1 {
        if let Some(item) = world.get::<GridItem>(entity)
            && item.col_span != 1
        {
            world.remove::<GridItem>(entity);
            return true;
        }
        return false;
    }
    ensure_grid_runtime(world);
    if let Some(item) = world.get_mut::<GridItem>(entity) {
        if item.col_span == span {
            return false;
        }
        item.col_span = span;
        return true;
    }
    world.insert(entity, GridItem { col_span: span });
    true
}
