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

pub use id::{IdMap, NamedId};
pub use layers::AppLayer;
pub use layout_binding::{
    LAYOUT_DEPENDENCY_CAPACITY, LayoutAxis, LayoutContainer, LayoutDependency, LayoutSource,
    LayoutValues,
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

pub(crate) fn flush_bindings(world: &mut crate::ecs::World) {
    bindings::flush_signal_dirty(world);
    style::reconcile_classes(world);
    crate::anim::PropertyAnimationPool::flush_pending_enters(world);
}
pub use theme::{
    ColorToken, ColorTokenKey, Theme, ThemeCatalog, ThemeError, ThemeSource, ThemedColor,
};
pub use view::{PaintPhase, View, ViewInvalidation, ViewRegistry};
pub use visibility::{Hidden, HitTarget, IgnoreHitTest, InteractionFeedback};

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

/// How [`RespectSafeArea`] combines surface safe-area insets with authored layout padding.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SafeAreaMode {
    /// Use `max(authored_padding, inset)` on each enabled edge (default).
    #[default]
    Minimum,
    /// Add `authored_padding + inset` on each enabled edge.
    Additive,
}

/// Applies the surface safe area to layout padding on selected edges.
#[crate::component]
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RespectSafeArea {
    pub mode: SafeAreaMode,
    pub top: bool,
    pub right: bool,
    pub bottom: bool,
    pub left: bool,
}

#[mirui::native]
impl Default for RespectSafeArea {
    fn default() -> Self {
        Self::minimum()
    }
}

#[mirui::native]
impl RespectSafeArea {
    /// Minimum-mode safe area on all four edges (`max(padding, inset)`).
    pub const fn minimum() -> Self {
        Self {
            mode: SafeAreaMode::Minimum,
            top: true,
            right: true,
            bottom: true,
            left: true,
        }
    }

    /// Additive-mode safe area on all four edges (`padding + inset`).
    pub const fn additive() -> Self {
        Self {
            mode: SafeAreaMode::Additive,
            top: true,
            right: true,
            bottom: true,
            left: true,
        }
    }

    /// Override how safe-area insets combine with authored layout padding.
    pub const fn with_mode(mut self, mode: SafeAreaMode) -> Self {
        self.mode = mode;
        self
    }

    /// Select which edges apply safe-area insets.
    pub const fn edges(mut self, top: bool, right: bool, bottom: bool, left: bool) -> Self {
        self.top = top;
        self.right = right;
        self.bottom = bottom;
        self.left = left;
        self
    }

    /// Apply safe-area insets only to the top edge (status bar / notch).
    pub const fn top_only(self) -> Self {
        self.edges(true, false, false, false)
    }

    /// Apply safe-area insets only to the right edge.
    pub const fn right_only(self) -> Self {
        self.edges(false, true, false, false)
    }

    /// Apply safe-area insets only to the bottom edge (home indicator).
    pub const fn bottom_only(self) -> Self {
        self.edges(false, false, true, false)
    }

    /// Apply safe-area insets only to the left edge.
    pub const fn left_only(self) -> Self {
        self.edges(false, false, false, true)
    }

    /// Apply safe-area insets only to left and right edges (landscape cutouts).
    pub const fn horizontal(self) -> Self {
        self.edges(false, true, false, true)
    }

    /// Apply safe-area insets only to top and bottom edges.
    pub const fn vertical(self) -> Self {
        self.edges(true, false, true, false)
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
