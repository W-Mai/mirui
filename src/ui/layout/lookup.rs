//! Slim 3-method [`StyleLookup`] trait, concrete [`LayoutEnv`], and zero-alloc
//! `World`-backed [`LayoutStyleReader`].

use core::ops::Deref;

use crate::ecs::sparse_set::SparseSet;
use crate::ecs::{Entity, World};
use crate::surface::{SafeAreaInsets, SafeAreaSignal};
use crate::types::{Fixed, Rect};
use crate::ui::{ConcentricRadius, IgnoreSafeArea, SafeAreaPadding, Style};

use super::contour::ChildCorner;
use super::safe_area::{EdgeSafePolicy, SafeAreaTable, safe_area_padding};
use super::style::{AspectRatio, DEFAULT_LAYOUT_STYLE, LayoutStyle, hash_layout_style_with_extras};
use super::tree::LayoutInsets;

/// Borrowed-or-overridden effective [`LayoutStyle`] avoiding copies on the common path.
pub(crate) enum ResolvedStyle<'w> {
    Ref(&'w LayoutStyle),
    Owned(LayoutStyle),
}

impl Deref for ResolvedStyle<'_> {
    type Target = LayoutStyle;

    #[inline(always)]
    fn deref(&self) -> &LayoutStyle {
        match self {
            Self::Ref(style) => style,
            Self::Owned(style) => style,
        }
    }
}

/// Minimal per-entity style and inset lookup consumed by the layout solver.
///
/// Tree-level safe-area and display-contour state live in [`LayoutEnv`] rather than
/// inflating this trait.
pub(crate) trait StyleLookup {
    fn style(&self, entity: Entity) -> ResolvedStyle<'_>;

    /// Non-style layout insets (`border_width` and reserved scrollbar gutters).
    #[inline]
    fn insets(&self, _entity: Entity) -> LayoutInsets {
        LayoutInsets::ZERO
    }

    /// Corner rounding source for `entity` (used by `FollowContour` chord fitting).
    #[inline]
    fn child_corner(&self, _entity: Entity) -> ChildCorner {
        ChildCorner::Sharp
    }

    /// Optional positive aspect ratio (`width / height`) from sparse [`AspectRatio`] storage.
    #[inline]
    fn aspect_ratio(&self, _entity: Entity) -> Option<Fixed> {
        None
    }

    /// Deterministic hash covering `style`, `insets(entity)`, and sparse `aspect_ratio(entity)`.
    #[inline]
    fn style_hash(&self, entity: Entity, style: &LayoutStyle) -> u64 {
        hash_layout_style_with_extras(style, self.insets(entity), self.aspect_ratio(entity))
    }
}

/// Concrete tree-level environment passed alongside [`StyleLookup`] to the layout solver.
#[derive(Clone, Copy)]
pub(crate) struct LayoutEnv<'a> {
    pub(crate) safe_area: Option<&'a SafeAreaTable>,
    pub(crate) viewport: Rect,
    pub(crate) grid: Option<(&'a World, &'a super::GridDriver)>,
}

impl<'a> LayoutEnv<'a> {
    pub(crate) const NONE: Self = Self {
        safe_area: None,
        viewport: Rect::ZERO,
        grid: None,
    };

    #[inline]
    pub(crate) const fn new(safe_area: Option<&'a SafeAreaTable>, viewport: Rect) -> Self {
        Self {
            safe_area,
            viewport,
            grid: None,
        }
    }

    #[inline]
    pub(crate) const fn with_grid(
        mut self,
        grid: Option<(&'a World, &'a super::GridDriver)>,
    ) -> Self {
        self.grid = grid;
        self
    }
}

#[derive(Clone, Copy)]
struct RawSafeFallback<'w> {
    padding: Option<&'w SparseSet<SafeAreaPadding>>,
    ignore: Option<&'w SparseSet<IgnoreSafeArea>>,
    root: Option<Entity>,
    insets: SafeAreaInsets,
}

/// Fast zero-allocation effective `LayoutStyle` reader backed directly by `World` storages.
#[derive(Clone, Copy)]
pub(crate) struct LayoutStyleReader<'w> {
    world: &'w World,
    styles: Option<&'w SparseSet<Style>>,
    concentric: Option<&'w SparseSet<ConcentricRadius>>,
    aspect_ratios: Option<&'w SparseSet<AspectRatio>>,
    raw_safe: Option<RawSafeFallback<'w>>,
    safe_table: Option<&'w SafeAreaTable>,
    view_overrides: &'w [crate::ui::view::LayoutStyleHook],
    scroll_gutter: Option<&'w super::ScrollGutterDriver>,
    grid: Option<&'w super::GridDriver>,
}

impl<'w> LayoutStyleReader<'w> {
    #[inline]
    pub(crate) fn new(world: &'w World) -> Self {
        Self::build(world, None)
    }

    #[inline]
    pub(crate) fn with_safe_table(world: &'w World, table: &'w SafeAreaTable) -> Self {
        let safe_table = (!table.is_empty()).then_some(table);
        Self::build(world, safe_table)
    }

    /// Build a [`LayoutEnv`] carrying this reader's active [`SafeAreaTable`] and optional [`GridDriver`].
    #[inline]
    pub(crate) fn env(&self, viewport: Rect) -> LayoutEnv<'w> {
        LayoutEnv::new(self.safe_table, viewport)
            .with_grid(self.grid.map(|driver| (self.world, driver)))
    }

    #[inline]
    fn build(world: &'w World, safe_table: Option<&'w SafeAreaTable>) -> Self {
        let styles = world.storage::<Style>();
        let concentric = world.storage::<ConcentricRadius>();
        let aspect_ratios = world.storage::<AspectRatio>().filter(|s| !s.is_empty());
        let raw_safe = if safe_table.is_some() {
            None
        } else {
            world
                .resource::<SafeAreaSignal>()
                .map(SafeAreaSignal::get_untracked)
                .filter(|insets| !insets.is_zero())
                .map(|insets| RawSafeFallback {
                    padding: world.storage::<SafeAreaPadding>(),
                    ignore: world.storage::<IgnoreSafeArea>(),
                    root: world.resource::<crate::ui::WidgetRoot>().map(|r| r.0),
                    insets,
                })
        };
        let view_overrides = world
            .resource::<crate::ui::view::ViewRegistry>()
            .map_or(&[][..], |registry| {
                registry.active_layout_style_hooks(world)
            });
        let scroll_gutter = world
            .resource::<super::ScrollGutterRuntime>()
            .map(|rt| rt.0);
        let grid = world.resource::<super::GridRuntime>().map(|rt| rt.0);
        Self {
            world,
            styles,
            concentric,
            aspect_ratios,
            raw_safe,
            safe_table,
            view_overrides,
            scroll_gutter,
            grid,
        }
    }

    #[inline]
    pub(crate) fn style(&self, entity: Entity) -> ResolvedStyle<'w> {
        let Some(style) = self.styles.and_then(|s| s.get(entity)) else {
            return ResolvedStyle::Ref(&DEFAULT_LAYOUT_STYLE);
        };
        if self.safe_table.is_none()
            && self.raw_safe.is_none()
            && self.view_overrides.is_empty()
            && !style.layout.has_em()
        {
            return ResolvedStyle::Ref(&style.layout);
        }
        self.style_with_overrides(entity, &style.layout)
    }

    #[inline]
    pub(crate) fn style_from(
        &self,
        entity: Entity,
        authored: &'w LayoutStyle,
    ) -> ResolvedStyle<'w> {
        if self.safe_table.is_none()
            && self.raw_safe.is_none()
            && self.view_overrides.is_empty()
            && !authored.has_em()
        {
            return ResolvedStyle::Ref(authored);
        }
        self.style_with_overrides(entity, authored)
    }

    #[inline]
    pub(crate) fn aspect_ratio(&self, entity: Entity) -> Option<Fixed> {
        self.aspect_ratios
            .and_then(|s| s.get(entity))
            .filter(|r| r.is_active())
            .map(|r| r.0)
    }

    #[inline]
    pub(crate) fn style_hash(&self, entity: Entity, style: &LayoutStyle) -> u64 {
        let h =
            hash_layout_style_with_extras(style, self.insets(entity), self.aspect_ratio(entity));
        match self.grid {
            Some(driver) => (driver.hash_entity)(self.world, entity, h),
            None => h,
        }
    }

    #[inline]
    pub(crate) fn insets(&self, entity: Entity) -> LayoutInsets {
        let style = self.styles.and_then(|s| s.get(entity));
        let border = style.map_or(Fixed::ZERO, Style::border_inset);
        let (scrollbar_right, scrollbar_bottom) = match self.scroll_gutter {
            Some(driver) => (driver.gutter_insets_for)(self.world, entity, style),
            None => (Fixed::ZERO, Fixed::ZERO),
        };
        LayoutInsets {
            border,
            scrollbar_right,
            scrollbar_bottom,
        }
    }

    #[cold]
    fn style_with_overrides(&self, entity: Entity, authored: &'w LayoutStyle) -> ResolvedStyle<'w> {
        let has_em = authored.has_em();
        let safe = if let Some(table) = self.safe_table {
            table.padding_for(entity)
        } else if let Some(raw) = self.raw_safe {
            let pad = raw.padding.and_then(|s| s.get(entity).copied());
            let policy = if raw.root == Some(entity) {
                EdgeSafePolicy::for_root(raw.ignore.and_then(|s| s.get(entity).copied()), pad)
            } else {
                EdgeSafePolicy::from_padding(pad)
            };
            policy.any().then_some((policy, raw.insets))
        } else {
            None
        };
        let has_view_override = !self.view_overrides.is_empty()
            && self
                .view_overrides
                .iter()
                .any(|hook| self.world.has_type_ref(entity, &hook.component));
        if !has_em && safe.is_none() && !has_view_override {
            return ResolvedStyle::Ref(authored);
        }
        let mut layout = *authored;
        if has_em {
            let fallback = Style::default();
            let style = self.styles.and_then(|s| s.get(entity)).unwrap_or(&fallback);
            let lh =
                crate::ui::render_system::resolve_inherited_line_height(self.world, entity, style);
            layout.resolve_em(lh);
        }
        if has_view_override {
            for hook in self.view_overrides {
                if self.world.has_type_ref(entity, &hook.component) {
                    (hook.apply)(self.world, entity, &mut layout);
                }
            }
        }
        if let Some((policy, insets)) = safe {
            if let Some(mode) = policy.top {
                layout.padding.top = safe_area_padding(layout.padding.top, insets.top, mode);
            }
            if let Some(mode) = policy.right {
                layout.padding.right = safe_area_padding(layout.padding.right, insets.right, mode);
            }
            if let Some(mode) = policy.bottom {
                layout.padding.bottom =
                    safe_area_padding(layout.padding.bottom, insets.bottom, mode);
            }
            if let Some(mode) = policy.left {
                layout.padding.left = safe_area_padding(layout.padding.left, insets.left, mode);
            }
        }
        ResolvedStyle::Owned(layout)
    }
}

impl StyleLookup for LayoutStyleReader<'_> {
    #[inline]
    fn style(&self, entity: Entity) -> ResolvedStyle<'_> {
        LayoutStyleReader::style(self, entity)
    }

    #[inline]
    fn insets(&self, entity: Entity) -> LayoutInsets {
        LayoutStyleReader::insets(self, entity)
    }

    #[inline]
    fn child_corner(&self, entity: Entity) -> ChildCorner {
        if let Some(c) = self.concentric.and_then(|s| s.get(entity).copied()) {
            ChildCorner::Concentric(c)
        } else {
            let r = self
                .styles
                .and_then(|s| s.get(entity))
                .map_or(Fixed::ZERO, |s| s.border_radius);
            if r.is_positive() {
                ChildCorner::Fixed(r)
            } else {
                ChildCorner::Sharp
            }
        }
    }

    #[inline]
    fn aspect_ratio(&self, entity: Entity) -> Option<Fixed> {
        LayoutStyleReader::aspect_ratio(self, entity)
    }

    #[inline]
    fn style_hash(&self, entity: Entity, style: &LayoutStyle) -> u64 {
        LayoutStyleReader::style_hash(self, entity, style)
    }
}
