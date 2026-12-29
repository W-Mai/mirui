use super::art::{CYAN, DIM, INK, WHITE};
use super::controls::{choices, header, icon_key, key, more_choices, on_board};
use super::finish::{Action, Finish, Part};
use super::input::pool;
use super::layout::{dialog, layout, workshop};
use super::scene::Scene;
use super::words;
use crate::gallery::play::shell_town::{Page, Route, Town};
use crate::prelude::*;
use crate::ui::widgets::ParagraphStyle;

#[compose]
fn commands(model: model!(Town)) -> Entity {
    ui! {
        Row (
            height: ${ layout(model.viewport()).pane(model.page()).key },
            width: ${
                let l = layout(model.viewport()).pane(model.page());
                let m = model.menu();
                if workshop(m.page) && m.page != Page::Pier && Action::Secondary.resolve(m).is_none()
                {
                    Dimension::px(l.controls() * 3 / 4)
                } else {
                    Dimension::FULL
                }
            },
            column_gap: ${ layout(model.viewport()).pane(model.page()).gap }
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
                        let l = layout(model.viewport()).pane(model.page());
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
            if ${
                Action::Reward.resolve(model.menu()).is_some()
                    || (model.page() == Page::Landfall
                        && (model.menu().trip.leg < 2 || model.menu().ledger.buddy.is_some()))
            } {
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
                    height: ${ layout(model.viewport()).pane(model.page()).line() + 8 },
                    paragraph: ParagraphStyle::label(),
                    font_size: ${ layout(model.viewport()).pane(model.page()).title },
                    text_color: WHITE
                )
            }
            if ${
                model.page().postcard()
                    || matches!(model.page(), Page::Sea | Page::Hold | Page::Loadout)
                    || model.page() == Page::Haven
            } {
                View (width: Dimension::FULL, grow: 1) [
                    Finish {
                        model: model.clone(),
                        part: Part::Emblem,
                    },
                ]
            }
            if ${
                workshop(model.page())
                    || matches!(
                        model.page(), Page::Refit | Page::Passage | Page::Sails | Page::Patterns |
                        Page::Pause
                    )
            } {
                choices (model)
            }
            if ${ matches!(model.page(), Page::Sails | Page::Patterns | Page::Pause | Page::Refit) } {
                more_choices (model)
            }
            if ${
                !matches!(model.page(), Page::Sea | Page::Haven)
                    || (model.page() == Page::Sea && !model.hud().docked
                        && words::alert(model.hud()).is_some())
            } {
                Text (
                    id: "town_description",
                    text: ${
                        if matches!(model.page(), Page::Sea | Page::Haven) {
                            words::alert(model.hud()).unwrap_or(crate::tr!(en : "", zh : "")).into()
                        } else if model.page() == Page::Album {
                            words::album_note(model.menu())
                        } else {
                            words::detail(model.menu(), false)
                        }
                    },
                    capacity: 104,
                    width: Dimension::FULL,
                    height: ${
                        let l = layout(model.viewport()).pane(model.page());
                        match model.page() {
                            Page::Album => l.key - 8,
                            Page::Sea | Page::Haven | Page::Chart => l.line() + 4,
                            p if p.outfitting() && !words::second(model.menu()) => l.line() * 2,
                            _ => l.line(),
                        }
                    },
                    paragraph: ParagraphStyle::label(),
                    text_color: ${ if model.page() == Page::Chart { DIM } else { WHITE } },
                    font_size: ${ layout(model.viewport()).pane(model.page()).body }
                ) [
                    Finish {
                        model: model.clone(),
                        part: Part::Detail,
                    },
                ]
            }
            if ${ words::second(model.menu()) } {
                Text (
                    text: ${ words::detail(model.menu(), true) },
                    capacity: 104,
                    width: Dimension::FULL,
                    height: ${ layout(model.viewport()).pane(model.page()).line() },
                    paragraph: ParagraphStyle::label(),
                    text_color: CYAN,
                    font_size: ${ layout(model.viewport()).pane(model.page()).body }
                )
            }
            if ${
                match model.page() {
                    Page::Album => false,
                    Page::Sea => model.hud().docked,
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
                    || matches!(
                        model.page(), Page::Sea | Page::Chart | Page::Atlas | Page::Landfall |
                        Page::Haven
                    )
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
