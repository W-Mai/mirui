//! Zero-steady-state-allocation hover tooltip system.
//!
//! Attach [`Tooltip`] to any widget (`View (...) [Tooltip::new("Save file")]`).
//! A single global [`TooltipState`] resource tracks the active hovered target and
//! delay timer (`default 450 ms`), and manages **one** shared overlay entity on
//! [`AppLayer::Top`](crate::ui::AppLayer::Top) anchored via [`Popover`](super::Popover)
//! (`DismissPolicy::Manual`), hiding immediately on hover leave or pointer press.

use alloc::borrow::Cow;

use crate::ecs::{Entity, MonoClock, World};
use crate::input::event::PointerCursor;
use crate::input::event::hit_test;
use crate::render::command::DrawCommand;
use crate::render::font::FontManager;
use crate::types::{Fixed, Point};
use crate::ui::layout::{LayoutStyle, Position};
use crate::ui::theme::{ColorToken, Theme, ThemedColor};
use crate::ui::widgets::popover::{AnchorTarget, DismissPolicy, Placement, Popover};
use crate::ui::{Children, FontSize, Hidden, IgnoreHitTest, Parent, Style, UserState};

/// Default hover delay in milliseconds before showing a [`Tooltip`].
pub const DEFAULT_TOOLTIP_DELAY_MS: u32 = 450;

/// Hover tooltip component attachable to any widget.
///
/// Uses [`Cow<'static, str>`] so static tooltip copy performs zero heap allocations.
#[crate::component]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tooltip {
    #[property]
    pub text: Cow<'static, str>,
    #[property]
    pub placement: Placement,
    #[property]
    pub delay_ms: u32,
    #[property]
    pub offset: Fixed,
    pub bg_color: ThemedColor,
    pub border_color: ThemedColor,
    pub text_color: ThemedColor,
}

impl Default for Tooltip {
    fn default() -> Self {
        Self::const_new("")
    }
}

impl Tooltip {
    /// Compile-time constructor for static zero-allocation tooltips.
    pub const fn const_new(text: &'static str) -> Self {
        Self {
            text: Cow::Borrowed(text),
            placement: Placement::TopCenter,
            delay_ms: DEFAULT_TOOLTIP_DELAY_MS,
            offset: Fixed::from_int(6),
            bg_color: ThemedColor::Token(ColorToken::SurfaceVariant),
            border_color: ThemedColor::Token(ColorToken::Outline),
            text_color: ThemedColor::Token(ColorToken::OnSurface),
        }
    }

    /// Construct a tooltip from any static or owned string.
    pub fn new(text: impl Into<Cow<'static, str>>) -> Self {
        Self {
            text: text.into(),
            ..Self::const_new("")
        }
    }

    pub const fn with_placement(mut self, placement: Placement) -> Self {
        self.placement = placement;
        self
    }

    pub const fn with_delay_ms(mut self, delay_ms: u32) -> Self {
        self.delay_ms = delay_ms;
        self
    }

    pub fn with_offset(mut self, offset: impl Into<Fixed>) -> Self {
        self.offset = offset.into();
        self
    }

    pub fn with_bg_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.bg_color = color.into();
        self
    }

    pub fn with_border_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.border_color = color.into();
        self
    }

    pub fn with_text_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.text_color = color.into();
        self
    }
}

/// Global singleton World resource tracking hover delay and the single shared
/// [`AppLayer::Top`](crate::ui::AppLayer::Top) tooltip overlay entity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TooltipState {
    hovered_target: Option<Entity>,
    hover_started_ms: u32,
    showing_for: Option<Entity>,
    overlay: Option<Entity>,
    last_pointer_seq: u32,
    last_pointer_down: bool,
    last_pointer_present: bool,
    last_cursor_x: Fixed,
    last_cursor_y: Fixed,
    last_geometry_rev: u64,
    showing_tooltip_rev: u64,
    pointer_initialized: bool,
}

impl TooltipState {
    /// Currently hovered tooltip owner entity (may still be waiting for delay).
    #[inline]
    pub const fn hovered_target(&self) -> Option<Entity> {
        self.hovered_target
    }

    /// Entity whose tooltip is currently displayed on the shared overlay.
    #[inline]
    pub const fn showing_for(&self) -> Option<Entity> {
        self.showing_for
    }

    /// `true` while the shared tooltip overlay is visible.
    #[inline]
    pub const fn is_visible(&self) -> bool {
        self.showing_for.is_some()
    }

    /// Entity ID of the single shared overlay node, once lazily created.
    #[inline]
    pub const fn overlay_entity(&self) -> Option<Entity> {
        self.overlay
    }

    /// Explicitly record a hover enter/leave transition.
    pub fn notify_hover(&mut self, target: Entity, hovered: bool, now_ms: u32) {
        if hovered {
            if self.hovered_target != Some(target) {
                self.hovered_target = Some(target);
                self.hover_started_ms = now_ms;
                self.showing_for = None;
            }
        } else if self.hovered_target == Some(target) {
            self.hovered_target = None;
            self.showing_for = None;
        }
    }

    /// Immediately cancel any pending or active tooltip (e.g. on pointer press).
    pub fn notify_pointer_press(&mut self) {
        self.hovered_target = None;
        self.showing_for = None;
    }

    /// Check whether `delay_ms` has elapsed since hover began (wrap-safe modular arithmetic).
    #[inline]
    pub const fn delay_elapsed(&self, now_ms: u32, delay_ms: u32) -> bool {
        self.hovered_target.is_some() && now_ms.wrapping_sub(self.hover_started_ms) >= delay_ms
    }
}

/// Marker component placed on the single shared overlay entity on `AppLayer::Top`.
#[crate::component]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct TooltipOverlay;

fn find_tooltip_ancestor(world: &World, mut entity: Entity) -> Option<Entity> {
    let mut hops = 0u16;
    while hops < 512 {
        hops += 1;
        if !world.is_alive(entity) || world.has::<Hidden>(entity) {
            return None;
        }
        if matches!(world.get::<UserState>(entity), Some(UserState::Disabled)) {
            return None;
        }
        if world
            .get::<Tooltip>(entity)
            .is_some_and(|tt| !tt.text.is_empty())
        {
            return Some(entity);
        }
        let Some(parent) = world.get::<Parent>(entity).map(|p| p.0) else {
            break;
        };
        entity = parent;
    }
    None
}

fn ensure_shared_overlay(
    world: &mut World,
    target: Entity,
    placement: Placement,
    offset: Fixed,
) -> Entity {
    let existing = world
        .resource::<TooltipState>()
        .and_then(|st| st.overlay)
        .filter(|&e| world.is_alive(e));

    let overlay = match existing {
        Some(entity) => entity,
        None => {
            let entity = crate::ui::builder::WidgetBuilder::new(world)
                .layout(LayoutStyle {
                    position: Position::Absolute,
                    ..Default::default()
                })
                .id();
            crate::ui::view::insert_component(world, entity, TooltipOverlay);
            crate::ui::view::insert_component(
                world,
                entity,
                Popover::at_entity(target)
                    .with_placement(placement)
                    .with_offset(offset)
                    .with_flip(true)
                    .with_clamp(true)
                    .with_dismiss(DismissPolicy::Manual),
            );
            world.insert(entity, IgnoreHitTest);
            world.insert(entity, Hidden);

            if let Some(top) = super::cell_helpers::ensure_top_layer(world) {
                world.insert(entity, Parent(top));
                if let Some(children) = world.get_mut::<Children>(top) {
                    children.0.push(entity);
                } else {
                    world.insert(top, Children(alloc::vec![entity]));
                }
                world.invalidate(top);
            }
            if let Some(snapshot) = world.resource_mut::<crate::ui::render_system::LayoutSnapshot>()
            {
                snapshot.invalidate();
            }
            crate::ui::attach_handlers_for(world, entity);
            if let Some(st) = world.resource_mut::<TooltipState>() {
                st.overlay = Some(entity);
            }
            entity
        }
    };

    if let Some(pop) = world.get_mut::<Popover>(overlay) {
        pop.anchor = AnchorTarget::Entity(target);
        pop.placement = placement;
        pop.offset = offset;
        pop.dismiss = DismissPolicy::Manual;
    }
    let _ = super::cell_helpers::sync_overlay_typography(world, target, overlay);
    overlay
}

/// Remaining hover-delay time in nanoseconds before a pending [`Tooltip`] should
/// open, or `None` when no tooltip is currently counting down.
///
/// Used by [`crate::app::App::idle_wait_ns`] and event-driven desktop hosts
/// (`SoftbufferHost`, `WgpuHost`) so stationary hovers wake from `ControlFlow::Wait`
/// cleanly on time without polling when idle.
pub(crate) fn pending_delay_wait_ns(world: &World) -> Option<u64> {
    let st = world.resource::<TooltipState>()?;
    let target = st.hovered_target?;
    if st.showing_for == Some(target) {
        return None;
    }
    if let Some(cursor) = world.resource::<PointerCursor>()
        && (!cursor.present || !cursor.hover_capable || cursor.down)
    {
        return None;
    }
    if !world.is_alive(target)
        || crate::ui::branch::is_hidden_in_tree(world, target)
        || matches!(world.get::<UserState>(target), Some(UserState::Disabled))
    {
        return None;
    }
    let tooltip = world.get::<Tooltip>(target)?;
    if tooltip.text.is_empty() {
        return None;
    }
    let now_ms = world.resource::<MonoClock>().map_or(0, MonoClock::now_ms);
    let elapsed_ms = now_ms.wrapping_sub(st.hover_started_ms);
    let remaining_ms = tooltip.delay_ms.saturating_sub(elapsed_ms);
    Some(u64::from(remaining_ms).saturating_mul(1_000_000))
}

fn hide_overlay(world: &mut World) {
    let overlay = world
        .resource::<TooltipState>()
        .and_then(|st| st.overlay)
        .filter(|&e| world.is_alive(e));
    if let Some(overlay) = overlay {
        super::cell_helpers::set_entity_hidden(world, overlay, true);
    }
}

/// Synchronize [`TooltipState`] and the single shared overlay entity for the current frame.
///
/// Zero steady-state heap allocations: once the single shared overlay entity is created on
/// `AppLayer::Top`, switching between hovered tooltips mutates only its `Popover` anchor and
/// toggles `Hidden`.
pub(crate) fn step_tooltips(world: &mut World) {
    if !world
        .storage::<Tooltip>()
        .is_some_and(|storage| !storage.is_empty())
    {
        return;
    }
    if world.resource::<TooltipState>().is_none() {
        world.insert_resource(TooltipState::default());
    }

    let now_ms = world.resource::<MonoClock>().map_or(0, MonoClock::now_ms);
    let cursor = world.resource::<PointerCursor>().copied();
    let geom_rev = hit_test::geometry_revision(world);

    if let Some(cursor) = cursor {
        let prev = *world.resource::<TooltipState>().unwrap();
        let cursor_changed = !prev.pointer_initialized
            || prev.last_pointer_seq != cursor.event_seq
            || prev.last_pointer_down != cursor.down
            || prev.last_pointer_present != cursor.present
            || prev.last_cursor_x != cursor.x
            || prev.last_cursor_y != cursor.y
            || prev.last_geometry_rev != geom_rev;

        if cursor_changed {
            if !cursor.present || !cursor.hover_capable || cursor.down {
                let st = world.resource_mut::<TooltipState>().unwrap();
                st.pointer_initialized = true;
                st.last_pointer_seq = cursor.event_seq;
                st.last_pointer_down = cursor.down;
                st.last_pointer_present = cursor.present;
                st.last_cursor_x = cursor.x;
                st.last_cursor_y = cursor.y;
                st.last_geometry_rev = geom_rev;
                st.hovered_target = None;
                st.showing_for = None;
            } else {
                let root_ready = crate::ui::layers::AppLayers::render_root_in(world)
                    .filter(|&r| world.has::<crate::ui::ComputedRect>(r));
                if let Some(root) = root_ready {
                    let vp = super::cell_helpers::viewport_rect(world);
                    let w = vp.w.to_int().clamp(0, i32::from(u16::MAX)) as u16;
                    let h = vp.h.to_int().clamp(0, i32::from(u16::MAX)) as u16;
                    let next_target = hit_test::hit_test(world, root, cursor.x, cursor.y, w, h)
                        .and_then(|hit| find_tooltip_ancestor(world, hit));

                    let st = world.resource_mut::<TooltipState>().unwrap();
                    st.pointer_initialized = true;
                    st.last_pointer_seq = cursor.event_seq;
                    st.last_pointer_down = cursor.down;
                    st.last_pointer_present = cursor.present;
                    st.last_cursor_x = cursor.x;
                    st.last_cursor_y = cursor.y;
                    st.last_geometry_rev = geom_rev;

                    if next_target.is_none() {
                        st.hovered_target = None;
                        st.showing_for = None;
                    } else if st.hovered_target != next_target {
                        st.hovered_target = next_target;
                        st.hover_started_ms = now_ms;
                        st.showing_for = None;
                    }
                }
            }
        }
    }

    let hovered = world
        .resource::<TooltipState>()
        .and_then(|st| st.hovered_target);
    let Some(target) = hovered else {
        if let Some(st) = world.resource_mut::<TooltipState>() {
            st.showing_for = None;
        }
        hide_overlay(world);
        return;
    };

    let valid_target = world.is_alive(target)
        && !crate::ui::branch::is_hidden_in_tree(world, target)
        && !matches!(world.get::<UserState>(target), Some(UserState::Disabled));
    if !valid_target {
        if let Some(st) = world.resource_mut::<TooltipState>() {
            st.hovered_target = None;
            st.showing_for = None;
        }
        hide_overlay(world);
        return;
    }

    let Some(tooltip_meta) = world
        .get::<Tooltip>(target)
        .map(|t| (t.delay_ms, t.text.is_empty()))
    else {
        if let Some(st) = world.resource_mut::<TooltipState>() {
            st.hovered_target = None;
            st.showing_for = None;
        }
        hide_overlay(world);
        return;
    };
    if tooltip_meta.1 {
        hide_overlay(world);
        return;
    }

    let (ready, already_showing) = {
        let st = world.resource::<TooltipState>().unwrap();
        (
            st.delay_elapsed(now_ms, tooltip_meta.0),
            st.showing_for == Some(target),
        )
    };

    if ready {
        let tooltip_rev = world.component_revision::<Tooltip>();
        if !already_showing {
            let Some((placement, offset)) = world
                .get::<Tooltip>(target)
                .map(|t| (t.placement, t.offset))
            else {
                hide_overlay(world);
                return;
            };
            let overlay = ensure_shared_overlay(world, target, placement, offset);
            if let Some(st) = world.resource_mut::<TooltipState>() {
                st.showing_for = Some(target);
                st.showing_tooltip_rev = tooltip_rev;
            }
            super::cell_helpers::set_entity_hidden(world, overlay, false);
            world.invalidate(overlay);
        } else {
            let rev_changed = world
                .resource::<TooltipState>()
                .is_some_and(|st| st.showing_tooltip_rev != tooltip_rev);
            if rev_changed {
                let Some((placement, offset)) = world
                    .get::<Tooltip>(target)
                    .map(|t| (t.placement, t.offset))
                else {
                    hide_overlay(world);
                    return;
                };
                let overlay = ensure_shared_overlay(world, target, placement, offset);
                if let Some(st) = world.resource_mut::<TooltipState>() {
                    st.showing_tooltip_rev = tooltip_rev;
                }
                world.invalidate(overlay);
            }
        }
    } else {
        hide_overlay(world);
    }
}

pub(crate) fn tooltip_tick_system(world: &mut World) -> Result<(), crate::ecs::CommandError> {
    step_tooltips(world);
    Ok(())
}

crate::ecs::system::framework_system!(pub(crate) tooltip_tick_system, PreRender, expect = [Tooltip]);

#[crate::event]
fn tooltip_attach(entity: entity!(), tooltips: query!(Tooltip), commands: commands!()) {
    if tooltips.get(entity).is_none() {
        return;
    }
    commands.apply(entity, (), |world, _entity, ()| {
        if world.resource::<TooltipState>().is_none() {
            world.insert_resource(TooltipState::default());
        }
        Ok(())
    });
}

#[crate::view(
    component = Tooltip,
    name = "Tooltip",
    invalidation = Visual,
    attach = tooltip_attach::callback(),
    systems = [tooltip_tick_system::system()]
)]
fn tooltip_host_view() {}

fn apply_overlay_intrinsic(
    world: &World,
    entity: Entity,
    style: &Style,
    _layout: &LayoutStyle,
    node: &mut crate::ui::layout::SnapshotNode,
) {
    if !world.has::<TooltipOverlay>(entity) {
        return;
    }
    let Some(target) = world
        .resource::<TooltipState>()
        .and_then(TooltipState::showing_for)
    else {
        return;
    };
    let Some(tooltip) = world.get::<Tooltip>(target) else {
        return;
    };
    let default_style = Style::default();
    let target_style = world.get::<Style>(target).unwrap_or(&default_style);
    let lh = crate::ui::render_system::resolve_inherited_line_height(world, target, target_style);
    let is_tui = lh <= Fixed::ONE;
    let pad_x = if is_tui {
        Fixed::ONE
    } else {
        Fixed::from_int(8)
    };
    let pad_y = if is_tui {
        Fixed::ZERO
    } else {
        Fixed::from_int(4)
    };
    let inherited_size = super::cell_helpers::resolve_inherited_font_size(world, target);
    let effective_size = if inherited_size != FontSize::Inherit {
        inherited_size
    } else {
        style.font_size
    };
    let font_size = match effective_size {
        FontSize::Pixels(px) => Some(px.max(1)),
        FontSize::Inherit | FontSize::Native => None,
    };
    let font_stack = super::cell_helpers::resolve_inherited_font_stack(world, target)
        .or(style.font_stack.as_ref());
    let text_w = super::cell_helpers::measure_inline_text(
        world.resource::<FontManager>(),
        font_stack,
        font_size,
        tooltip.text.as_ref(),
        is_tui,
    );
    let bw2 = style.border_inset() * Fixed::from_int(2);
    let w = (text_w + pad_x * Fixed::from_int(2)).max(Fixed::from_int(24)) + bw2;
    let h = (lh + pad_y * Fixed::from_int(2)).max(lh) + bw2;
    node.set_intrinsic_size(w, h);
}

#[crate::view(
    component = TooltipOverlay,
    name = "TooltipOverlay",
    priority = 80
)]
fn tooltip_overlay_render(
    node: entity!(),
    overlays: query!(TooltipOverlay),
    tooltips: query!(Tooltip),
    state: res!(optional TooltipState),
    fonts: res!(optional FontManager),
    theme: res!(Theme),
    paint: paint!(),
) {
    if overlays.get(node).is_none() {
        return;
    }
    let Some(target) = state.as_deref().and_then(TooltipState::showing_for) else {
        return;
    };
    let Some(tooltip) = tooltips.get(target) else {
        return;
    };
    let rect = paint.rect();
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return;
    }
    let wstate = paint.state();
    let radius = Fixed::from_int(4);
    paint.draw(&DrawCommand::Fill {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad(),
        color: tooltip.bg_color.resolve_in(&theme, wstate),
        radius,
        opa: 255,
    });
    paint.draw(&DrawCommand::Border {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad(),
        color: tooltip.border_color.resolve_in(&theme, wstate),
        width: Fixed::ONE,
        radius,
        opa: 255,
    });
    paint.set_background_handled(true);

    let Some(clip) = paint.clip().intersect(&rect) else {
        return;
    };
    let fg = tooltip.text_color.resolve_in(&theme, wstate);
    let lh = super::cell_helpers::paint_line_height(fonts.as_deref(), paint);
    let is_tui = lh <= Fixed::ONE;
    let pad_x = if is_tui {
        Fixed::ONE
    } else {
        Fixed::from_int(8)
    };
    let ty = rect.y + ((rect.h - lh) / Fixed::from_int(2)).max(Fixed::ZERO);
    super::cell_helpers::draw_inline_text(
        paint,
        fonts.as_deref(),
        tooltip.text.as_ref(),
        Point::new(rect.x + pad_x, ty),
        fg,
        clip,
        is_tui,
    );
}

pub(crate) use tooltip_host_view::declaration as view_declaration;
pub(crate) use tooltip_overlay_render::declaration as overlay_view_declaration;

pub fn view() -> crate::ui::View {
    tooltip_host_view::view()
}

pub(crate) fn overlay_view() -> crate::ui::View {
    tooltip_overlay_render::view().with_leaf_intrinsic(apply_overlay_intrinsic, true)
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/tooltip.rs"]
mod tests;
