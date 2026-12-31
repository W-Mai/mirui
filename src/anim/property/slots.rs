use alloc::borrow::Cow;

use super::{AnimSlot, Animatable, Transition};
use crate::ecs::{Component, Entity, World, world::ComponentChangeKind};
use crate::types::{Dimension, Fixed, Transform};
use crate::ui::offscreen::NodeOpacity;
use crate::ui::property::{PropertyChange, invalidate_for_change};
use crate::ui::style::{FONT_SIZE, TEXT_COLOR};
use crate::ui::theme::{Theme, ThemedColor};
use crate::ui::widgets::{Button, transform::WidgetTransform};
use crate::ui::{FontSize, Style};

/// The authored or presented value of a built-in field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimValue {
    Fixed(Fixed),
    Color(Option<ThemedColor>),
    Dimension(Dimension),
    FontSize(FontSize),
    Opacity(u8),
}

impl AnimValue {
    pub(super) fn can_interpolate(self, to: Self) -> bool {
        match (self, to) {
            (Self::Dimension(a), Self::Dimension(b)) => Dimension::can_interpolate(a, b),
            (Self::FontSize(a), Self::FontSize(b)) => FontSize::can_interpolate(a, b),
            _ => true,
        }
    }

    pub(super) fn lerp(self, to: Self, t: Fixed, world: &World) -> Self {
        match (self, to) {
            (Self::Color(a), Self::Color(b)) => {
                let fallback;
                let theme = if let Some(theme) = world.resource::<Theme>() {
                    theme
                } else {
                    fallback = Theme::default();
                    &fallback
                };
                let a = a.map(|color| color.resolve(theme));
                let b = b.map(|color| color.resolve(theme));
                let (a, b) = match (a, b) {
                    (Some(a), Some(b)) => (a, b),
                    (Some(a), None) => (a, a.scale_alpha(0)),
                    (None, Some(b)) => (b.scale_alpha(0), b),
                    (None, None) => return Self::Color(None),
                };
                Self::Color(Some(ThemedColor::Raw(crate::types::Color::lerp(a, b, t))))
            }
            (Self::Dimension(a), Self::Dimension(b)) => Self::Dimension(Dimension::lerp(a, b, t)),
            (Self::FontSize(a), Self::FontSize(b)) => Self::FontSize(FontSize::lerp(a, b, t)),
            (Self::Opacity(a), Self::Opacity(b)) => Self::Opacity(u8::lerp(a, b, t)),
            (Self::Fixed(a), Self::Fixed(b)) => Self::Fixed(Fixed::lerp(a, b, t)),
            _ => to,
        }
    }
}

/// Optional transition declarations, ordered from most to least specific.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntityTransitions {
    pub ui_layer: Cow<'static, [(AnimSlot, Transition)]>,
    pub inline_layer: Cow<'static, [(AnimSlot, Transition)]>,
    pub class_layer: Cow<'static, [(AnimSlot, Transition)]>,
}

impl Component for EntityTransitions {}

impl EntityTransitions {
    pub fn get(&self, slot: AnimSlot) -> Option<Transition> {
        [&self.ui_layer, &self.inline_layer, &self.class_layer]
            .into_iter()
            .flat_map(|layer| layer.iter().rev())
            .find_map(|&(id, transition)| (id == slot).then_some(transition))
    }
}

/// Local affine channels composed in translate, rotate, scale order.
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransformState {
    pub tx: Fixed,
    pub ty: Fixed,
    pub sx: Fixed,
    pub sy: Fixed,
    pub rotate_deg: Fixed,
}

impl Component for TransformState {}

impl Default for TransformState {
    fn default() -> Self {
        Self {
            tx: Fixed::ZERO,
            ty: Fixed::ZERO,
            sx: Fixed::ONE,
            sy: Fixed::ONE,
            rotate_deg: Fixed::ZERO,
        }
    }
}

impl TransformState {
    pub fn compose(self) -> WidgetTransform {
        WidgetTransform(
            Transform::translate(self.tx, self.ty)
                .compose(&Transform::rotate_deg(self.rotate_deg))
                .compose(&Transform::scale(self.sx, self.sy)),
        )
    }

    /// Apply the decomposed state and its affine transform.
    pub fn apply(self, world: &mut World, entity: Entity) {
        let change = self.apply_state(world, entity);
        invalidate_for_change(world, entity, change);
    }

    fn apply_state(self, world: &mut World, entity: Entity) -> PropertyChange {
        if !world.is_alive(entity) {
            return PropertyChange::Unchanged;
        }
        let transform = self.compose();
        if let Some(state) =
            world.get_mut_with_change::<Self>(entity, ComponentChangeKind::Transform)
        {
            *state = self;
        } else {
            world.insert(entity, self);
        }
        if world.get::<WidgetTransform>(entity).copied() != Some(transform) {
            if let Some(current) =
                world.get_mut_with_change::<WidgetTransform>(entity, ComponentChangeKind::Transform)
            {
                *current = transform;
            } else {
                world.insert(entity, transform);
            }
            PropertyChange::Transform
        } else {
            PropertyChange::Unchanged
        }
    }
}

// Keep reads, writes and their invalidation kinds in one field table.
macro_rules! style_slots {
    ($($slot:ident => $variant:ident($($field:ident).+), $kind:expr;)*) => {
        fn read_style(slot: AnimSlot, style: &Style) -> Option<AnimValue> {
            match slot {
                $(AnimSlot::$slot => Some(AnimValue::$variant(style.$($field).+)),)*
                _ => None,
            }
        }

        fn write_style(slot: AnimSlot, value: AnimValue, world: &mut World, entity: Entity) -> PropertyChange {
            use ComponentChangeKind::*;
            let kind = match (slot, value) {
                $((AnimSlot::$slot, AnimValue::$variant(_)) => $kind,)*
                _ => return PropertyChange::Unchanged,
            };
            let style = world.get_mut_with_change::<Style>(entity, kind).expect("style slot");
            match (slot, value) {
                $((AnimSlot::$slot, AnimValue::$variant(v)) => style.$($field).+ = v,)*
                _ => unreachable!(),
            }
            match kind {
                InheritedStyle(FONT_SIZE) | Layout => PropertyChange::Layout,
                _ => PropertyChange::Visual,
            }
        }
    };
}

style_slots! {
    BgColor => Color(bg_color), Visual;
    BorderColor => Color(border_color), Visual;
    BorderWidth => Fixed(border_width), Layout;
    BorderRadius => Fixed(border_radius), Visual;
    TextColor => Color(text_color), InheritedStyle(TEXT_COLOR);
    Width => Dimension(layout.width), Layout;
    Height => Dimension(layout.height), Layout;
    MinWidth => Dimension(layout.min_width), Layout;
    MaxWidth => Dimension(layout.max_width), Layout;
    MinHeight => Dimension(layout.min_height), Layout;
    MaxHeight => Dimension(layout.max_height), Layout;
    Left => Dimension(layout.left), Layout;
    Right => Dimension(layout.right), Layout;
    Top => Dimension(layout.top), Layout;
    Bottom => Dimension(layout.bottom), Layout;
    RowGap => Dimension(layout.row_gap), Layout;
    ColumnGap => Dimension(layout.column_gap), Layout;
    FontSize => FontSize(font_size), InheritedStyle(FONT_SIZE);
}

pub(super) trait SlotAccess {
    fn read(self, world: &World, entity: Entity) -> Option<AnimValue>;
    fn clamp_value(self, value: AnimValue) -> AnimValue;
    fn write(self, world: &mut World, entity: Entity, value: AnimValue) -> PropertyChange;

    fn present(self, world: &mut World, entity: Entity, value: AnimValue)
    where
        Self: Sized,
    {
        let change = self.write(world, entity, value);
        invalidate_for_change(world, entity, change);
    }
}

impl SlotAccess for AnimSlot {
    fn read(self, world: &World, entity: Entity) -> Option<AnimValue> {
        Some(match self {
            Self::ButtonNormalColor => {
                AnimValue::Color(Some(world.get::<Button>(entity)?.normal_color))
            }
            Self::TranslateX | Self::TranslateY | Self::ScaleX | Self::ScaleY | Self::RotateDeg => {
                if !world.is_alive(entity) {
                    return None;
                }
                let state = world
                    .get::<TransformState>(entity)
                    .copied()
                    .unwrap_or_default();
                AnimValue::Fixed(match self {
                    Self::TranslateX => state.tx,
                    Self::TranslateY => state.ty,
                    Self::ScaleX => state.sx,
                    Self::ScaleY => state.sy,
                    Self::RotateDeg => state.rotate_deg,
                    _ => unreachable!(),
                })
            }
            Self::Opacity => {
                if !world.is_alive(entity) {
                    return None;
                }
                AnimValue::Opacity(world.get::<NodeOpacity>(entity).map_or(255, |o| o.0))
            }
            Self::OutlineColor => {
                if !world.is_alive(entity) {
                    return None;
                }
                AnimValue::Color(
                    world
                        .get::<crate::ui::Outline>(entity)
                        .and_then(|o| o.color),
                )
            }
            Self::OutlineWidth => {
                if !world.is_alive(entity) {
                    return None;
                }
                AnimValue::Fixed(
                    world
                        .get::<crate::ui::Outline>(entity)
                        .map_or(Fixed::ZERO, crate::ui::Outline::effective_width),
                )
            }
            _ => return read_style(self, world.get::<Style>(entity)?),
        })
    }

    fn clamp_value(self, value: AnimValue) -> AnimValue {
        use AnimSlot::*;
        match (self, value) {
            (BorderRadius | BorderWidth | OutlineWidth, AnimValue::Fixed(v)) => {
                AnimValue::Fixed(v.max(Fixed::ZERO))
            }
            (
                Width | Height | MinWidth | MaxWidth | MinHeight | MaxHeight | RowGap | ColumnGap,
                AnimValue::Dimension(v),
            ) => AnimValue::Dimension(match v {
                Dimension::Px(v) => Dimension::Px(v.max(Fixed::ZERO)),
                Dimension::Percent(v) => Dimension::Percent(v.max(Fixed::ZERO)),
                Dimension::Em(v) => Dimension::Em(v.max(Fixed::ZERO)),
                v => v,
            }),
            (Self::FontSize, AnimValue::FontSize(crate::ui::FontSize::Pixels(v))) => {
                AnimValue::FontSize(crate::ui::FontSize::pixels(v))
            }
            _ => value,
        }
    }

    fn write(self, world: &mut World, entity: Entity, value: AnimValue) -> PropertyChange {
        let value = self.clamp_value(value);
        let Some(current) = self.read(world, entity) else {
            return PropertyChange::Unchanged;
        };
        if current == value {
            return PropertyChange::Unchanged;
        }
        match (self, value) {
            (Self::ButtonNormalColor, AnimValue::Color(Some(color))) => {
                if let Some(button) =
                    world.get_mut_with_change::<Button>(entity, ComponentChangeKind::Visual)
                {
                    button.normal_color = color;
                    return PropertyChange::Visual;
                }
                PropertyChange::Unchanged
            }
            (Self::Opacity, AnimValue::Opacity(opacity)) => {
                if crate::ui::offscreen::set_node_opacity(world, entity, opacity) {
                    PropertyChange::Transform
                } else {
                    PropertyChange::Unchanged
                }
            }
            (Self::OutlineColor, AnimValue::Color(color)) => {
                if crate::ui::outline::set_outline_color(world, entity, color) {
                    PropertyChange::Visual
                } else {
                    PropertyChange::Unchanged
                }
            }
            (Self::OutlineWidth, AnimValue::Fixed(width)) => {
                if crate::ui::outline::set_outline_width(world, entity, width) {
                    PropertyChange::Visual
                } else {
                    PropertyChange::Unchanged
                }
            }
            (
                Self::TranslateX | Self::TranslateY | Self::ScaleX | Self::ScaleY | Self::RotateDeg,
                AnimValue::Fixed(value),
            ) => {
                let mut state = world
                    .get::<TransformState>(entity)
                    .copied()
                    .unwrap_or_default();
                match self {
                    Self::TranslateX => state.tx = value,
                    Self::TranslateY => state.ty = value,
                    Self::ScaleX => state.sx = value,
                    Self::ScaleY => state.sy = value,
                    Self::RotateDeg => state.rotate_deg = value,
                    _ => unreachable!(),
                }
                state.apply_state(world, entity)
            }
            _ => write_style(self, value, world, entity),
        }
    }
}
