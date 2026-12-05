//! The steps of native widget construction as functions over the widget
//! entity, so dynamic modules build widgets in the order `ui!` does:
//! spawn, the builder steps, layout, component inserts, then
//! [`finish_widget_static`](super::construction::finish_widget_static).
//! Each step runs the [`WidgetBuilder`] step of the same name.

use alloc::string::String;

use crate::ecs::{Entity, World};
use crate::render::font::FontToken;
use crate::text::TextPath;
use crate::types::Fixed;
use crate::ui::FontSize;
use crate::ui::id::IdMap;
use crate::ui::layout::LayoutStyle;
use crate::ui::theme::ThemedColor;

use super::builder::WidgetBuilder;
use super::construction::ReservedWidget;

/// `WidgetBuilder::new`: a new widget entity, not yet attached to a parent.
#[mirui::native(path = "__macro_support::widget")]
pub fn spawn(world: &mut World) -> Entity {
    WidgetBuilder::new(world).id()
}

/// `ReservedWidget::new`: an entity registered under `name` in the
/// [`IdMap`] before its widget is built. Traps `MissingResource` without an
/// `IdMap` or when `name` is already bound.
#[mirui::native(
    path = "__macro_support::widget",
    check = "world.resource::<IdMap>().is_some_and(|ids| ids.get(name.as_str()).is_none())",
    trap = MissingResource
)]
pub fn reserve(world: &mut World, name: &str) -> Entity {
    ReservedWidget::new(world, String::from(name)).entity()
}

/// `ReservedWidget::build`: makes the reserved entity a widget.
#[mirui::native(path = "__macro_support::widget")]
pub fn build_reserved(world: &mut World, entity: Entity) {
    ReservedWidget::from_entity(entity).build(world);
}

#[mirui::native(path = "__macro_support::widget")]
pub fn layout(world: &mut World, entity: Entity, layout: LayoutStyle) {
    WidgetBuilder::from_entity(world, entity).layout(layout);
}

#[mirui::native(path = "__macro_support::widget")]
pub fn bg_color(world: &mut World, entity: Entity, color: impl Into<ThemedColor>) {
    WidgetBuilder::from_entity(world, entity).bg_color(color);
}

#[mirui::native(path = "__macro_support::widget")]
pub fn border(
    world: &mut World,
    entity: Entity,
    color: impl Into<ThemedColor>,
    width: impl Into<Fixed>,
) {
    WidgetBuilder::from_entity(world, entity).border(color, width);
}

#[mirui::native(path = "__macro_support::widget")]
pub fn border_color(world: &mut World, entity: Entity, color: impl Into<ThemedColor>) {
    WidgetBuilder::from_entity(world, entity).border_color(color);
}

#[mirui::native(path = "__macro_support::widget")]
pub fn border_width(world: &mut World, entity: Entity, width: impl Into<Fixed>) {
    WidgetBuilder::from_entity(world, entity).border_width(width);
}

#[mirui::native(path = "__macro_support::widget")]
pub fn border_radius(world: &mut World, entity: Entity, radius: impl Into<Fixed>) {
    WidgetBuilder::from_entity(world, entity).border_radius(radius);
}

#[mirui::native(path = "__macro_support::widget")]
pub fn clip_children(world: &mut World, entity: Entity, clip: bool) {
    WidgetBuilder::from_entity(world, entity).clip_children(clip);
}

#[mirui::native(path = "__macro_support::widget")]
pub fn text_color(world: &mut World, entity: Entity, color: impl Into<ThemedColor>) {
    WidgetBuilder::from_entity(world, entity).text_color(color);
}

#[mirui::native(path = "__macro_support::widget")]
pub fn font(world: &mut World, entity: Entity, token: impl Into<FontToken>) {
    WidgetBuilder::from_entity(world, entity).font(token);
}

#[mirui::native(path = "__macro_support::widget")]
pub fn font_size(world: &mut World, entity: Entity, size: impl Into<FontSize>) {
    WidgetBuilder::from_entity(world, entity).font_size(size);
}

#[mirui::native(path = "__macro_support::widget")]
pub fn text_path(world: &mut World, entity: Entity, path: impl Into<TextPath>) {
    WidgetBuilder::from_entity(world, entity).text_path(path);
}

/// The widget registered under `id` in the [`IdMap`], as `ui!` resolves an
/// `id` it refers to.
#[mirui::native(path = "__macro_support::widget")]
pub fn find_by_id(world: &World, id: &str) -> Option<Entity> {
    world.find_by_id(id)
}
