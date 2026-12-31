use crate::ecs::{Entity, World};
use crate::render::OverlayKind;
use crate::render::command::DrawCommand;
use crate::types::{Color, Fixed};

use super::Style;

/// Zero-size marker component that suppresses the automatic framework focus ring
/// drawn around a [`Focusable`](crate::input::event::focus::Focusable) entity
/// (or [`TextInput`](crate::ui::widgets::TextInput)) so custom focusable
/// controls and editors can render their own focus indicator without losing
/// keyboard focus or hit-testing behavior.
///
/// Explicit [`Outline`](super::Outline) components still render normally.
#[crate::component]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SuppressFocusRing;

const _: () = assert!(core::mem::size_of::<SuppressFocusRing>() == 0);

impl SuppressFocusRing {
    #[inline]
    pub const fn new() -> Self {
        Self
    }
}

/// Resolved post-children inset ring (`Outline` or active focus ring) for one entity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EntityOverlay {
    pub color: Color,
    pub width: Fixed,
    pub radius: Fixed,
    pub kind: OverlayKind,
}

/// Effective post-children overlay stroke width for `entity` (`0` when no visible
/// `Outline` and not focused). Shared by `paint.rs`, `style_measurement`, and `scroll.rs`.
pub(crate) fn entity_overlay_width(world: &World, entity: Entity, style: &Style) -> Fixed {
    let outline_width = world
        .get::<super::Outline>(entity)
        .filter(|outline| outline.is_visible())
        .map_or(Fixed::ZERO, super::Outline::effective_width);
    if is_entity_focused(world, entity) {
        style.border_inset().max(outline_width).max(Fixed::ONE)
    } else {
        outline_width
    }
}

/// Resolve the post-children overlay ring (focus ring overrides `Outline` when focused).
pub(crate) fn resolve_entity_overlay(
    world: &World,
    entity: Entity,
    style: &Style,
    theme: &super::Theme,
    state: super::theme::WidgetState,
) -> Option<EntityOverlay> {
    let outline = world
        .get::<super::Outline>(entity)
        .filter(|outline| outline.is_visible());
    let outline_width = outline.map_or(Fixed::ZERO, super::Outline::effective_width);
    let radius = super::effective_border_radius(world, entity, style).max(Fixed::ZERO);
    let focus_kind = if style.border_inset() > Fixed::ZERO || outline.is_some() {
        OverlayKind::Frame
    } else {
        OverlayKind::FocusAccent
    };

    let focus_matches = !world.has::<SuppressFocusRing>(entity)
        && world
            .resource::<crate::input::event::focus::FocusState>()
            .is_some_and(|focus| focus.focused == Some(entity));

    if !world.has::<SuppressFocusRing>(entity)
        && let Some(ti) = world.get::<crate::ui::widgets::TextInput>(entity)
    {
        let is_focused = focus_matches
            || world
                .get::<crate::ui::widgets::text_editing::TextEditing>(entity)
                .is_some_and(|editing| editing.focused());
        if is_focused && let Some(border_color) = ti.focus_border_color {
            let color = border_color.resolve_in(theme, state);
            if color.a > 0 {
                return Some(EntityOverlay {
                    color,
                    width: style.border_inset().max(outline_width).max(Fixed::ONE),
                    radius,
                    kind: focus_kind,
                });
            }
        }
    } else if focus_matches && world.has::<crate::input::event::focus::Focusable>(entity) {
        return Some(EntityOverlay {
            color: theme.resolve_in(crate::ui::theme::ColorToken::Focus, state),
            width: style.border_inset().max(outline_width).max(Fixed::ONE),
            radius,
            kind: focus_kind,
        });
    }

    let outline = outline?;
    let color = outline.color?.resolve_in(theme, state);
    Some(EntityOverlay {
        color,
        width: outline_width,
        radius,
        kind: OverlayKind::Frame,
    })
}

fn is_entity_focused(world: &World, entity: Entity) -> bool {
    if world.has::<SuppressFocusRing>(entity) {
        return false;
    }
    let focus_matches = world
        .resource::<crate::input::event::focus::FocusState>()
        .is_some_and(|focus| focus.focused == Some(entity));
    if let Some(ti) = world.get::<crate::ui::widgets::TextInput>(entity) {
        let has_visible_focus_border = match ti.focus_border_color {
            None => false,
            Some(crate::ui::theme::ThemedColor::Raw(c)) => c.a > 0,
            Some(crate::ui::theme::ThemedColor::Token(_)) => true,
        };
        has_visible_focus_border
            && (focus_matches
                || world
                    .get::<crate::ui::widgets::text_editing::TextEditing>(entity)
                    .is_some_and(|editing| editing.focused()))
    } else {
        focus_matches && world.has::<crate::input::event::focus::Focusable>(entity)
    }
}

#[crate::view(component = Style, name = "Style", priority = 50, invalidation = Layout)]
fn style_render(theme: res!(crate::ui::Theme), paint: paint!()) {
    let style = paint.style();
    let bg_color = style.bg_color;
    let border_color = style.border_color;
    let border_width = style.border_inset();
    let border_radius = paint.border_radius();
    if !paint.background_handled() {
        if let Some(color) = bg_color {
            paint.draw(&DrawCommand::Fill {
                area: paint.rect(),
                transform: paint.transform(),
                quad: paint.quad(),
                color: color.resolve_in(&theme, paint.state()),
                radius: border_radius,
                opa: 255,
            });
            paint.set_background_handled(true);
        }
    }

    if let Some(border_color) = border_color {
        if border_width > Fixed::ZERO {
            paint.draw(&DrawCommand::Border {
                area: paint.rect(),
                transform: paint.transform(),
                quad: paint.quad(),
                color: border_color.resolve_in(&theme, paint.state()),
                width: border_width,
                radius: border_radius,
                opa: 255,
            });
        }
    }
}

pub fn view() -> super::view::View {
    style_render::view().with_measurement(style_measurement)
}

fn style_measurement(
    world: &World,
    entity: Entity,
    rect: crate::types::Rect,
    _output_scale: Fixed,
    _source: &dyn Fn(Entity) -> Option<super::view::SourceGeometry>,
) -> Option<super::view::PaintMeasurement> {
    use super::dirty::PaintCoverage;
    let style = world.get::<Style>(entity)?;
    let border_w = if style.border_color.is_some() {
        style.border_inset()
    } else {
        Fixed::ZERO
    };
    let w_eff = border_w.max(entity_overlay_width(world, entity, style));
    let coverage = if style.bg_color.is_some() {
        PaintCoverage::solid(rect)
    } else if w_eff > Fixed::ZERO {
        let inset =
            w_eff.max(super::effective_border_radius(world, entity, style).max(Fixed::ZERO));
        PaintCoverage::frame(rect, rect.inset_uniform(inset))
    } else {
        PaintCoverage::EMPTY
    };
    Some(super::view::PaintMeasurement {
        coverage,
        workspace: None,
    })
}

#[cfg(all(test, feature = "std"))]
#[path = "../../tests/unit/ui/style_view.rs"]
mod tests;
