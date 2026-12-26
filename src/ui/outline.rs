//! Visual-only inset ring rendered after widget content and children.

use crate::ecs::world::ComponentChangeKind;
use crate::ecs::{Entity, World};
use crate::types::Fixed;
use crate::ui::theme::ThemedColor;

/// Visual-only inset ring rendered in the post-children overlay pass.
///
/// Unlike [`crate::ui::Style::border_width`], `Outline` never affects layout,
/// clipping, scroll bounds, or hit-testing. Absent by default (0 B overhead on
/// non-outlined widgets) and removed automatically when cleared to [`Self::NONE`].
#[mirui::native(component)]
#[crate::component]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outline {
    pub color: Option<ThemedColor>,
    pub width: Fixed,
}

#[mirui::native]
impl Default for Outline {
    fn default() -> Self {
        Self::NONE
    }
}

#[mirui::native]
impl Outline {
    /// No outline (`color: None, width: 0`).
    pub const NONE: Self = Self {
        color: None,
        width: Fixed::ZERO,
    };

    /// Construct a visible outline with non-negative stroke `width`.
    pub fn new(color: impl Into<ThemedColor>, width: impl Into<Fixed>) -> Self {
        Self {
            color: Some(color.into()),
            width: width.into().max(Fixed::ZERO),
        }
    }

    /// Clamped non-negative stroke width (`>= 0`).
    #[inline]
    pub fn effective_width(&self) -> Fixed {
        self.width.max(Fixed::ZERO)
    }

    /// True when the outline produces no visible ink (`color.is_none() || width <= 0`).
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.color.is_none() || self.width.to_bits() <= 0
    }

    /// True when the outline produces visible ink (`color.is_some() && width > 0`).
    #[inline]
    pub const fn is_visible(&self) -> bool {
        self.color.is_some() && self.width.to_bits() > 0
    }
}

pub(crate) fn set_outline_color(
    world: &mut World,
    entity: Entity,
    color: Option<ThemedColor>,
) -> bool {
    if !world.is_alive(entity) {
        return false;
    }
    let mut next = world
        .get::<Outline>(entity)
        .copied()
        .unwrap_or(Outline::NONE);
    if next.color == color {
        return false;
    }
    next.color = color;
    write_outline(world, entity, next);
    true
}

pub(crate) fn set_outline_width(world: &mut World, entity: Entity, width: Fixed) -> bool {
    if !world.is_alive(entity) {
        return false;
    }
    let width = width.max(Fixed::ZERO);
    let mut next = world
        .get::<Outline>(entity)
        .copied()
        .unwrap_or(Outline::NONE);
    if next.width == width {
        return false;
    }
    next.width = width;
    write_outline(world, entity, next);
    true
}

pub(crate) fn set_outline(
    world: &mut World,
    entity: Entity,
    color: Option<ThemedColor>,
    width: Fixed,
) {
    if !world.is_alive(entity) {
        return;
    }
    let next = Outline {
        color,
        width: width.max(Fixed::ZERO),
    };
    write_outline(world, entity, next);
}

fn write_outline(world: &mut World, entity: Entity, next: Outline) {
    if next.color.is_none() && next.width.to_bits() <= 0 {
        world.remove::<Outline>(entity);
    } else if let Some(slot) =
        world.get_mut_with_change::<Outline>(entity, ComponentChangeKind::Visual)
    {
        *slot = next;
    } else {
        world.insert(entity, next);
    }
}
