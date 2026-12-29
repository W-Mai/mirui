use super::art::{CYAN, DIM, INK, WHITE};
use super::controls::{choices, header, island, key};
use super::finish::{Action, Action::Fixed as ButtonFor, Finish, Part};
use super::input::pool;
use super::layout::{dialog, layout, workshop};
use super::scene::Scene;
use super::words;
use crate::gallery::play::shell_town::{Command, Notice, Page, Route, Town};
use crate::prelude::*;
use crate::ui::widgets::ParagraphStyle;

#[compose]
fn commands(model: model!(Town)) -> Entity {
    ui! {
        Row (
            height: ${ layout(model.viewport()).key },
            width: ${
                let l = layout(model.viewport());
                let m = model.menu();
                if m.page == Page::Sea {
                    Dimension::px(l.wallet() + 22)
                } else if workshop(m.page) && Action::Secondary.resolve(m).is_none() {
                    Dimension::px(l.controls() * 3 / 4)
                } else {
                    Dimension::FULL
                }
            },
            column_gap: ${ layout(model.viewport()).gap }
        ) {
            if ${ model.page() == Page::Chart } {
                Text (
                    text: ${
                        let m = model.menu();
                        words::island(Route::chart(&m.home)[m.selection as usize % 3])
                    },
                    capacity: 40,
                    grow: 1,
                    height: Dimension::FULL,
                    font_size: ${ layout(model.viewport()).title },
                    paragraph: ParagraphStyle::label(),
                    text_color: WHITE
                ) [
                    Finish {
                        model: model.clone(),
                        part: Part::Note,
                    },
                ]
            }
            if ${ Action::Secondary.resolve(model.menu()).is_some() } {
                key (model, Action::Secondary, "town_secondary")
            }
            if ${ model.page() == Page::Landfall && model.menu().home.can_rest(&model.menu().trip) } {
                key (model, ButtonFor(Command::Rest), "town_rest")
            }
            key (model, Action::Primary, "town_primary")
        }
    }
}

#[compose]
fn panel(model: model!(Town)) -> Entity {
    ui! {
        Column (
            left: ${ layout(model.viewport()).panel(model.page()).x },
            top: ${ layout(model.viewport()).panel(model.page()).y },
            width: ${ layout(model.viewport()).panel(model.page()).width },
            height: ${ layout(model.viewport()).panel(model.page()).height },
            padding: 4,
            align: AlignItems::Center,
            justify: JustifyContent::SpaceBetween
        ) [
            Finish {
                model: model.clone(),
                part: Part::Sheet,
            },
        ] {
            if ${ dialog(model.page()) } {
                Text (
                    text: ${ words::title(model.menu()) },
                    capacity: 66,
                    width: Dimension::FULL,
                    height: ${ layout(model.viewport()).line() + 8 },
                    paragraph: ParagraphStyle::label(),
                    font_size: ${ layout(model.viewport()).title },
                    text_color: WHITE
                )
            }
            if ${ dialog(model.page()) && model.page() != Page::Pause } {
                View (width: Dimension::FULL, grow: 1) [
                    Finish {
                        model: model.clone(),
                        part: Part::Emblem,
                    },
                ]
            }
            if ${ workshop(model.page()) } {
                choices (model)
            }
            if ${
                model.page() == Page::Sea
                    || (model.page() == Page::Haven && model.hud().notice == Notice::None)
            } {
                View (grow: 1)
            }
            if ${
                !matches!(model.page(), Page::Sea | Page::Haven)
                    || model.hud().notice != Notice::None
            } {
                Text (
                    id: "town_description",
                    text: ${
                        if matches!(model.page(), Page::Sea | Page::Haven) {
                            words::hint(model.hud())
                        } else {
                            words::detail(model.menu(), false)
                        }
                    },
                    capacity: 104,
                    width: Dimension::FULL,
                    height: ${
                        let l = layout(model.viewport());
                        l.line()
                            + if matches!(model.page(), Page::Sea | Page::Haven | Page::Chart) {
                                4
                            } else {
                                0
                            }
                    },
                    paragraph: ParagraphStyle::label(),
                    text_color: ${ if model.page() == Page::Chart { DIM } else { WHITE } },
                    font_size: ${ layout(model.viewport()).body }
                ) [
                    Finish {
                        model: model.clone(),
                        part: Part::Detail,
                    },
                ]
            }
            if ${ dialog(model.page()) } {
                Text (
                    text: ${ words::detail(model.menu(), true) },
                    capacity: 104,
                    width: Dimension::FULL,
                    height: ${ layout(model.viewport()).line() },
                    paragraph: ParagraphStyle::label(),
                    text_color: CYAN,
                    font_size: ${ layout(model.viewport()).body }
                )
            }
            if ${ model.page() == Page::Pause } {
                Row (
                    width: Dimension::FULL,
                    height: ${ layout(model.viewport()).key },
                    column_gap: ${ layout(model.viewport()).gap }
                ) {
                    key (model, ButtonFor(Command::Aid), "town_assist")
                    key (model, ButtonFor(Command::Sound), "town_sound")
                }
                Row (
                    width: Dimension::FULL,
                    height: ${ layout(model.viewport()).key },
                    column_gap: ${ layout(model.viewport()).gap }
                ) {
                    key (model, ButtonFor(Command::Book), "town_book")
                    key (model, ButtonFor(Command::Other), "town_retreat")
                }
            }
            if ${ model.page() != Page::Sea || (model.hud().skip && model.hud().notice == Notice::None) } {
                commands (model)
            }
        }
    }
}

#[compose]
pub(super) fn shell(model: model!(Town)) -> Entity {
    ui! {
        Column (
            style: StylePreset::FILL,
            id: "shell_town",
            clip_children: true,
            bg_color: INK
        ) [
            Scene { model: model.clone() },
            super::motion::Motion::default(),
        ] {
            if ${ model.page() == Page::Sea } {
                pool (model)
            }
            header (model)
            panel (model)
            if ${ model.page() == Page::Chart } {
                island (model, 0, "town_isle_0")
                island (model, 1, "town_isle_1")
                island (model, 2, "town_isle_2")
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
