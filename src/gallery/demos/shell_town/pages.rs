use super::art::{CYAN, DIM, INK, WHITE};
use super::controls::{choices, header, icon_key, key, on_board};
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
                if m.page == Page::Sea && !m.docked {
                    Dimension::px(l.wallet() + 22)
                } else if workshop(m.page) && m.page != Page::Pier
                    && Action::Secondary.resolve(m).is_none()
                {
                    Dimension::px(l.controls() * 3 / 4)
                } else {
                    Dimension::FULL
                }
            },
            column_gap: ${ layout(model.viewport()).gap }
        ) {
            if ${ matches!(model.page(), Page::Chart | Page::Atlas) } {
                Text (
                    text: ${
                        let m = model.menu();
                        if m.page == Page::Atlas {
                            let r = Route::ALL[m.selection as usize];
                            words::Label::Areas(words::island(r), m.ledger.sealed(r).count_ones() as u8)
                        } else {
                            words::island(Route::chart(&m.home)[m.selection as usize % 3]).into()
                        }
                    },
                    capacity: 40,
                    grow: 1,
                    height: Dimension::FULL,
                    font_size: ${
                        let l = layout(model.viewport());
                        if model.page() == Page::Atlas { l.body } else { l.title }
                    },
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
            if ${ Action::Reward.resolve(model.menu()).is_some() } {
                key (model, Action::Reward, "town_rest")
            }
            icon_key (model, Action::Primary, "town_primary")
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
            bg_color: ${ if model.page() == Page::Album { INK } else { crate::gallery::play::art::CLEAR } },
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
            if ${
                model.page().postcard() || model.page() == Page::Sea
                    || (model.page() == Page::Haven && model.hud().notice == Notice::None)
            } {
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
                !matches!(model.page(), Page::Sea | Page::Haven)
                    || (model.hud().notice != Notice::None
                        && !(model.page() == Page::Sea && model.hud().docked))
            } {
                Text (
                    id: "town_description",
                    text: ${
                        if matches!(model.page(), Page::Sea | Page::Haven) {
                            words::hint(model.hud())
                        } else if model.page() == Page::Album {
                            words::album_note(model.menu())
                        } else {
                            words::detail(model.menu(), false)
                        }
                    },
                    capacity: 104,
                    width: Dimension::FULL,
                    height: ${
                        let l = layout(model.viewport());
                        match model.page() {
                            Page::Album => l.key - 8,
                            Page::Sea | Page::Haven | Page::Chart => l.line() + 4,
                            _ => l.line(),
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
            if ${ dialog(model.page()) || model.page() == Page::Fleet } {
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
                    key (model, ButtonFor(Command::Pier), "town_arcade")
                    key (model, ButtonFor(Command::Other), "town_retreat")
                }
            }
            if ${
                match model.page() {
                    Page::Album => false,
                    Page::Sea => {
                        model.hud().docked
                            || (model.hud().skip && model.hud().notice == Notice::None)
                    }
                    _ => true,
                }
            } {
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
            if ${
                on_board(model.page())
                    || matches!(model.page(), Page::Sea | Page::Chart | Page::Atlas)
            } {
                pool (model)
            }
            header (model)
            if ${ model.page() != Page::Pastime } {
                panel (model)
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
