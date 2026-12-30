use super::art::{GOLD, INK, WHITE};
use super::buttons::{Face, Key as Control, Trim, button, offer};
use super::input::field;
use super::layout::size;
use super::scene::Scene;
use super::words;
use crate::gallery::play::art::CLEAR;
use crate::gallery::play::marble_workshop::{Command, Page, Workshop};
use crate::prelude::*;
use crate::ui::layout::Padding;
use crate::ui::widgets::{ButtonSize, ParagraphStyle};

#[compose]
fn row(model: model!(Workshop), i: u8) -> Entity {
    let columns = if i == 0 { 5 } else { 4 };
    ui! {
        Row (
            width: Dimension::FULL,
            height: ${
                let l = size(model.viewport(), model.page());
                match model.page() {
                    Page::Order | Page::Replace(_) => l.key * 3 / 2,
                    Page::Choose => (l.height - 20 - l.head - l.key - l.gap * 4) / 3,
                    Page::Next => (l.height - 20 - l.head - l.gap * 3) / 3,
                    _ => l.key,
                }
            },
            column_gap: ${ size(model.viewport(), model.page()).gap }
        ) {
            button (model, Control::Cell(i, 0))
            walk 1..columns with j {
                if ${ Control::Cell(i, j).index(model.menu()).is_some() } {
                    button (model, Control::Cell(i, j))
                }
            }
        }
    }
}

#[compose]
fn note(model: model!(Workshop)) -> Entity {
    ui! {
        Text (
            text: ${ words::note(model.menu()) },
            capacity: 60,
            height: ${ size(model.viewport(), model.page()).small * 3 / 2 },
            paragraph: ParagraphStyle::label(),
            text_color: WHITE,
            font_size: ${ size(model.viewport(), model.page()).small }
        )
    }
}

// Both pages have three details. The guide stacks its lines, while
// the loadout arranges the same labels next to their icons.
#[compose]
fn detail(model: model!(Workshop), i: u8) -> Entity {
    ui! {
        Text (
            text: ${ words::detail(model.menu(), i) },
            capacity: 64,
            width: ${
                if model.page() == Page::Order {
                    Dimension::px(size(model.viewport(), model.page()).key * 3 / 2)
                } else {
                    Dimension::Content
                }
            },
            height: ${
                if model.page() == Page::Order {
                    Dimension::px(size(model.viewport(), model.page()).small * 2)
                } else {
                    Dimension::Content
                }
            },
            style: ${
                let padding = if model.page() == Page::Order {
                    Padding {
                        left: Dimension::percent(40),
                        ..Padding::ZERO
                    }
                } else {
                    Padding::ZERO
                };
                style!(padding : padding)
            },
            paragraph: ParagraphStyle::label(),
            text_color: ${
                if model.page() == Page::Order && model.menu().fittings()[i as usize] == 0 {
                    WHITE.scale_alpha(156)
                } else {
                    WHITE
                }
            },
            font_size: ${
                let l = size(model.viewport(), model.page());
                if model.page() == Page::Order { l.body } else { l.small }
            }
        )
    }
}

#[compose]
fn menu(model: model!(Workshop)) -> Entity {
    ui! {
        Column (
            id: "marble_panel",
            width: ${ size(model.viewport(), model.page()).width },
            height: ${ size(model.viewport(), model.page()).height },
            align: AlignItems::Center,
            justify: JustifyContent::Center,
            padding: Padding::all(10),
            row_gap: ${ size(model.viewport(), model.page()).gap }
        ) [
            Trim {
                model: model.clone(),
                face: Face::Panel,
            },
        ] {
            Text (
                id: "marble_heading",
                text: ${ words::title(model.menu()) },
                capacity: 64,
                height: ${ size(model.viewport(), model.page()).head },
                paragraph: ParagraphStyle::label(),
                text_color: GOLD,
                font_size: ${ size(model.viewport(), model.page()).title }
            )
            if ${ model.page() == Page::Lost } {
                View (
                    width: ${ size(model.viewport(), model.page()).key },
                    height: ${ size(model.viewport(), model.page()).key }
                ) [
                    Trim {
                        model: model.clone(),
                        face: Face::Trophy,
                    },
                ]
            }
            if ${
                let m = model.menu();
                match m.page {
                    Page::Order => m.can_swap(),
                    Page::Reward => m.run.adds_slot(),
                    Page::Pause | Page::Reset | Page::Lost | Page::Replace(_) => true,
                    _ => false,
                }
            } {
                note (model)
            }
            if ${ Control::Cell(0, 0).index(model.menu()).is_some() } {
                row (model, 0)
            }
            if ${
                model.page() == Page::Guide
                    || (model.page() == Page::Order && model.menu().fittings() != [0; 3])
            } {
                View (
                    direction: ${ if model.page() == Page::Order { FlexDirection::Row } else { FlexDirection::Column } },
                    row_gap: ${ size(model.viewport(), model.page()).gap },
                    align: AlignItems::Center
                ) [
                    Trim {
                        model: model.clone(),
                        face: Face::Fittings,
                    },
                ] {
                    detail (model, 0)
                    detail (model, 1)
                    detail (model, 2)
                }
            }
            if ${ model.page() == Page::Guide } {
                Text (
                    text: ${ words::guide(model.menu(), 3) },
                    capacity: 64,
                    paragraph: ParagraphStyle::label(),
                    text_color: GOLD,
                    font_size: ${ size(model.viewport(), model.page()).small }
                )
            }
            if ${ Control::Cell(1, 0).index(model.menu()).is_some() } {
                row (model, 1)
                row (model, 2)
            }
            if ${ model.page() == Page::Reward } {
                offer (model, 0)
                offer (model, 1)
                offer (model, 2)
            }
            if ${ Control::Last.index(model.menu()).is_some() } {
                Row (
                    width: Dimension::FULL,
                    height: ${ size(model.viewport(), model.page()).key }
                ) {
                    button (model, Control::Last)
                }
            }
        }
    }
}

#[compose]
pub(super) fn table(model: model!(Workshop)) -> Entity {
    ui! {
        Column (
            style: StylePreset::FILL,
            id: "marble_workshop",
            clip_children: true,
            align: AlignItems::Center,
            justify: JustifyContent::Center,
            bg_color: INK
        ) [
            Scene {
                model: model.clone(),
                guide: Default::default(),
            },
            super::motion::Motion::default(),
        ] {
            if ${ model.page() == Page::Play } {
                field (model)
                Text (
                    id: "marble_stage",
                    text: ${ words::title(model.menu()) },
                    top: 4,
                    left: ${ size(model.viewport(), model.page()).rack(model.menu().run.capacity()) },
                    width: ${ size(model.viewport(), model.page()).counter(model.menu().run.stage) },
                    height: ${ size(model.viewport(), model.page()).small * 3 / 2 + 1 },
                    capacity: 32,
                    paragraph: ParagraphStyle::label(),
                    text_color: WHITE,
                    font_size: ${ size(model.viewport(), model.page()).small }
                )
                Button (
                    id: "marble_pause",
                    top: 0,
                    left: ${ i32::from(model.viewport().0) - size(model.viewport(), model.page()).key },
                    size: ButtonSize::Custom,
                    width: ${ size(model.viewport(), model.page()).key },
                    height: ${ size(model.viewport(), model.page()).key },
                    normal_color: CLEAR,
                    pressed_color: CLEAR
                ) [
                    Trim {
                        model: model.clone(),
                        face: Face::Pause,
                    },
                ] on Tap { model.act(Command::Pause); }
            }
            if ${ model.page() != Page::Play } {
                menu (model)
            }
        } on SizeChanged {
            model
                .resize((
                    event.new.width.round().to_int().max(1) as u16,
                    event.new.height.round().to_int().max(1) as u16,
                ));
        }
    }
}
