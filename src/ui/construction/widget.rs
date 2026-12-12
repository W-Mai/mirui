//! The construction steps `ui!` takes for a built-in component widget's
//! text, called by the native expansion and by typed code alike.

use alloc::borrow::Cow;
use alloc::string::String;

use crate::core::i18n::{Localized, Phrase};
use crate::ecs::{Entity, World};
use crate::ui::widgets::text::{ParagraphStyle, Text, TextContent, TextContentError};

/// Give `entity` a `Text` of `text` (`Text("..")`).
#[mirui::native(
    path = "__macro_support::widget",
    no_panic = "World::insert skips a dead entity"
)]
pub fn insert_text(world: &mut World, entity: Entity, text: Cow<'static, str>) {
    crate::ui::view::insert_component(world, entity, Text::new(text));
}

/// Give `entity` a `Text` of `text` laid out with `paragraph`; a labelled
/// widget's label with an authored paragraph.
#[mirui::native(
    path = "__macro_support::widget",
    no_panic = "World::insert skips a dead entity"
)]
pub fn insert_text_paragraph(
    world: &mut World,
    entity: Entity,
    text: Cow<'static, str>,
    paragraph: ParagraphStyle,
) {
    crate::ui::view::insert_component(world, entity, Text::new(text).with_paragraph(paragraph));
}

/// Give a labelled widget (`Button("..")`) its label `text`.
#[mirui::native(
    path = "__macro_support::widget",
    no_panic = "World::insert skips a dead entity"
)]
pub fn insert_label(world: &mut World, entity: Entity, text: Cow<'static, str>) {
    crate::ui::view::insert_component(world, entity, Text::label(text));
}

/// Give `entity` an empty `Text` whose storage is reserved for `capacity`
/// bytes, laid out with `paragraph` when given.
#[mirui::native(
    path = "__macro_support::widget",
    no_panic = "World::insert skips a dead entity"
)]
pub fn insert_bounded_text(
    world: &mut World,
    entity: Entity,
    capacity: u32,
    paragraph: Option<ParagraphStyle>,
) -> Result<(), TextContentError> {
    let mut text = Text::new_bounded(capacity as usize)?;
    if let Some(paragraph) = paragraph {
        text = text.with_paragraph(paragraph);
    }
    crate::ui::view::insert_component(world, entity, text);
    Ok(())
}

/// Give a labelled widget an empty label reserved for `capacity` bytes,
/// laid out with `paragraph`, or as a label without one.
#[mirui::native(
    path = "__macro_support::widget",
    no_panic = "World::insert skips a dead entity"
)]
pub fn insert_bounded_label(
    world: &mut World,
    entity: Entity,
    capacity: u32,
    paragraph: Option<ParagraphStyle>,
) -> Result<(), TextContentError> {
    insert_bounded_text(
        world,
        entity,
        capacity,
        Some(paragraph.unwrap_or(ParagraphStyle::label())),
    )
}

/// Write a `Localized` value resolved against `world`'s `I18n` into a bounded
/// `Text`, matching native `apply_bounded_text` inside `with_world_scope`.
#[mirui::native(
    path = "__macro_support::widget",
    no_panic = "set_bounded_text skips missing entities and logs capacity errors"
)]
pub fn set_bounded_localized(world: &mut World, entity: Entity, capacity: u32, text: Localized) {
    let resolved = String::from(text.resolve_or_key(world.resource()));
    crate::ui::property::set_bounded_text(world, entity, capacity, &resolved);
}

/// Write a `Phrase` value picked for `world`'s `I18n` locale into a bounded
/// `Text`, matching native `apply_bounded_text` inside `with_world_scope`.
#[mirui::native(
    path = "__macro_support::widget",
    no_panic = "set_bounded_text skips missing entities and logs capacity errors"
)]
pub fn set_bounded_phrase(world: &mut World, entity: Entity, capacity: u32, phrase: Phrase) {
    let locale = world
        .resource::<crate::core::i18n::I18n>()
        .map_or(crate::core::i18n::Locale::EnUs, |i18n| i18n.locale());
    crate::ui::property::set_bounded_text(world, entity, capacity, phrase.pick(locale));
}

/// A value `ui!` builds a `Text` from. Strings go through the described
/// steps above; localized content, which typed code cannot name yet, is
/// inserted as the same `Text` directly.
#[doc(hidden)]
pub trait TextValue {
    fn insert_text(self, world: &mut World, entity: Entity);
    fn insert_text_paragraph(self, world: &mut World, entity: Entity, paragraph: ParagraphStyle);
    fn insert_label(self, world: &mut World, entity: Entity);
}

macro_rules! string_value {
    ($($ty:ty),+) => {$(
        impl TextValue for $ty {
            fn insert_text(self, world: &mut World, entity: Entity) {
                insert_text(world, entity, self.into());
            }
            fn insert_text_paragraph(
                self,
                world: &mut World,
                entity: Entity,
                paragraph: ParagraphStyle,
            ) {
                insert_text_paragraph(world, entity, self.into(), paragraph);
            }
            fn insert_label(self, world: &mut World, entity: Entity) {
                insert_label(world, entity, self.into());
            }
        }
    )+};
}

string_value!(&'static str, String, Cow<'static, str>);

macro_rules! content_value {
    ($($ty:ty),+) => {$(
        impl TextValue for $ty {
            fn insert_text(self, world: &mut World, entity: Entity) {
                crate::ui::view::insert_component(world, entity, Text::new(self));
            }
            fn insert_text_paragraph(
                self,
                world: &mut World,
                entity: Entity,
                paragraph: ParagraphStyle,
            ) {
                crate::ui::view::insert_component(world, entity, Text::new(self).with_paragraph(paragraph));
            }
            fn insert_label(self, world: &mut World, entity: Entity) {
                crate::ui::view::insert_component(world, entity, Text::label(self));
            }
        }
    )+};
}

content_value!(Phrase, Localized, TextContent);

impl TextValue for Text {
    fn insert_text(self, world: &mut World, entity: Entity) {
        crate::ui::view::insert_component(world, entity, self);
    }
    fn insert_text_paragraph(self, world: &mut World, entity: Entity, paragraph: ParagraphStyle) {
        crate::ui::view::insert_component(world, entity, self.with_paragraph(paragraph));
    }
    fn insert_label(self, world: &mut World, entity: Entity) {
        crate::ui::view::insert_component(
            world,
            entity,
            self.with_paragraph(ParagraphStyle::label()),
        );
    }
}
