use crate::ecs::{Entity, World};
use crate::input::event::input::{
    PointerButton, PointerCancel, PointerDown, PointerMove, PointerUp,
};
use crate::input::event::scroll::{ScrollBounds, ScrollOffset};
use crate::render::command::DrawCommand;
use crate::render::font::{Font, FontManager};
use crate::surface::DisplayInfo;
use crate::types::{Color, Fixed, Point, Rect};
use crate::ui::theme::{ColorToken, ThemedColor};
use crate::ui::view::PaintCtx;
use crate::ui::{ComputedRect, Style};

/// A single scrollbar axis (used by [`Scrollbar::geometry`] and [`ScrollbarState`]).
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollbarAxis {
    #[default]
    Vertical,
    Horizontal,
}

/// Which axes a [`Scrollbar`] attaches to.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollbarAxes {
    #[default]
    Vertical,
    Horizontal,
    Both,
}

/// How a [`Scrollbar`] occupies space inside a scroll container's padding box.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollbarPlacement {
    /// Reserve a stable gutter of `thickness` flush inside `padding_rect`, shrinking
    /// `content_rect`, `child_clip`, `ScrollBounds`, and `PaintedScroll` so children
    /// never overlap the scrollbar (ideal for TUI and desktop layouts).
    #[default]
    Reserve,
    /// Float over children inside `padding_rect` without shifting layout.
    Overlay,
}

/// Visibility policy for a [`Scrollbar`].
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollbarVisibility {
    /// Hide thumb/track visuals when `max_scroll <= 0` while keeping the `Reserve`
    /// gutter width stable so content never oscillates or reflows.
    #[default]
    Auto,
    /// Always paint track/thumb when the track has non-zero extent.
    Always,
    /// Suppress both gutter reservation and painting (bindable reactively).
    Hidden,
}

/// Transient hover/drag interaction flags passed into [`Scrollbar::geometry`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrollbarInteraction {
    pub hovered: bool,
    pub dragging: bool,
}

/// Resolved logical geometry of a single scrollbar axis inside a container's `padding_rect`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollbarGeometry {
    pub track: Rect,
    pub thumb: Rect,
    /// Scroll progress in `0..=1`.
    pub ratio: Fixed,
    /// Visible fraction `viewport / content` in `0..=1`.
    pub visible_fraction: Fixed,
    pub hovered: bool,
    pub dragging: bool,
}

/// Live pointer hover & thumb-drag state tracked by [`Scrollbar`] on a scrollable entity.
///
/// Exposed publicly so Tier-2 custom `#[view(..., phase = AfterChildren)]` renderers
/// can read hover/drag state alongside [`Scrollbar::geometry`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrollbarState {
    pub hovered_axis: Option<ScrollbarAxis>,
    pub dragging_axis: Option<ScrollbarAxis>,
    /// Pointer offset from the start of the dragged thumb along the active axis.
    pub grab_offset: Fixed,
}

impl crate::ecs::Component for ScrollbarState {}

impl ScrollbarState {
    #[inline]
    pub const fn interaction_for(&self, axis: ScrollbarAxis) -> ScrollbarInteraction {
        ScrollbarInteraction {
            hovered: matches!(self.hovered_axis, Some(a) if a as u8 == axis as u8),
            dragging: matches!(self.dragging_axis, Some(a) if a as u8 == axis as u8),
        }
    }
}

/// Attached scrollbar capability component for any scrollable entity (`Scroll`, `LazyList`, `Table`,
/// or custom `ScrollConfig + ScrollOffset` container).
///
/// Attach declaratively via `Scroll (id: "logs") [Scrollbar::vertical()]` or dynamically via
/// `commands.insert(entity, Scrollbar::vertical())` / `commands.remove::<Scrollbar>(entity)`.
///
/// Call [`.custom_paint()`](Self::custom_paint) to suppress the built-in painter while retaining
/// layout gutter reservation, hit-testing, and thumb drag interaction for a user
/// `#[view(component = MyBar, phase = AfterChildren)]` backed by [`Self::geometry`].
#[mirui::native(opaque(fields, owned), component)]
#[crate::component]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scrollbar {
    pub axes: ScrollbarAxes,
    pub placement: ScrollbarPlacement,
    pub visibility: ScrollbarVisibility,
    /// Logical thickness (`0` = auto from inherited `line_height`: GUI `lh=16 -> 6px`, TUI `1 cell`).
    pub thickness: Fixed,
    /// Minimum thumb extent (`0` = auto from `line_height` & `pixel_aspect`: GUI `24px`, TUI `1 cell`).
    pub min_thumb: Fixed,
    pub track_color: Option<ThemedColor>,
    pub thumb_color: ThemedColor,
    pub active_thumb_color: ThemedColor,
    /// When `true`, built-in painting is skipped while keeping gutter, hit-test, and drag logic.
    pub custom_paint: bool,
}

#[mirui::native]
impl Default for Scrollbar {
    fn default() -> Self {
        Self::vertical()
    }
}

impl Scrollbar {
    pub const fn vertical() -> Self {
        Self::new(ScrollbarAxes::Vertical)
    }

    pub const fn horizontal() -> Self {
        Self::new(ScrollbarAxes::Horizontal)
    }

    pub const fn both() -> Self {
        Self::new(ScrollbarAxes::Both)
    }

    pub const fn new(axes: ScrollbarAxes) -> Self {
        Self {
            axes,
            placement: ScrollbarPlacement::Reserve,
            visibility: ScrollbarVisibility::Auto,
            thickness: Fixed::ZERO,
            min_thumb: Fixed::ZERO,
            track_color: Some(ThemedColor::Token(ColorToken::SurfaceVariant)),
            thumb_color: ThemedColor::Token(ColorToken::Outline),
            active_thumb_color: ThemedColor::Token(ColorToken::Primary),
            custom_paint: false,
        }
    }

    pub const fn with_axes(mut self, axes: ScrollbarAxes) -> Self {
        self.axes = axes;
        self
    }

    pub const fn with_placement(mut self, placement: ScrollbarPlacement) -> Self {
        self.placement = placement;
        self
    }

    pub const fn with_visibility(mut self, visibility: ScrollbarVisibility) -> Self {
        self.visibility = visibility;
        self
    }

    pub fn with_thickness(mut self, thickness: impl Into<Fixed>) -> Self {
        self.thickness = thickness.into();
        self
    }

    pub fn with_min_thumb(mut self, min_thumb: impl Into<Fixed>) -> Self {
        self.min_thumb = min_thumb.into();
        self
    }

    pub fn with_track_color(mut self, color: impl Into<Option<ThemedColor>>) -> Self {
        self.track_color = color.into();
        self
    }

    pub fn with_thumb_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.thumb_color = color.into();
        self
    }

    pub fn with_active_thumb_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.active_thumb_color = color.into();
        self
    }

    /// Suppress built-in painting so a user `#[view(..., phase = AfterChildren)]` renders custom
    /// visuals using [`Self::geometry`] while retaining all gutter, hit-test, and drag logic.
    pub const fn custom_paint(mut self) -> Self {
        self.custom_paint = true;
        self
    }

    pub const fn with_custom_paint(mut self, custom_paint: bool) -> Self {
        self.custom_paint = custom_paint;
        self
    }

    #[inline]
    pub const fn has_axis(&self, axis: ScrollbarAxis) -> bool {
        matches!(
            (self.axes, axis),
            (ScrollbarAxes::Vertical, ScrollbarAxis::Vertical)
                | (ScrollbarAxes::Horizontal, ScrollbarAxis::Horizontal)
                | (ScrollbarAxes::Both, _)
        )
    }

    /// Resolve logical scrollbar thickness from explicit override or inherited `line_height`.
    pub fn resolved_thickness(&self, line_height: Fixed) -> Fixed {
        if self.thickness > Fixed::ZERO {
            return self.thickness;
        }
        let lh = line_height.max(Fixed::ONE);
        ((lh * Fixed::from_int(3)) / Fixed::from_int(8))
            .round()
            .max(Fixed::ONE)
    }

    /// Resolve minimum logical thumb length along `axis`.
    pub fn resolved_min_thumb(
        &self,
        axis: ScrollbarAxis,
        line_height: Fixed,
        pixel_aspect: Fixed,
    ) -> Fixed {
        if self.min_thumb > Fixed::ZERO {
            return self.min_thumb;
        }
        let lh = line_height.max(Fixed::ONE);
        if lh <= Fixed::ONE {
            return Fixed::ONE;
        }
        match axis {
            ScrollbarAxis::Vertical => ((lh * Fixed::from_int(3)) / Fixed::from_int(2))
                .round()
                .max(Fixed::ONE),
            ScrollbarAxis::Horizontal => {
                let aspect = if pixel_aspect > Fixed::ZERO {
                    pixel_aspect
                } else {
                    Fixed::ONE
                };
                ((lh * Fixed::from_int(3)) / Fixed::from_int(2) / aspect)
                    .round()
                    .max(Fixed::ONE)
            }
        }
    }

    /// Reserved `(right, bottom)` layout gutter inside `padding_rect`.
    ///
    /// In `Reserve` mode, the gutter stays stable for `Auto` and `Always` visibility
    /// (preventing layout oscillation) and collapses to zero for `Hidden` or `Overlay`.
    pub fn gutter_insets(&self, line_height: Fixed) -> (Fixed, Fixed) {
        if self.placement != ScrollbarPlacement::Reserve
            || self.visibility == ScrollbarVisibility::Hidden
        {
            return (Fixed::ZERO, Fixed::ZERO);
        }
        let t = self.resolved_thickness(line_height);
        match self.axes {
            ScrollbarAxes::Vertical => (t, Fixed::ZERO),
            ScrollbarAxes::Horizontal => (Fixed::ZERO, t),
            ScrollbarAxes::Both => (t, t),
        }
    }

    /// Resolve track/thumb rects in the coordinate space of `padding_rect` for `axis`.
    ///
    /// Returns `None` if hidden (`Hidden`, or `Auto` with `max_scroll <= 0`), `axis` is not
    /// enabled on this scrollbar, or the track has collapsed to zero area.
    #[allow(clippy::too_many_arguments)]
    pub fn geometry(
        &self,
        axis: ScrollbarAxis,
        padding_rect: Rect,
        bounds: ScrollBounds,
        offset: ScrollOffset,
        line_height: Fixed,
        pixel_aspect: Fixed,
        interaction: ScrollbarInteraction,
    ) -> Option<ScrollbarGeometry> {
        if self.visibility == ScrollbarVisibility::Hidden || !self.has_axis(axis) {
            return None;
        }
        if padding_rect.w <= Fixed::ZERO || padding_rect.h <= Fixed::ZERO {
            return None;
        }

        let (max_scroll, viewport_extent, content_extent, scroll_pos, other_max) = match axis {
            ScrollbarAxis::Vertical => (
                bounds.max_y,
                bounds.viewport_height,
                bounds.content_height,
                offset.y,
                bounds.max_x,
            ),
            ScrollbarAxis::Horizontal => (
                bounds.max_x,
                bounds.viewport_width,
                bounds.content_width,
                offset.x,
                bounds.max_y,
            ),
        };
        if self.visibility == ScrollbarVisibility::Auto && max_scroll <= Fixed::ZERO {
            return None;
        }

        let t = self.resolved_thickness(line_height);
        let reserve_corner = self.axes == ScrollbarAxes::Both
            && (self.placement == ScrollbarPlacement::Reserve
                || self.visibility == ScrollbarVisibility::Always
                || other_max > Fixed::ZERO);
        let corner = if reserve_corner { t } else { Fixed::ZERO };

        let track = match axis {
            ScrollbarAxis::Vertical => {
                let tw = t.min(padding_rect.w);
                let th = (padding_rect.h - corner).max(Fixed::ZERO);
                Rect {
                    x: padding_rect.x + (padding_rect.w - tw).max(Fixed::ZERO),
                    y: padding_rect.y,
                    w: tw,
                    h: th,
                }
            }
            ScrollbarAxis::Horizontal => {
                let th = t.min(padding_rect.h);
                let tw = (padding_rect.w - corner).max(Fixed::ZERO);
                Rect {
                    x: padding_rect.x,
                    y: padding_rect.y + (padding_rect.h - th).max(Fixed::ZERO),
                    w: tw,
                    h: th,
                }
            }
        };
        if track.w <= Fixed::ZERO || track.h <= Fixed::ZERO {
            return None;
        }

        let track_len = match axis {
            ScrollbarAxis::Vertical => track.h,
            ScrollbarAxis::Horizontal => track.w,
        };
        let visible_fraction = if content_extent > Fixed::ZERO {
            (viewport_extent / content_extent).clamp(Fixed::ZERO, Fixed::ONE)
        } else {
            Fixed::ONE
        };
        let ratio = if max_scroll > Fixed::ZERO {
            (scroll_pos / max_scroll).clamp(Fixed::ZERO, Fixed::ONE)
        } else {
            Fixed::ZERO
        };

        let min_len = self
            .resolved_min_thumb(axis, line_height, pixel_aspect)
            .min(track_len);
        let raw_thumb_len = (track_len * visible_fraction).clamp(min_len, track_len);
        let cell_snapped = line_height.max(Fixed::ONE) <= Fixed::ONE;
        let thumb_len = if cell_snapped {
            raw_thumb_len.round().clamp(min_len, track_len)
        } else {
            raw_thumb_len
        };
        let travel = (track_len - thumb_len).max(Fixed::ZERO);
        let thumb_offset = if cell_snapped {
            (travel * ratio).round().clamp(Fixed::ZERO, travel)
        } else {
            (travel * ratio).clamp(Fixed::ZERO, travel)
        };

        let thumb = match axis {
            ScrollbarAxis::Vertical => Rect {
                x: track.x,
                y: track.y + thumb_offset,
                w: track.w,
                h: thumb_len,
            },
            ScrollbarAxis::Horizontal => Rect {
                x: track.x + thumb_offset,
                y: track.y,
                w: thumb_len,
                h: track.h,
            },
        };

        Some(ScrollbarGeometry {
            track,
            thumb,
            ratio,
            visible_fraction,
            hovered: interaction.hovered,
            dragging: interaction.dragging,
        })
    }
}

type ScrollbarRectPairFn = fn(&World, Entity, Rect, Option<&Style>) -> [Option<Rect>; 2];

pub(crate) struct ScrollbarDriver {
    pub(crate) gutter_damage_rects: ScrollbarRectPairFn,
    pub(crate) has_nontransferable_after_children: fn(&World, Entity) -> bool,
    pub(crate) overlay_hit_rects: ScrollbarRectPairFn,
    pub(crate) clear_stale_hover: fn(&mut World, Option<Entity>),
    pub(crate) potential_extra_targets: fn(&World, Entity) -> usize,
}

/// Demand-installed runtime handle keeping [`Scrollbar`] geometry, damage, and hit-test
/// code 100% dead-code eliminated in binaries that never construct a [`Scrollbar`].
pub(crate) struct ScrollbarRuntime(pub(crate) &'static ScrollbarDriver);

static SCROLLBAR_DRIVER: ScrollbarDriver = ScrollbarDriver {
    gutter_damage_rects: gutter_damage_rects_impl,
    has_nontransferable_after_children: has_nontransferable_after_children_impl,
    overlay_hit_rects: overlay_hit_rects_impl,
    clear_stale_hover: clear_stale_hover_impl,
    potential_extra_targets: potential_extra_targets_impl,
};

static SCROLLBAR_GUTTER_DRIVER: crate::ui::layout::ScrollGutterDriver =
    crate::ui::layout::ScrollGutterDriver {
        gutter_insets_for: gutter_insets_for_impl,
        scroll_viewport_rect: scroll_viewport_rect_impl,
    };

pub(crate) fn install_runtime(world: &mut World) {
    world.watch_component_in_group::<Scrollbar>(crate::ecs::world::RevisionGroup::Geometry);
    world.watch_component_in_group::<Scrollbar>(crate::ecs::world::RevisionGroup::NonStyleGeometry);
    if world.resource::<ScrollbarRuntime>().is_none() {
        world.insert_resource(ScrollbarRuntime(&SCROLLBAR_DRIVER));
    }
    if world
        .resource::<crate::ui::layout::ScrollGutterRuntime>()
        .is_none()
    {
        world.insert_resource(crate::ui::layout::ScrollGutterRuntime(
            &SCROLLBAR_GUTTER_DRIVER,
        ));
    }
}

#[inline]
pub(crate) fn gutter_insets_for(
    world: &World,
    entity: Entity,
    style: Option<&Style>,
) -> (Fixed, Fixed) {
    crate::ui::layout::gutter_insets_for(world, entity, style)
}

/// Inner scrollable viewport rect: `rect` inset by `border_inset` and any reserved scrollbar gutter.
#[inline]
pub(crate) fn scroll_viewport_rect(
    world: &World,
    entity: Entity,
    rect: Rect,
    style: Option<&Style>,
) -> Rect {
    crate::ui::layout::scroll_viewport_rect(world, entity, rect, style)
}

/// Returns `true` when `entity` owns a non-standard `AfterChildren` painter (such as a custom
/// scrollbar or user post-children overlay) that may draw over scrolled children.
#[inline]
pub(crate) fn has_nontransferable_after_children(world: &World, entity: Entity) -> bool {
    if let Some(rt) = world.resource::<ScrollbarRuntime>() {
        return (rt.0.has_nontransferable_after_children)(world, entity);
    }
    world
        .resource::<crate::ui::view::ViewRegistry>()
        .is_some_and(|registry| {
            registry.has_after_children_paint() && registry.has_after_children_for(world, entity)
        })
}

/// Gutter strips inside `padding_rect` that must repaint whenever a `Reserve` scroll container
/// performs a fast `PaintedScroll` self-blit so the scrollbar thumb updates in sync.
#[inline]
pub(crate) fn gutter_damage_rects(
    world: &World,
    entity: Entity,
    rect: Rect,
    style: Option<&Style>,
) -> [Option<Rect>; 2] {
    world
        .resource::<ScrollbarRuntime>()
        .map_or([None, None], |rt| {
            (rt.0.gutter_damage_rects)(world, entity, rect, style)
        })
}

/// Post-children hit rectangles for active `Overlay` scrollbars so clicking/dragging a floating
/// thumb beats full-width clickable child rows underneath.
#[inline]
pub(crate) fn overlay_hit_rects(
    world: &World,
    entity: Entity,
    rect: Rect,
    style: Option<&Style>,
) -> [Option<Rect>; 2] {
    world
        .resource::<ScrollbarRuntime>()
        .map_or([None, None], |rt| {
            (rt.0.overlay_hit_rects)(world, entity, rect, style)
        })
}

/// Clear hover highlight on any idle [`Scrollbar`] whose entity no longer contains `target`.
#[inline]
pub(crate) fn clear_stale_hover(world: &mut World, target: Option<Entity>) {
    if let Some(clear) = world
        .resource::<ScrollbarRuntime>()
        .map(|rt| rt.0.clear_stale_hover)
    {
        clear(world, target);
    }
}

#[inline]
pub(crate) fn potential_extra_targets(world: &World, entity: Entity) -> usize {
    world
        .resource::<ScrollbarRuntime>()
        .map_or(0, |rt| (rt.0.potential_extra_targets)(world, entity))
}

#[inline]
fn pixel_aspect_from(display: Option<&DisplayInfo>) -> Fixed {
    display.map_or(Fixed::ONE, DisplayInfo::effective_pixel_aspect)
}

fn potential_extra_targets_impl(world: &World, entity: Entity) -> usize {
    if world.has::<Scrollbar>(entity) { 2 } else { 0 }
}

fn gutter_insets_for_impl(world: &World, entity: Entity, style: Option<&Style>) -> (Fixed, Fixed) {
    let Some(bar) = world.get::<Scrollbar>(entity) else {
        return (Fixed::ZERO, Fixed::ZERO);
    };
    if bar.placement != ScrollbarPlacement::Reserve || bar.visibility == ScrollbarVisibility::Hidden
    {
        return (Fixed::ZERO, Fixed::ZERO);
    }
    let lh = match style {
        Some(style) => {
            crate::ui::render_system::resolve_inherited_line_height(world, entity, style)
        }
        None => Fixed::from_int(16),
    };
    bar.gutter_insets(lh)
}

fn scroll_viewport_rect_impl(
    world: &World,
    entity: Entity,
    rect: Rect,
    style: Option<&Style>,
) -> Rect {
    let bw = style.map_or(Fixed::ZERO, Style::border_inset);
    let pad = rect.inset_uniform(bw);
    let (gr, gb) = gutter_insets_for_impl(world, entity, style);
    Rect {
        x: pad.x,
        y: pad.y,
        w: (pad.w - gr).max(Fixed::ZERO),
        h: (pad.h - gb).max(Fixed::ZERO),
    }
}

fn is_overlay_active_impl(world: &World, entity: Entity) -> bool {
    world.get::<Scrollbar>(entity).is_some_and(|bar| {
        bar.placement == ScrollbarPlacement::Overlay
            && bar.visibility != ScrollbarVisibility::Hidden
    })
}

fn has_nontransferable_after_children_impl(world: &World, entity: Entity) -> bool {
    if is_overlay_active_impl(world, entity) {
        return true;
    }
    let Some(registry) = world.resource::<crate::ui::view::ViewRegistry>() else {
        return false;
    };
    if !registry.has_after_children_paint() {
        return false;
    }
    let custom_scrollbar = world
        .get::<Scrollbar>(entity)
        .is_some_and(|bar| bar.custom_paint);
    let scrollbar_key = crate::ecs::ComponentKey::of::<Scrollbar>();
    for view in registry.after_children_paint_iter() {
        if !view
            .component_filter_ref()
            .is_none_or(|ty| world.has_type_ref(entity, ty))
        {
            continue;
        }
        if view.component_filter() != Some(scrollbar_key) || custom_scrollbar {
            return true;
        }
    }
    false
}

fn gutter_damage_rects_impl(
    world: &World,
    entity: Entity,
    rect: Rect,
    style: Option<&Style>,
) -> [Option<Rect>; 2] {
    let (gr, gb) = gutter_insets_for_impl(world, entity, style);
    if gr <= Fixed::ZERO && gb <= Fixed::ZERO {
        return [None, None];
    }
    let bw = style.map_or(Fixed::ZERO, Style::border_inset);
    let pad = rect.inset_uniform(bw);
    let right = (gr > Fixed::ZERO && pad.w > Fixed::ZERO && pad.h > Fixed::ZERO).then(|| {
        let w = gr.min(pad.w);
        Rect {
            x: pad.x + (pad.w - w).max(Fixed::ZERO),
            y: pad.y,
            w,
            h: pad.h,
        }
    });
    let bottom = (gb > Fixed::ZERO && pad.w > Fixed::ZERO && pad.h > Fixed::ZERO).then(|| {
        let h = gb.min(pad.h);
        Rect {
            x: pad.x,
            y: pad.y + (pad.h - h).max(Fixed::ZERO),
            w: pad.w,
            h,
        }
    });
    [right, bottom]
}

fn overlay_hit_rects_impl(
    world: &World,
    entity: Entity,
    rect: Rect,
    style: Option<&Style>,
) -> [Option<Rect>; 2] {
    let Some(bar) = world.get::<Scrollbar>(entity) else {
        return [None, None];
    };
    if bar.placement != ScrollbarPlacement::Overlay || bar.visibility == ScrollbarVisibility::Hidden
    {
        return [None, None];
    }
    let Some(&offset) = world.get::<ScrollOffset>(entity) else {
        return [None, None];
    };
    let bounds = world
        .get::<ScrollBounds>(entity)
        .copied()
        .or_else(|| crate::input::event::scroll::bounds::scroll_bounds(world, entity))
        .unwrap_or_default();
    let bw = style.map_or(Fixed::ZERO, Style::border_inset);
    let pad = rect.inset_uniform(bw);
    let lh = match style {
        Some(style) => {
            crate::ui::render_system::resolve_inherited_line_height(world, entity, style)
        }
        None => Fixed::from_int(16),
    };
    let aspect = pixel_aspect_from(world.resource::<DisplayInfo>());
    let v = bar
        .geometry(
            ScrollbarAxis::Vertical,
            pad,
            bounds,
            offset,
            lh,
            aspect,
            ScrollbarInteraction::default(),
        )
        .map(|g| g.track);
    let h = bar
        .geometry(
            ScrollbarAxis::Horizontal,
            pad,
            bounds,
            offset,
            lh,
            aspect,
            ScrollbarInteraction::default(),
        )
        .map(|g| g.track);
    [v, h]
}

fn clear_stale_hover_impl(world: &mut World, target: Option<Entity>) {
    let any_hovered = world.storage::<ScrollbarState>().is_some_and(|states| {
        states
            .iter()
            .any(|(_, s)| s.hovered_axis.is_some() && s.dragging_axis.is_none())
    });
    if !any_hovered {
        return;
    }
    let mut index = 0;
    while let Some(entity) = world
        .storage::<ScrollbarState>()
        .and_then(|s| s.entities().get(index))
        .copied()
    {
        index += 1;
        let should_clear = world.get::<ScrollbarState>(entity).is_some_and(|state| {
            state.hovered_axis.is_some()
                && state.dragging_axis.is_none()
                && !target.is_some_and(|t| crate::ui::branch::is_in_subtree(world, entity, t))
        });
        if should_clear {
            if let Some(state) = world.get_mut::<ScrollbarState>(entity) {
                state.hovered_axis = None;
            }
            world.invalidate_visual(entity);
        }
    }
}

fn point_in_rect(rect: Rect, x: Fixed, y: Fixed) -> bool {
    x >= rect.x && x < rect.x + rect.w && y >= rect.y && y < rect.y + rect.h
}

fn draw_cell_glyph_strip(
    paint: &mut PaintCtx<'_>,
    font: &Font,
    area: Rect,
    axis: ScrollbarAxis,
    ch: char,
    color: Color,
) -> bool {
    let horizontal = matches!(axis, ScrollbarAxis::Horizontal);
    let count = if horizontal {
        area.w.round().to_int().max(0) as usize
    } else {
        area.h.round().to_int().max(0) as usize
    };
    super::cell_helpers::draw_cell_glyph_strip(
        paint,
        font,
        Point::new(area.x, area.y),
        horizontal,
        count,
        ch,
        color,
        None,
    )
}

fn paint_axis(
    bar: &Scrollbar,
    axis: ScrollbarAxis,
    geom: ScrollbarGeometry,
    lh: Fixed,
    font: Option<&Font>,
    theme: &crate::ui::Theme,
    paint: &mut PaintCtx<'_>,
) {
    let widget_state = paint.state();
    let thumb_color = if geom.hovered || geom.dragging {
        bar.active_thumb_color.resolve_in(theme, widget_state)
    } else {
        bar.thumb_color.resolve_in(theme, widget_state)
    };
    let is_tui_cell = lh <= Fixed::ONE;

    if is_tui_cell {
        if let Some(font) = font {
            let (track_ch, thumb_ch) = match axis {
                ScrollbarAxis::Vertical => ('│', '┃'),
                ScrollbarAxis::Horizontal => ('─', '━'),
            };
            if let Some(track_token) = bar.track_color {
                let track_color = track_token.resolve_in(theme, widget_state);
                if !draw_cell_glyph_strip(paint, font, geom.track, axis, track_ch, track_color) {
                    paint.draw(&DrawCommand::Fill {
                        area: geom.track,
                        transform: paint.transform(),
                        quad: paint.quad_for(geom.track),
                        color: track_color,
                        radius: Fixed::ZERO,
                        opa: 255,
                    });
                }
            }
            if !draw_cell_glyph_strip(paint, font, geom.thumb, axis, thumb_ch, thumb_color) {
                paint.draw(&DrawCommand::Fill {
                    area: geom.thumb,
                    transform: paint.transform(),
                    quad: paint.quad_for(geom.thumb),
                    color: thumb_color,
                    radius: Fixed::ZERO,
                    opa: 255,
                });
            }
            return;
        }
    }

    let active = geom.hovered || geom.dragging;
    let two = Fixed::from_int(2);
    let track_radius = match axis {
        ScrollbarAxis::Vertical => geom.track.w / two,
        ScrollbarAxis::Horizontal => geom.track.h / two,
    };
    if let Some(track_token) = bar.track_color {
        let track_color = track_token.resolve_in(theme, widget_state);
        paint.draw(&DrawCommand::Fill {
            area: geom.track,
            transform: paint.transform(),
            quad: paint.quad_for(geom.track),
            color: track_color,
            radius: track_radius,
            opa: 75,
        });
    }
    let thumb_area = match axis {
        ScrollbarAxis::Vertical if geom.track.w >= Fixed::from_int(5) => {
            let inset_y = if geom.thumb.h >= Fixed::from_int(10) {
                Fixed::ONE
            } else {
                Fixed::ZERO
            };
            Rect {
                x: geom.thumb.x + Fixed::ONE,
                y: geom.thumb.y + inset_y,
                w: (geom.thumb.w - two).max(two),
                h: (geom.thumb.h - inset_y * two).max(two),
            }
        }
        ScrollbarAxis::Horizontal if geom.track.h >= Fixed::from_int(5) => {
            let inset_x = if geom.thumb.w >= Fixed::from_int(10) {
                Fixed::ONE
            } else {
                Fixed::ZERO
            };
            Rect {
                x: geom.thumb.x + inset_x,
                y: geom.thumb.y + Fixed::ONE,
                w: (geom.thumb.w - inset_x * two).max(two),
                h: (geom.thumb.h - two).max(two),
            }
        }
        _ => geom.thumb,
    };
    let thumb_radius = match axis {
        ScrollbarAxis::Vertical => thumb_area.w / two,
        ScrollbarAxis::Horizontal => thumb_area.h / two,
    };
    paint.draw(&DrawCommand::Fill {
        area: thumb_area,
        transform: paint.transform(),
        quad: paint.quad_for(thumb_area),
        color: thumb_color,
        radius: thumb_radius,
        opa: if active { 235 } else { 155 },
    });
}

#[crate::view(
    component = Scrollbar,
    name = "Scrollbar",
    priority = 60,
    phase = AfterChildren,
    input = (
        scrollbar_pointer_down::callback(),
        scrollbar_pointer_move::callback(),
        scrollbar_pointer_up::callback(),
        scrollbar_pointer_cancel::callback()
    )
)]
fn scrollbar_render(
    bar: component!(),
    node: entity!(),
    scrolls: query!(ScrollBounds, ScrollOffset, optional ScrollbarState),
    theme: res!(crate::ui::Theme),
    fonts: res!(optional FontManager),
    display: res!(optional DisplayInfo),
    paint: paint!(),
) {
    if bar.custom_paint || bar.visibility == ScrollbarVisibility::Hidden {
        return;
    }
    let Some((bounds, offset, state)) = scrolls.get(node) else {
        return;
    };
    let state = state.copied().unwrap_or_default();
    let pad = paint.padding_rect();
    let aspect = pixel_aspect_from(display.as_deref());

    super::cell_helpers::with_paint_font(fonts.as_deref(), paint, |paint, font, lh| {
        for axis in [ScrollbarAxis::Vertical, ScrollbarAxis::Horizontal] {
            if let Some(geom) = bar.geometry(
                axis,
                pad,
                *bounds,
                *offset,
                lh,
                aspect,
                state.interaction_for(axis),
            ) {
                paint_axis(bar, axis, geom, lh, font, &theme, paint);
            }
        }
    });
}

fn commit_scroll_offset(
    commands: &mut crate::ecs::commands::DeferredCommands<'_>,
    node: Entity,
    offset: ScrollOffset,
) {
    commands.apply(node, offset, |world, entity, offset| {
        if crate::input::event::scroll::system::set_position(world, entity, offset) {
            world.invalidate_visual(entity);
        }
        Ok(())
    });
}

fn commit_scrollbar_state(
    commands: &mut crate::ecs::commands::DeferredCommands<'_>,
    node: Entity,
    state: ScrollbarState,
) {
    commands.apply(node, state, |world, entity, state| {
        if world.get::<ScrollbarState>(entity) != Some(&state) {
            world.insert(entity, state);
            world.invalidate_visual(entity);
        }
        Ok(())
    });
}

fn offset_from_thumb_pos(
    axis: ScrollbarAxis,
    geom: ScrollbarGeometry,
    bounds: ScrollBounds,
    current: ScrollOffset,
    desired_thumb_start: Fixed,
) -> ScrollOffset {
    let (track_start, track_len, thumb_len, max_scroll) = match axis {
        ScrollbarAxis::Vertical => (geom.track.y, geom.track.h, geom.thumb.h, bounds.max_y),
        ScrollbarAxis::Horizontal => (geom.track.x, geom.track.w, geom.thumb.w, bounds.max_x),
    };
    let travel = (track_len - thumb_len).max(Fixed::ZERO);
    let target = if travel > Fixed::ZERO && max_scroll > Fixed::ZERO {
        let ratio = ((desired_thumb_start - track_start) / travel).clamp(Fixed::ZERO, Fixed::ONE);
        (ratio * max_scroll).clamp(Fixed::ZERO, max_scroll)
    } else {
        Fixed::ZERO
    };
    match axis {
        ScrollbarAxis::Vertical => ScrollOffset {
            x: current.x,
            y: target,
        },
        ScrollbarAxis::Horizontal => ScrollOffset {
            x: target,
            y: current.y,
        },
    }
}

#[crate::event]
fn scrollbar_pointer_down(
    node: entity!(),
    input: event!(PointerDown),
    bars: query!(
        Scrollbar,
        ComputedRect,
        ScrollBounds,
        ScrollOffset,
        optional ScrollbarState
    ),
    parents: query!(crate::ui::Parent),
    styles: query!(Style),
    fonts: res!(optional FontManager),
    display: res!(optional DisplayInfo),
    commands: commands!(),
) -> bool {
    if input.button != PointerButton::Primary {
        return false;
    }
    let Some((bar, rect, bounds, offset, state)) = bars.get(node) else {
        return false;
    };
    if bar.visibility == ScrollbarVisibility::Hidden {
        return false;
    }
    let parent_of = |e| parents.get(e).map(|p| p.0);
    let style_of = |e| styles.get(e);
    let style = style_of(node);
    let bw = style.map_or(Fixed::ZERO, Style::border_inset);
    let local_pad = Rect::new(Fixed::ZERO, Fixed::ZERO, rect.0.w, rect.0.h).inset_uniform(bw);
    let lh = super::cell_helpers::resolve_inherited_event_line_height(
        node,
        &parent_of,
        &style_of,
        fonts.as_deref(),
    );
    let aspect = pixel_aspect_from(display.as_deref());
    let state = state.copied().unwrap_or_default();

    for axis in [ScrollbarAxis::Vertical, ScrollbarAxis::Horizontal] {
        let Some(geom) = bar.geometry(
            axis,
            local_pad,
            *bounds,
            *offset,
            lh,
            aspect,
            state.interaction_for(axis),
        ) else {
            continue;
        };
        if !point_in_rect(geom.track, input.local_x, input.local_y) {
            continue;
        }
        let (pointer_pos, thumb_start, thumb_len) = match axis {
            ScrollbarAxis::Vertical => (input.local_y, geom.thumb.y, geom.thumb.h),
            ScrollbarAxis::Horizontal => (input.local_x, geom.thumb.x, geom.thumb.w),
        };
        let grab_offset = if point_in_rect(geom.thumb, input.local_x, input.local_y) {
            pointer_pos - thumb_start
        } else {
            let half = thumb_len / Fixed::from_int(2);
            let next = offset_from_thumb_pos(axis, geom, *bounds, *offset, pointer_pos - half);
            commit_scroll_offset(&mut commands, node, next);
            half
        };
        commit_scrollbar_state(
            &mut commands,
            node,
            ScrollbarState {
                hovered_axis: Some(axis),
                dragging_axis: Some(axis),
                grab_offset,
            },
        );
        return true;
    }
    false
}

#[crate::event]
fn scrollbar_pointer_move(
    node: entity!(),
    input: event!(PointerMove),
    bars: query!(
        Scrollbar,
        ComputedRect,
        ScrollBounds,
        ScrollOffset,
        optional ScrollbarState
    ),
    parents: query!(crate::ui::Parent),
    styles: query!(Style),
    fonts: res!(optional FontManager),
    display: res!(optional DisplayInfo),
    commands: commands!(),
) -> bool {
    let Some((bar, rect, bounds, offset, state)) = bars.get(node) else {
        return false;
    };
    if bar.visibility == ScrollbarVisibility::Hidden {
        return false;
    }
    let parent_of = |e| parents.get(e).map(|p| p.0);
    let style_of = |e| styles.get(e);
    let style = style_of(node);
    let bw = style.map_or(Fixed::ZERO, Style::border_inset);
    let local_pad = Rect::new(Fixed::ZERO, Fixed::ZERO, rect.0.w, rect.0.h).inset_uniform(bw);
    let lh = super::cell_helpers::resolve_inherited_event_line_height(
        node,
        &parent_of,
        &style_of,
        fonts.as_deref(),
    );
    let aspect = pixel_aspect_from(display.as_deref());
    let prev = state.copied().unwrap_or_default();

    if let Some(axis) = prev.dragging_axis {
        if let Some(geom) = bar.geometry(
            axis,
            local_pad,
            *bounds,
            *offset,
            lh,
            aspect,
            prev.interaction_for(axis),
        ) {
            let pointer_pos = match axis {
                ScrollbarAxis::Vertical => input.local_y,
                ScrollbarAxis::Horizontal => input.local_x,
            };
            let next =
                offset_from_thumb_pos(axis, geom, *bounds, *offset, pointer_pos - prev.grab_offset);
            commit_scroll_offset(&mut commands, node, next);
        }
        return true;
    }

    let mut hovered_axis = None;
    for axis in [ScrollbarAxis::Vertical, ScrollbarAxis::Horizontal] {
        if let Some(geom) = bar.geometry(
            axis,
            local_pad,
            *bounds,
            *offset,
            lh,
            aspect,
            prev.interaction_for(axis),
        ) {
            if point_in_rect(geom.track, input.local_x, input.local_y) {
                hovered_axis = Some(axis);
                break;
            }
        }
    }
    if hovered_axis != prev.hovered_axis {
        commit_scrollbar_state(
            &mut commands,
            node,
            ScrollbarState {
                hovered_axis,
                dragging_axis: None,
                grab_offset: Fixed::ZERO,
            },
        );
    }
    false
}

#[crate::event]
fn scrollbar_pointer_up(
    node: entity!(),
    input: event!(PointerUp),
    bars: query!(
        Scrollbar,
        ComputedRect,
        ScrollBounds,
        ScrollOffset,
        optional ScrollbarState
    ),
    parents: query!(crate::ui::Parent),
    styles: query!(Style),
    fonts: res!(optional FontManager),
    display: res!(optional DisplayInfo),
    commands: commands!(),
) -> bool {
    let Some((bar, rect, bounds, offset, state)) = bars.get(node) else {
        return false;
    };
    let Some(prev) = state.copied() else {
        return false;
    };
    if prev.dragging_axis.is_none() {
        return false;
    }
    let parent_of = |e| parents.get(e).map(|p| p.0);
    let style_of = |e| styles.get(e);
    let style = style_of(node);
    let bw = style.map_or(Fixed::ZERO, Style::border_inset);
    let local_pad = Rect::new(Fixed::ZERO, Fixed::ZERO, rect.0.w, rect.0.h).inset_uniform(bw);
    let lh = super::cell_helpers::resolve_inherited_event_line_height(
        node,
        &parent_of,
        &style_of,
        fonts.as_deref(),
    );
    let aspect = pixel_aspect_from(display.as_deref());
    let mut hovered_axis = None;
    for axis in [ScrollbarAxis::Vertical, ScrollbarAxis::Horizontal] {
        if let Some(geom) = bar.geometry(
            axis,
            local_pad,
            *bounds,
            *offset,
            lh,
            aspect,
            ScrollbarInteraction::default(),
        ) {
            if point_in_rect(geom.track, input.local_x, input.local_y) {
                hovered_axis = Some(axis);
                break;
            }
        }
    }
    commit_scrollbar_state(
        &mut commands,
        node,
        ScrollbarState {
            hovered_axis,
            dragging_axis: None,
            grab_offset: Fixed::ZERO,
        },
    );
    true
}

#[crate::event]
fn scrollbar_pointer_cancel(
    node: entity!(),
    _input: event!(PointerCancel),
    states: query!(ScrollbarState),
    commands: commands!(),
) -> bool {
    let Some(prev) = states.get(node).copied() else {
        return false;
    };
    if prev.dragging_axis.is_none() && prev.hovered_axis.is_none() {
        return false;
    }
    commit_scrollbar_state(&mut commands, node, ScrollbarState::default());
    prev.dragging_axis.is_some()
}

pub(crate) use scrollbar_render::declaration as view_declaration;
pub fn view() -> crate::ui::View {
    scrollbar_render::view()
        .with_setup(install_runtime)
        .with_font_metric_layout()
        .with_component_layout_invalidation()
}
