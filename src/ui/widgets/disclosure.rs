//! Expandable / collapsible disclosure section with a clickable header,
//! spring-animated rotating chevron [`Icon`](super::Icon) driven by
//! [`PropertyAnimationPool`], and recursive-nesting-safe child visibility toggling.

use alloc::borrow::Cow;

use crate::anim::{PropertyAnimationPool, Transition};
use crate::ecs::{Entity, World};
use crate::input::event::focus::Focusable;
use crate::input::event::gesture::Tap;
use crate::input::event::input::{KEY_LEFT, KEY_RETURN, KEY_RIGHT, Key, PhysicalKey};
use crate::render::command::DrawCommand;
use crate::render::font::FontManager;
use crate::types::{Dimension, Fixed, Point, Rect, Transform};
use crate::ui::icons::{ICON_CHEVRON_RIGHT, IconAsset};
use crate::ui::layout::{FlexDirection, LayoutStyle};
use crate::ui::property::PropertyChange;
use crate::ui::theme::{ColorToken, Theme, ThemedColor};
use crate::ui::{Children, ComputedRect, HitTarget, InteractionFeedback, Parent};

crate::input::event::contract::widget_events! {
    Disclosure;
    Toggled as "DisclosureToggled" { open: bool },
}

/// Expandable container section whose header toggles direct child visibility
/// while smoothly rotating its chevron through `mirui`'s animation system.
///
/// Safe for arbitrary recursive nesting: toggling a section only affects its own
/// direct children, preserving independent open/closed states of nested
/// [`Disclosure`] descendants.
#[crate::component]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Disclosure {
    #[property(layout)]
    pub title: Cow<'static, str>,
    #[property(layout)]
    pub open: bool,
    #[property(layout)]
    pub header_height: Fixed,
    #[property(layout)]
    pub indent: Fixed,
    #[property]
    pub chevron_size: Fixed,
    #[property]
    pub header_bg: ThemedColor,
    #[property]
    pub header_text: ThemedColor,
    #[property]
    pub chevron_color: ThemedColor,
    pub border_color: ThemedColor,
}

impl Default for Disclosure {
    fn default() -> Self {
        Self::const_new("")
    }
}

impl Disclosure {
    /// Compile-time constructor for static zero-allocation section headers.
    pub const fn const_new(title: &'static str) -> Self {
        Self {
            title: Cow::Borrowed(title),
            open: false,
            header_height: Fixed::from_int(28),
            indent: Fixed::from_int(14),
            chevron_size: Fixed::from_int(12),
            header_bg: ThemedColor::Token(ColorToken::SurfaceVariant),
            header_text: ThemedColor::Token(ColorToken::OnSurface),
            chevron_color: ThemedColor::Token(ColorToken::OnSurfaceVariant),
            border_color: ThemedColor::Token(ColorToken::Outline),
        }
    }

    pub fn new(title: impl Into<Cow<'static, str>>) -> Self {
        Self {
            title: title.into(),
            ..Self::const_new("")
        }
    }

    pub const fn with_open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    pub fn with_header_height(mut self, height: impl Into<Fixed>) -> Self {
        self.header_height = height.into().max(Fixed::ONE);
        self
    }

    pub fn with_indent(mut self, indent: impl Into<Fixed>) -> Self {
        self.indent = indent.into().max(Fixed::ZERO);
        self
    }

    pub fn with_chevron_size(mut self, size: impl Into<Fixed>) -> Self {
        self.chevron_size = size.into().max(Fixed::ONE);
        self
    }

    pub fn with_header_bg(mut self, color: impl Into<ThemedColor>) -> Self {
        self.header_bg = color.into();
        self
    }

    pub fn with_header_text(mut self, color: impl Into<ThemedColor>) -> Self {
        self.header_text = color.into();
        self
    }

    pub fn with_chevron_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.chevron_color = color.into();
        self
    }

    pub fn build(title: impl Into<Cow<'static, str>>) -> DisclosureBuilder {
        DisclosureBuilder {
            disclosure: Disclosure::new(title),
            style: (),
            properties: (),
            bindings: (),
        }
    }
}

pub struct DisclosureBuilder<P = (), B = (), S = ()> {
    disclosure: Disclosure,
    style: S,
    properties: P,
    bindings: B,
}

impl<P, B, S> DisclosureBuilder<P, B, S> {
    pub fn open(mut self, open: bool) -> Self {
        self.disclosure.open = open;
        self
    }

    pub fn header_height(mut self, height: impl Into<Fixed>) -> Self {
        self.disclosure = self.disclosure.with_header_height(height);
        self
    }

    pub fn indent(mut self, indent: impl Into<Fixed>) -> Self {
        self.disclosure = self.disclosure.with_indent(indent);
        self
    }

    pub fn header_bg(mut self, color: impl Into<ThemedColor>) -> Self {
        self.disclosure.header_bg = color.into();
        self
    }

    pub fn header_text(mut self, color: impl Into<ThemedColor>) -> Self {
        self.disclosure.header_text = color.into();
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(DisclosureBuilder, Disclosure, data(disclosure));

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for DisclosureBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> ((S, P), B) {
        PropertyAnimationPool::install_field_driver(world);
        crate::ui::view::insert_component(world, entity, self.disclosure);
        ((self.style, self.properties), self.bindings)
    }
}

/// Animated chevron rotation state driven by [`PropertyAnimationPool::animate_field`].
#[crate::component]
pub(crate) struct DisclosurePresentation {
    pub(crate) open: bool,
    pub(crate) chevron_deg: Fixed,
}

#[inline]
fn target_chevron_deg(open: bool) -> Fixed {
    if open {
        Fixed::from_int(90)
    } else {
        Fixed::ZERO
    }
}

fn sync_direct_children_visibility(world: &mut World, entity: Entity, open: bool) -> bool {
    let child_count = world
        .get::<Children>(entity)
        .map_or(0, |children| children.0.len());
    let mut changed = false;
    for i in 0..child_count {
        let Some(child) = world
            .get::<Children>(entity)
            .and_then(|children| children.0.get(i).copied())
        else {
            break;
        };
        if !world.is_alive(child) {
            continue;
        }
        if super::cell_helpers::set_entity_hidden(world, child, !open) {
            changed = true;
        }
    }
    if changed {
        world.invalidate(entity);
    }
    changed
}

fn sync_chevron_presentation(
    world: &mut World,
    entity: Entity,
    prev_open: Option<bool>,
    open_now: bool,
) {
    let target = target_chevron_deg(open_now);
    let laid_out = world.has::<ComputedRect>(entity);
    let prev = world
        .get::<DisclosurePresentation>(entity)
        .map(|p| p.open)
        .or(prev_open);
    if prev == Some(open_now) && world.has::<DisclosurePresentation>(entity) {
        return;
    }
    let initial = match prev {
        Some(old_open) if laid_out && old_open != open_now => target_chevron_deg(old_open),
        _ => target,
    };
    if let Some(p) = world.get_mut::<DisclosurePresentation>(entity) {
        p.open = open_now;
    } else {
        world.insert(
            entity,
            DisclosurePresentation {
                open: open_now,
                chevron_deg: initial,
            },
        );
    }
    let transition = if laid_out && prev.is_some_and(|old_open| old_open != open_now) {
        Transition::spring(200, Fixed::ZERO)
    } else {
        Transition::immediate()
    };
    PropertyAnimationPool::animate_field::<DisclosurePresentation, Fixed>(
        world,
        entity,
        0,
        (|p| &p.chevron_deg, |p| &mut p.chevron_deg),
        target,
        transition,
        PropertyChange::Visual,
    );
}

pub(crate) fn set_disclosure_open(
    world: &mut World,
    entity: Entity,
    open_now: bool,
) -> Option<PropertyChange> {
    let old_open = world.get::<Disclosure>(entity)?.open;
    if old_open == open_now {
        let vis_changed = sync_direct_children_visibility(world, entity, open_now);
        return Some(if vis_changed {
            PropertyChange::Layout
        } else {
            PropertyChange::Unchanged
        });
    }
    if let Some(d) = world.get_mut::<Disclosure>(entity) {
        d.open = open_now;
    }
    sync_chevron_presentation(world, entity, Some(old_open), open_now);
    sync_direct_children_visibility(world, entity, open_now);
    world.invalidate(entity);
    Some(PropertyChange::Layout)
}

fn layout_style(world: &World, entity: Entity, layout: &mut LayoutStyle) {
    let Some(d) = world.get::<Disclosure>(entity) else {
        return;
    };
    layout.direction = FlexDirection::Column;
    if layout.width == Dimension::Auto && layout.grow == Fixed::ZERO {
        layout.width = Dimension::FULL;
    }
    if layout.min_height == Dimension::Auto {
        layout.min_height = Dimension::Px(d.header_height);
    }
    let min_top = d.header_height;
    match layout.padding.top {
        Dimension::Px(px) if px >= min_top => {}
        _ => layout.padding.top = Dimension::Px(min_top),
    }
    if d.open {
        match layout.padding.left {
            Dimension::Px(px) if px >= d.indent => {}
            _ => layout.padding.left = Dimension::Px(d.indent),
        }
    }
}

#[crate::event]
fn disclosure_attach(entity: entity!(), sections: query!(Disclosure), commands: commands!()) {
    let Some(section) = sections.get(entity) else {
        return;
    };
    let open = section.open;
    commands.apply(entity, open, |world, entity, open| {
        world.insert(entity, HitTarget);
        world.insert(entity, InteractionFeedback);
        world.insert(entity, Focusable);
        PropertyAnimationPool::install_field_driver(world);
        if !world.has::<DisclosurePresentation>(entity) {
            world.insert(
                entity,
                DisclosurePresentation {
                    open,
                    chevron_deg: target_chevron_deg(open),
                },
            );
        }
        sync_direct_children_visibility(world, entity, open);
        Ok(())
    });
}

#[crate::event]
fn disclosure_tap(
    node: entity!(),
    input: event!(Tap),
    rows: query!(Disclosure, ComputedRect),
    parents: query!(Parent),
    scrolls: query!(crate::input::event::scroll::ScrollOffset),
    commands: commands!(),
) -> bool {
    let Some((section, rect)) = rows.get(node) else {
        return false;
    };
    let (_, local_y) = super::cell_helpers::tap_local_point(
        node,
        rect.0,
        input.x,
        input.y,
        &|e| parents.get(e).map(|p| p.0),
        &|e| scrolls.get(e).copied(),
    );
    if local_y < Fixed::ZERO || local_y > section.header_height {
        return false;
    }
    let next = !section.open;
    commands.apply(node, next, |world, entity, open_now| {
        if set_disclosure_open(world, entity, open_now).is_some() {
            let _ =
                crate::input::event::emission::submit(world, entity, Toggled { open: open_now });
        }
        Ok(())
    });
    true
}

#[crate::event]
fn disclosure_key(
    node: entity!(),
    event: event!(Key),
    sections: query!(Disclosure),
    commands: commands!(),
) -> bool {
    let Some(section) = sections.get(node) else {
        return false;
    };
    let mods = event.modifiers.unwrap_or_default();
    if mods.control || mods.alt || mods.meta {
        return false;
    }
    let next = match (event.physical, event.code) {
        (Some(PhysicalKey::Enter | PhysicalKey::NumpadEnter | PhysicalKey::Space), _) => {
            Some(!section.open)
        }
        (_, KEY_RETURN) => Some(!section.open),
        (_, c) if c == u32::from(b' ') => Some(!section.open),
        (Some(PhysicalKey::ArrowRight), _) | (_, KEY_RIGHT) => Some(true),
        (Some(PhysicalKey::ArrowLeft), _) | (_, KEY_LEFT) => Some(false),
        _ => None,
    };
    let Some(target_open) = next else {
        return false;
    };
    if event.pressed {
        commands.apply(node, target_open, |world, entity, open_now| {
            let prev = world.get::<Disclosure>(entity).map(|c| c.open);
            if set_disclosure_open(world, entity, open_now).is_some() && prev != Some(open_now) {
                let _ = crate::input::event::emission::submit(
                    world,
                    entity,
                    Toggled { open: open_now },
                );
            }
            Ok(())
        });
    }
    true
}

#[crate::view(
    component = Disclosure,
    name = "Disclosure",
    priority = 55,
    attach = disclosure_attach::callback(),
    input = (disclosure_tap::callback(), disclosure_key::callback())
)]
fn disclosure_render(
    node: entity!(),
    rows: query!(Disclosure, optional DisclosurePresentation),
    fonts: res!(optional FontManager),
    theme: res!(Theme),
    paint: paint!(),
) {
    let Some((section, presentation)) = rows.get(node) else {
        return;
    };
    let rect = paint.rect();
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return;
    }
    let wstate = paint.state();
    let header_h = section.header_height.min(rect.h);
    let header_rect = Rect::new(rect.x, rect.y, rect.w, header_h);
    let Some(clip) = paint.clip().intersect(&rect) else {
        return;
    };
    let radius = Fixed::from_int(4);
    paint.draw_clipped(
        &DrawCommand::Fill {
            area: header_rect,
            transform: paint.transform(),
            quad: paint.quad_for(header_rect),
            color: section.header_bg.resolve_in(&theme, wstate),
            radius,
            opa: 255,
        },
        clip,
    );
    paint.draw_clipped(
        &DrawCommand::Border {
            area: header_rect,
            transform: paint.transform(),
            quad: paint.quad_for(header_rect),
            color: section.border_color.resolve_in(&theme, wstate),
            width: Fixed::ONE,
            radius,
            opa: 160,
        },
        clip,
    );

    let deg = presentation
        .filter(|p| p.open == section.open)
        .map_or_else(|| target_chevron_deg(section.open), |p| p.chevron_deg);
    let pad_x = Fixed::from_int(8);
    let icon_size = section
        .chevron_size
        .min(header_h - Fixed::from_int(4))
        .max(Fixed::ONE);
    let scale = icon_size / Fixed::from_int(IconAsset::VIEWBOX);
    let cx = header_rect.x + pad_x + icon_size / Fixed::from_int(2);
    let cy = header_rect.y + header_h / Fixed::from_int(2);
    let half_vb = Fixed::from_int(IconAsset::VIEWBOX / 2);
    let chev_tf = paint
        .transform()
        .compose(&Transform::translate(cx, cy))
        .compose(&Transform::rotate_deg(deg))
        .compose(&Transform::scale(scale, scale))
        .compose(&Transform::translate(-half_vb, -half_vb));
    super::image::draw_vector_transformed(
        paint,
        ICON_CHEVRON_RIGHT.path(),
        section.chevron_color.resolve_in(&theme, wstate),
        chev_tf,
    );

    let title_x = header_rect.x + pad_x + icon_size + Fixed::from_int(6);
    let title_clip = Rect::new(
        title_x,
        header_rect.y,
        (header_rect.x + header_rect.w - title_x - pad_x).max(Fixed::ZERO),
        header_h,
    );
    let fg = section.header_text.resolve_in(&theme, wstate);
    if let Some(tc) = clip.intersect(&title_clip) {
        let lh = super::cell_helpers::paint_line_height(fonts.as_deref(), paint);
        let ty = header_rect.y + ((header_h - lh) / Fixed::from_int(2)).max(Fixed::ZERO);
        super::cell_helpers::draw_inline_text(
            paint,
            fonts.as_deref(),
            section.title.as_ref(),
            Point::new(title_x, ty),
            fg,
            tc,
            lh <= Fixed::ONE,
        );
    }
}

fn reconcile_disclosure(world: &mut World, entity: Entity) -> bool {
    let Some(open) = world.get::<Disclosure>(entity).map(|c| c.open) else {
        return false;
    };
    sync_chevron_presentation(world, entity, None, open);
    sync_direct_children_visibility(world, entity, open)
}

pub(crate) use disclosure_render::declaration as view_declaration;

fn resolve_disclosure_cursor(
    world: &World,
    entity: Entity,
    is_start: bool,
    enabled: bool,
    pointer_pos: Option<(Fixed, Fixed)>,
) -> Option<crate::surface::CursorIcon> {
    if !enabled || !is_start {
        return None;
    }
    let section = world.get::<Disclosure>(entity)?;
    let (px, py) = pointer_pos?;
    let rect = world.get::<crate::ui::ComputedRect>(entity)?;
    let (_, local_y) = super::cell_helpers::tap_local_point(
        entity,
        rect.0,
        px,
        py,
        &|e| world.get::<crate::ui::Parent>(e).map(|parent| parent.0),
        &|e| {
            world
                .get::<crate::input::event::scroll::ScrollOffset>(e)
                .copied()
        },
    );
    (local_y >= Fixed::ZERO && local_y <= section.header_height)
        .then_some(crate::surface::CursorIcon::Pointer)
}

pub fn view() -> crate::ui::View {
    disclosure_render::view()
        .with_setup(PropertyAnimationPool::install_field_driver)
        .with_layout_style(layout_style)
        .with_cursor(resolve_disclosure_cursor)
        .with_reconcile(reconcile_disclosure)
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/disclosure.rs"]
mod tests;
