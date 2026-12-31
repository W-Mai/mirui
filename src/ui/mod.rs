//! Widget kinds and their shared infrastructure.
//!
//! Built-in widget constructors follow a uniform shape:
//!
//! - `Widget::default()` when no required arguments
//! - `Widget::new(required, ...)` when required arguments exist
//! - `.with_<field>(value)` for optional configuration; chains
//!
//! `Widget::new()` on no-arg widgets is kept as an alias for
//! `Widget::default()` so the call site can stay either form.

pub(crate) mod bindings;
#[doc(hidden)]
pub mod branch;
pub(crate) mod builder;
pub mod clipboard;
pub(crate) mod construction;
pub mod cursor;
pub(crate) mod delivery;
pub mod dirty;
pub(crate) mod geometry;
pub mod icons;
pub mod id;
#[doc(hidden)]
pub mod keyed;
pub(crate) mod layers;
pub mod layout;
pub(crate) mod layout_binding;
mod layout_geometry;
pub(crate) mod lifecycle;
pub mod niche;
pub mod offscreen;
pub mod outline;
pub mod outputs;
pub mod paint_phase;
pub(crate) mod prepared_layout;
mod prop;
pub mod property;
pub(crate) mod recipe;
pub mod render_system;
#[doc(hidden)]
pub mod resource_access;
pub(crate) mod retained;
pub(crate) mod retirement;
pub mod scope;
pub mod selection;
pub(crate) mod sibling_order;
pub mod state;
pub mod style;
pub mod style_view;
pub mod text_input;
pub mod theme;
pub mod view;
pub mod visibility;
pub(crate) mod widget_steps;
pub mod widgets;
pub mod window_chrome;

pub use cursor::{CursorIcon, HoverCursor};
pub use id::{IdMap, NamedId};
pub use layers::AppLayer;
pub use layout::{AspectRatio, GridColumns, GridConfig, GridItem, Track};
pub use layout_binding::{
    LAYOUT_DEPENDENCY_CAPACITY, LayoutAxis, LayoutDependency, LayoutSource, LayoutValues,
};
pub use layout_geometry::{LayoutGeometry, LayoutGeometryRead};
pub use lifecycle::attach_handlers_for;
pub use niche::NicheMap;
pub use offscreen::{
    NodeOpacity, OffscreenGeneration, OffscreenRender, WidgetTexture, WidgetTextureOwned,
    WidgetTextureRead,
};
pub use outline::Outline;
pub use outputs::{Output, Outputs};
pub use paint_phase::{PaintPhaseHost, PaintPhaseHosts};
pub use prop::Prop;
pub use property::WidgetMut;
pub use retirement::{despawn_subtree, retire_or_despawn_subtree, retire_or_despawn_subtree_if};
pub use scope::UiScope;
pub use state::{InteractionState, UserState};
pub use style::{ClassList, FontSize, StylePreset, StyleSheet, StyleSheetPlugin, Typography};
pub use style_view::SuppressFocusRing;

pub(crate) fn flush_bindings(world: &mut crate::ecs::World) {
    bindings::flush_signal_dirty(world);
    style::reconcile_classes(world);
    crate::anim::PropertyAnimationPool::flush_pending_enters(world);
}
pub use theme::{
    ColorScheme, ColorToken, ColorTokenKey, Theme, ThemeCatalog, ThemeError, ThemeSource,
    ThemedColor,
};
pub use view::{IntrinsicSizeCtx, PaintPhase, View, ViewInvalidation, ViewRegistry};
pub use visibility::{Hidden, HitTarget, IgnoreHitTest, InteractionFeedback};
pub use window_chrome::WindowDragRegion;

use alloc::vec::Vec;

use crate::types::Fixed;
use crate::ui::layout::LayoutStyle;

/// Per-node construction defaults and field ownership.
#[derive(Clone, Copy)]
pub struct Widget {
    pub(crate) rule: mirui_schema::widget::DefaultStyle,
    direct: defaults::Fields,
    inline: defaults::Fields,
}
pub(crate) mod defaults;

impl crate::ecs::Component for Widget {}

/// How [`SafeAreaPadding`] combines surface safe-area insets with authored layout padding.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SafeAreaMode {
    /// Use `max(authored_padding, inset)` on each enabled edge (default).
    #[default]
    Minimum,
    /// Add `authored_padding + inset` on each enabled edge.
    Additive,
}

/// Applies unconsumed surface safe-area insets as inner layout padding on selected edges.
///
/// The root viewport already respects surface safe-area insets by default, so ordinary
/// widgets never need this component. Attach `SafeAreaPadding` only inside an
/// [`IgnoreSafeArea`] subtree (or alongside [`IgnoreSafeArea`] on a full-bleed bar/canvas)
/// to keep inner content clear of display corners, cutouts, or system bars, or on the root
/// to switch selected edges to [`SafeAreaMode::Additive`].
#[crate::component]
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SafeAreaPadding {
    pub mode: SafeAreaMode,
    pub top: bool,
    pub right: bool,
    pub bottom: bool,
    pub left: bool,
}

#[mirui::native]
impl Default for SafeAreaPadding {
    fn default() -> Self {
        Self::all()
    }
}

#[mirui::native]
impl SafeAreaPadding {
    /// Pad all four edges with unconsumed safe-area insets (`Minimum` mode).
    pub const fn all() -> Self {
        Self {
            mode: SafeAreaMode::Minimum,
            top: true,
            right: true,
            bottom: true,
            left: true,
        }
    }

    /// Select which edges apply unconsumed safe-area padding (`Minimum` mode).
    pub const fn edges(top: bool, right: bool, bottom: bool, left: bool) -> Self {
        Self {
            mode: SafeAreaMode::Minimum,
            top,
            right,
            bottom,
            left,
        }
    }

    /// Pad only the top edge (status bar / top bezel).
    pub const fn top() -> Self {
        Self::edges(true, false, false, false)
    }

    /// Pad only the right edge.
    pub const fn right() -> Self {
        Self::edges(false, true, false, false)
    }

    /// Pad only the bottom edge (home indicator / bottom bezel).
    pub const fn bottom() -> Self {
        Self::edges(false, false, true, false)
    }

    /// Pad only the left edge.
    pub const fn left() -> Self {
        Self::edges(false, false, false, true)
    }

    /// Pad only the left and right edges (landscape cutouts).
    pub const fn horizontal() -> Self {
        Self::edges(false, true, false, true)
    }

    /// Pad only the top and bottom edges.
    pub const fn vertical() -> Self {
        Self::edges(true, false, true, false)
    }

    /// Override how safe-area insets combine with authored layout padding.
    pub const fn with_mode(mut self, mode: SafeAreaMode) -> Self {
        self.mode = mode;
        self
    }

    /// Use `max(authored_padding, inset)` on enabled edges.
    pub const fn minimum(self) -> Self {
        self.with_mode(SafeAreaMode::Minimum)
    }

    /// Add `authored_padding + inset` on enabled edges.
    pub const fn additive(self) -> Self {
        self.with_mode(SafeAreaMode::Additive)
    }
}

/// Opts a widget out of default or ancestor-applied surface safe-area insets on
/// selected edges.
///
/// On the root widget, enabled edges disable the built-in root safe-area padding
/// and pass those insets down as unconsumed. On a descendant widget, each enabled
/// edge that abuts the safe-area boundary expands outward to the physical viewport
/// edge and restores those insets as unconsumed for descendants (so an inner bar
/// or the same node can selectively pad content via [`SafeAreaPadding`]).
/// Non-abutting edges remain unchanged.
#[crate::component]
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IgnoreSafeArea {
    pub top: bool,
    pub right: bool,
    pub bottom: bool,
    pub left: bool,
}

#[mirui::native]
impl Default for IgnoreSafeArea {
    fn default() -> Self {
        Self::all()
    }
}

#[mirui::native]
impl IgnoreSafeArea {
    /// Ignore safe-area insets on all four edges (full-bleed edge-to-edge).
    pub const fn all() -> Self {
        Self {
            top: true,
            right: true,
            bottom: true,
            left: true,
        }
    }

    /// Select which edges ignore safe-area insets.
    pub const fn edges(top: bool, right: bool, bottom: bool, left: bool) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }

    /// Ignore safe-area insets only on the top edge.
    pub const fn top() -> Self {
        Self::edges(true, false, false, false)
    }

    /// Ignore safe-area insets only on the right edge.
    pub const fn right() -> Self {
        Self::edges(false, true, false, false)
    }

    /// Ignore safe-area insets only on the bottom edge.
    pub const fn bottom() -> Self {
        Self::edges(false, false, true, false)
    }

    /// Ignore safe-area insets only on the left edge.
    pub const fn left() -> Self {
        Self::edges(false, false, false, true)
    }

    /// Ignore safe-area insets only on left and right edges.
    pub const fn horizontal() -> Self {
        Self::edges(false, true, false, true)
    }

    /// Ignore safe-area insets only on top and bottom edges.
    pub const fn vertical() -> Self {
        Self::edges(true, false, true, false)
    }

    /// Returns `true` when at least one edge ignores safe area.
    pub const fn any(&self) -> bool {
        self.top || self.right || self.bottom || self.left
    }
}

/// Resolves a widget's corner radius concentrically against its enclosing
/// rounded container or the physical display's [`Surface::screen_radius`][crate::surface::Surface::screen_radius]:
///
/// `radius = clamp(max(0, outer_radius - corner_inset), min_radius, max_radius)`.
///
/// On flat rectangular displays (`screen_radius == 0`), cleanly falls back to `min_radius`.
#[crate::component]
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConcentricRadius {
    /// Minimum / fallback corner radius when no enclosing rounded corner applies.
    pub min_radius: Fixed,
    /// Optional upper radius clamp (`0` = uncapped).
    pub max_radius: Fixed,
}

#[mirui::native]
impl ConcentricRadius {
    /// Pure concentric radius with `min_radius = 0` and no upper cap.
    pub const fn new() -> Self {
        Self {
            min_radius: Fixed::ZERO,
            max_radius: Fixed::ZERO,
        }
    }

    /// Concentric radius with a minimum fallback radius for flat rectangular displays.
    pub const fn minimum(min_radius: Fixed) -> Self {
        let min_clamped = if min_radius.to_bits() < 0 {
            Fixed::ZERO
        } else {
            min_radius
        };
        Self {
            min_radius: min_clamped,
            max_radius: Fixed::ZERO,
        }
    }

    /// Concentric radius clamped between `min_radius` and `max_radius` (`0` = uncapped).
    pub const fn clamped(min_radius: Fixed, max_radius: Fixed) -> Self {
        let min_clamped = if min_radius.to_bits() < 0 {
            Fixed::ZERO
        } else {
            min_radius
        };
        let max_clamped = if max_radius.to_bits() < 0 {
            Fixed::ZERO
        } else {
            max_radius
        };
        Self {
            min_radius: min_clamped,
            max_radius: max_clamped,
        }
    }
}

/// Effective border radius resolved during layout for entities carrying [`ConcentricRadius`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ComputedBorderRadius(pub Fixed);

impl crate::ecs::Component for ComputedBorderRadius {}

/// Which axes [`FollowContour`] constrains against the enclosing [`DisplayContour`][crate::surface::DisplayContour].
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ContourAxis {
    /// Follow the container's cross axis (`Horizontal` for `Column`, `Vertical` for `Row`,
    /// `Both` for `Stack` and standalone leaves), plus top/bottom or left/right cap clearance.
    #[default]
    Auto,
    /// Fit horizontal spans to the display's horizontal chord at each vertical band.
    Horizontal,
    /// Fit vertical spans to the display's vertical chord at each horizontal band.
    Vertical,
    /// Fit both horizontal and vertical spans against the display contour.
    Both,
}

/// Automatically fits a container's direct children (or a standalone widget) inside the
/// physical rounded-display contour ([`DisplayContour`][crate::surface::DisplayContour]).
///
/// - Automatically expands across ancestor safe-area edges that are purely corner-derived
///   (`surface_inset <= inscribed_safe_area`), while preserving deeper hardware cutouts
///   such as notches or status bars.
/// - On `Column` / vertical scroll containers: narrows and centers each visible child to
///   the exact safe chord width at its viewport vertical band `[y0, y1]`, and applies top
///   cap clearance for narrow centered header elements.
/// - On `Row` / horizontal scroll containers: symmetrically narrows each visible child to
///   the exact safe chord height at its viewport horizontal band `[x0, x1]`.
/// - On `Stack` or standalone leaves: constrains both axes and cap clearances cleanly.
/// - Children with rounded corners (`style.border_radius > 0` or [`ConcentricRadius`])
///   automatically receive concentric arc clearance; sharp children use strict corner bounds.
/// - Zero-cost no-op on rectangular displays (`screen_radius == 0`).
#[crate::component]
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FollowContour {
    /// Optical breathing margin inside the physical display contour (logical px, default `0`).
    pub margin: Fixed,
    /// Axis selection policy (`Auto` by default).
    pub axis: ContourAxis,
}

#[mirui::native]
impl FollowContour {
    /// Follow the display contour with zero extra margin (`Auto` axis).
    pub const fn new() -> Self {
        Self {
            margin: Fixed::ZERO,
            axis: ContourAxis::Auto,
        }
    }

    /// Follow the display contour with an optical breathing margin in logical pixels.
    pub const fn with_margin(margin: Fixed) -> Self {
        Self {
            margin: if margin.is_negative() {
                Fixed::ZERO
            } else {
                margin
            },
            axis: ContourAxis::Auto,
        }
    }

    /// Override which contour axis policy to apply.
    pub const fn with_axis(mut self, axis: ContourAxis) -> Self {
        self.axis = axis;
        self
    }

    /// Constrain only horizontal spans (left/right chords).
    pub const fn horizontal(self) -> Self {
        self.with_axis(ContourAxis::Horizontal)
    }

    /// Constrain only vertical spans (top/bottom chords).
    pub const fn vertical(self) -> Self {
        self.with_axis(ContourAxis::Vertical)
    }

    /// Constrain both horizontal and vertical spans.
    pub const fn both(self) -> Self {
        self.with_axis(ContourAxis::Both)
    }
}

/// Effective corner radius for `entity`: prefers layout-resolved [`ComputedBorderRadius`]
/// when [`ConcentricRadius`] is active, falling back to `style.border_radius`.
#[inline]
pub(crate) fn effective_border_radius(
    world: &crate::ecs::World,
    entity: crate::ecs::Entity,
    style: &Style,
) -> Fixed {
    if let Some(computed) = world.get::<ComputedBorderRadius>(entity) {
        computed.0
    } else {
        style.border_radius
    }
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RenderKey(pub u64);

/// Active root resource maintained by `App::set_root`. Typed callbacks can read `res!(WidgetRoot)` and retrieve its laid-out rectangle with `query!(ComputedRect)`.
#[mirui::native(resource)]
#[derive(Clone, Copy)]
pub struct WidgetRoot(pub crate::ecs::Entity);

#[crate::component]
#[mirui::native(opaque, component)]
#[derive(Clone, Debug)]
pub struct Style {
    pub bg_color: Option<ThemedColor>,
    pub border_color: Option<ThemedColor>,
    pub border_width: Fixed,
    pub border_radius: Fixed,
    /// Local text colour. An absent declaration inherits its parent value.
    pub text_color: Option<ThemedColor>,
    pub font_stack: Option<crate::render::font::FontStack>,
    pub font_size: FontSize,
    pub layout: LayoutStyle,
    pub clip_children: bool,
}

#[mirui::native]
impl Default for Style {
    fn default() -> Self {
        Self {
            bg_color: None,
            border_color: None,
            border_width: Fixed::ZERO,
            border_radius: Fixed::ZERO,
            text_color: None,
            font_stack: None,
            font_size: FontSize::Inherit,
            layout: LayoutStyle::default(),
            clip_children: false,
        }
    }
}

impl Style {
    /// Effective non-negative layout border inset (`border_width.max(0)`).
    #[inline]
    pub fn border_inset(&self) -> Fixed {
        self.border_width.max(Fixed::ZERO)
    }

    pub fn set_bg_color(&mut self, color: impl Into<ThemedColor>) -> &mut Self {
        self.bg_color = Some(color.into());
        self
    }

    pub fn clear_bg_color(&mut self) -> &mut Self {
        self.bg_color = None;
        self
    }

    pub fn set_border_color(&mut self, color: impl Into<ThemedColor>) -> &mut Self {
        self.border_color = Some(color.into());
        self
    }

    pub fn clear_border_color(&mut self) -> &mut Self {
        self.border_color = None;
        self
    }

    pub fn set_text_color(&mut self, color: impl Into<ThemedColor>) -> &mut Self {
        self.text_color = Some(color.into());
        self
    }

    pub fn clear_text_color(&mut self) -> &mut Self {
        self.text_color = None;
        self
    }

    pub fn set_font_token(
        &mut self,
        token: impl Into<crate::render::font::FontToken>,
    ) -> &mut Self {
        self.font_stack = Some(crate::render::font::FontStack::new(token.into()));
        self
    }

    pub fn set_font_stack(
        &mut self,
        stack: impl Into<crate::render::font::FontStack>,
    ) -> &mut Self {
        self.font_stack = Some(stack.into());
        self
    }

    pub fn clear_font_stack(&mut self) -> &mut Self {
        self.font_stack = None;
        self
    }

    pub fn set_font_size(&mut self, size: impl Into<FontSize>) -> &mut Self {
        self.font_size = size.into();
        self
    }

    pub fn clear_font_size(&mut self) -> &mut Self {
        self.font_size = FontSize::Inherit;
        self
    }

    pub fn absolute_at(rect: crate::types::Rect) -> Self {
        Self {
            layout: LayoutStyle {
                position: crate::ui::layout::Position::Absolute,
                left: crate::types::Dimension::Px(rect.x),
                top: crate::types::Dimension::Px(rect.y),
                width: crate::types::Dimension::Px(rect.w),
                height: crate::types::Dimension::Px(rect.h),
                ..LayoutStyle::default()
            },
            ..Self::default()
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/ui/style_tests.rs"]
mod style_tests;

pub struct Children(pub Vec<crate::ecs::Entity>);

impl crate::ecs::Component for Children {}

#[crate::view(component = Children, name = "Children", invalidation = Layout)]
fn children_view() {}

#[mirui::native(component)]
#[derive(Clone, Copy)]
pub struct Parent(pub crate::ecs::Entity);

impl crate::ecs::Component for Parent {}

#[cfg(test)]
#[path = "../../tests/unit/ui/construction_tests.rs"]
mod construction_tests;

/// Resolved post-layout rect (cf. `Style.layout` declarations).
#[mirui::native(component)]
#[derive(Clone, Copy)]
pub struct ComputedRect(pub crate::types::Rect);

impl crate::ecs::Component for ComputedRect {}

/// Marks the entity dirty alongside writing the new position.
pub fn set_position(
    world: &mut crate::ecs::World,
    entity: crate::ecs::Entity,
    x: impl Into<crate::types::Fixed>,
    y: impl Into<crate::types::Fixed>,
) {
    set_position_inner(world, entity, x.into(), y.into(), true);
}

/// Like [`set_position`] but skips the `Dirty` mark. Use when the
/// entity's pixels are about to be moved by something else (e.g. an
/// enclosing scroll container's self-blit) so a redundant redraw is
/// undesirable.
pub fn set_position_quiet(
    world: &mut crate::ecs::World,
    entity: crate::ecs::Entity,
    x: impl Into<crate::types::Fixed>,
    y: impl Into<crate::types::Fixed>,
) {
    set_position_inner(world, entity, x.into(), y.into(), false);
}

fn set_position_inner(
    world: &mut crate::ecs::World,
    entity: crate::ecs::Entity,
    x: crate::types::Fixed,
    y: crate::types::Fixed,
    mark_dirty: bool,
) {
    use crate::types::Dimension;
    use dirty::Dirty;

    let next_left = Dimension::Px(x);
    let next_top = Dimension::Px(y);
    if world
        .get::<Style>(entity)
        .is_some_and(|style| style.layout.left == next_left && style.layout.top == next_top)
    {
        return;
    }

    if let Some(style) = world.get_mut::<Style>(entity) {
        style.layout.left = next_left;
        style.layout.top = next_top;
    }
    if mark_dirty {
        world.insert(entity, Dirty);
    }
}

#[cfg(test)]
#[path = "../../tests/unit/ui/keyed_walk_tests.rs"]
mod keyed_walk_tests;

#[cfg(test)]
#[path = "../../tests/unit/ui/position_tests.rs"]
mod position_tests;
