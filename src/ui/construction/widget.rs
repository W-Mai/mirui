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
    world.insert(entity, Text::new(text));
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
    world.insert(entity, Text::new(text).with_paragraph(paragraph));
}

/// Give a labelled widget (`Button("..")`) its label `text`.
#[mirui::native(
    path = "__macro_support::widget",
    no_panic = "World::insert skips a dead entity"
)]
pub fn insert_label(world: &mut World, entity: Entity, text: Cow<'static, str>) {
    world.insert(entity, Text::label(text));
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
    world.insert(entity, text);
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
                world.insert(entity, Text::new(self));
            }
            fn insert_text_paragraph(
                self,
                world: &mut World,
                entity: Entity,
                paragraph: ParagraphStyle,
            ) {
                world.insert(entity, Text::new(self).with_paragraph(paragraph));
            }
            fn insert_label(self, world: &mut World, entity: Entity) {
                world.insert(entity, Text::label(self));
            }
        }
    )+};
}

content_value!(Phrase, Localized, TextContent);

impl TextValue for Text {
    fn insert_text(self, world: &mut World, entity: Entity) {
        world.insert(entity, self);
    }
    fn insert_text_paragraph(self, world: &mut World, entity: Entity, paragraph: ParagraphStyle) {
        world.insert(entity, self.with_paragraph(paragraph));
    }
    fn insert_label(self, world: &mut World, entity: Entity) {
        world.insert(entity, self.with_paragraph(ParagraphStyle::label()));
    }
}
