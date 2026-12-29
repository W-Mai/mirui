use super::art::{INK, WHITE};
use super::finish::{Action, Action::Fixed as ButtonFor, Finish, Part, key_ink, slot};
use super::layout::{dialog, layout};
use super::words::{self, Label};
use crate::gallery::play::art::CLEAR;
use crate::gallery::play::shell_town::{Command, Page, Town};
use crate::prelude::*;
use crate::ui::widgets::{ButtonSize, ParagraphStyle};

#[compose]
pub(super) fn key(model: model!(Town), action: Action, id: &'static str) -> Entity {
    ui! {
        Button (
            id: id,
            text: ${
                let m = model.menu();
                words::action(m, action.resolve(m).unwrap_or_default())
            },
            capacity: 64,
            size: ButtonSize::Custom,
            grow: 1,
            height: Dimension::FULL,
            align: AlignItems::Center,
            justify: JustifyContent::Center,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: ${
                let m = model.menu();
                key_ink(m, action.resolve(m).unwrap_or_default())
            },
            pressed_text_color: INK,
            font_size: ${ layout(model.viewport()).body }
        ) [
            Finish {
                model: model.clone(),
                part: Part::Key(action),
            },
        ] on Tap {
            let active = action.resolve(model.menu());
            if let Some(command) = active {
                model.act(command);
            }
        }
    }
}

#[compose]
fn counter(model: model!(Town), timer: bool, id: &'static str) -> Entity {
    ui! {
        Button (
            id: id,
            size: ButtonSize::Custom,
            width: ${
                let l = layout(model.viewport());
                if timer { l.dial() } else { l.wallet() }
            },
            height: Dimension::FULL,
            normal_color: CLEAR,
            pressed_color: CLEAR
        ) [
            Finish {
                model: model.clone(),
                part: if timer { Part::Dial } else { Part::Wallet },
            },
        ] {
            Text (
                text: ${
                    let status = model.hud();
                    if timer { Label::Time(status.seconds) } else { Label::Logs(status.timber) }
                },
                capacity: 8,
                left: ${ layout(model.viewport()).hud_size() - 2 },
                top: ${
                    let l = layout(model.viewport());
                    if model.page() == Page::Sea { l.gap } else { (l.top - l.hud_size()) / 2 }
                },
                width: ${
                    let l = layout(model.viewport());
                    (if timer { l.dial() } else { l.wallet() }) - l.hud_size() - 2
                },
                height: ${ layout(model.viewport()).hud_size() },
                paragraph: ParagraphStyle::label(),
                text_color: WHITE,
                font_size: ${ layout(model.viewport()).body }
            )
        } on Tap {
            if timer {
                if model.hud().skip {
                    model.act(Command::Tide);
                }
            } else if model.page() == Page::Sea || model.page() == Page::Haven {
                model.act(Command::Forge);
            }
        }
    }
}

#[compose]
pub(super) fn header(model: model!(Town)) -> Entity {
    ui! {
        Row (
            width: Dimension::FULL,
            height: ${ layout(model.viewport()).top },
            column_gap: ${ layout(model.viewport()).gap },
            bg_color: ${ if matches!(model.page(), Page::Sea | Page::Haven) { CLEAR } else { INK } },
            align: AlignItems::Center,
            visible: ${ !dialog(model.page()) }
        ) {
            if ${ model.page() == Page::Sea } {
                View (grow: 1, height: Dimension::FULL) [
                    Finish {
                        model: model.clone(),
                        part: Part::Hearts,
                    },
                ]
                counter (model, true, "town_tide")
            }
            if ${ model.page() == Page::Haven } {
                Text (
                    text: ${ words::title(model.menu()) },
                    capacity: 36,
                    width: ${ layout(model.viewport()).wallet() + 6 },
                    height: ${ layout(model.viewport()).hud_size() + 4 },
                    paragraph: ParagraphStyle::label(),
                    text_color: WHITE,
                    font_size: ${ layout(model.viewport()).body }
                ) [
                    Finish {
                        model: model.clone(),
                        part: Part::Head,
                    },
                ]
                key (model, ButtonFor(Command::Forge), "town_shop")
            }
            if ${ model.page() == Page::Haven && model.menu().home.towns() > 0 } {
                key (model, ButtonFor(Command::Fleet), "town_fleet")
            }
            if ${
                model.page() == Page::Haven
                    && (model.menu().home.towns() == 0 || layout(model.viewport()).w >= 310)
            } {
                key (model, ButtonFor(Command::Book), "town_guide")
            }
            if ${ !matches!(model.page(), Page::Sea | Page::Haven) } {
                Row (width: ${ layout(model.viewport()).wallet() - 8 }, height: Dimension::FULL) {
                    if ${ model.page() != Page::Found } {
                        key (model, ButtonFor(Command::Back), "town_back")
                    }
                }
                Text (
                    text: ${ words::title(model.menu()) },
                    capacity: 48,
                    grow: 1,
                    height: Dimension::FULL,
                    paragraph: ParagraphStyle::label(),
                    text_color: WHITE,
                    font_size: ${ layout(model.viewport()).title }
                )
            }
            counter (model, false, "town_materials")
            if ${ model.page() == Page::Sea } {
                Button (
                    id: "town_pause",
                    size: ButtonSize::Custom,
                    width: ${ layout(model.viewport()).top },
                    height: Dimension::FULL,
                    normal_color: CLEAR,
                    pressed_color: CLEAR
                ) [
                    Finish {
                        model: model.clone(),
                        part: Part::Pause,
                    },
                ] on Tap { model.act(Command::Back); }
            }
        }
    }
}

#[compose]
fn card(model: model!(Town), i: u8, id: &'static str) -> Entity {
    ui! {
        Button (
            id: id,
            size: ButtonSize::Custom,
            grow: 1,
            height: Dimension::FULL,
            normal_color: CLEAR,
            pressed_color: CLEAR
        ) [
            Finish {
                model: model.clone(),
                part: Part::Card(i),
            },
        ] {
            Text (
                text: ${ words::card(model.menu(), slot(model.menu(), i)) },
                capacity: 32,
                left: 0,
                top: ${
                    let l = layout(model.viewport());
                    l.card - l.line() - 3
                },
                width: Dimension::FULL,
                height: ${ layout(model.viewport()).line() },
                text_color: ${ key_ink(model.menu(), Command::Select(slot(model.menu(), i))) },
                paragraph: ParagraphStyle::label(),
                font_size: ${ layout(model.viewport()).body }
            )
        } on Tap {
            let chosen = slot(model.menu(), i);
            model.act(Command::Select(chosen));
        }
    }
}

#[compose]
pub(super) fn choices(model: model!(Town)) -> Entity {
    ui! {
        Row (
            width: Dimension::FULL,
            height: ${ layout(model.viewport()).card },
            column_gap: ${ layout(model.viewport()).gap }
        ) {
            card (model, 0, "town_card_0")
            card (model, 1, "town_card_1")
            if ${ model.page() != Page::Forge || model.selection() < 3 } {
                card (model, 2, "town_card_2")
            }
        }
    }
}

#[compose]
pub(super) fn island(model: model!(Town), i: usize, id: &'static str) -> Entity {
    ui! {
        Button (
            id: id,
            size: ButtonSize::Custom,
            left: ${ layout(model.viewport()).chart(i).left },
            top: ${ layout(model.viewport()).chart(i).top },
            width: ${ layout(model.viewport()).chart(i).side },
            height: ${ layout(model.viewport()).chart(i).side },
            normal_color: CLEAR,
            pressed_color: Color::rgba(255, 248, 202, 68),
            border_radius: 22
        ) on Tap { model.act(Command::Select(i as u8)); }
    }
}
