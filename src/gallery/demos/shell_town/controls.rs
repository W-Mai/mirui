use super::art::{INK, WHITE};
use super::finish::{Action, Action::Fixed as ButtonFor, Finish, Part, key_ink, slot};
use super::layout::{dialog, layout};
use super::words::{self, Label};
use crate::gallery::play::art::CLEAR;
use crate::gallery::play::shell_town::{Cast, Command, Game, Meter, Page, Town};
use crate::prelude::*;
use crate::ui::layout::Padding;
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
            width: ${
                if matches!(action, Action::Secondary) && model.menu().docked {
                    Dimension::px(layout(model.viewport()).wallet() + 3)
                } else {
                    Dimension::Auto
                }
            },
            height: Dimension::FULL,
            align: AlignItems::Center,
            justify: JustifyContent::Center,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: ${
                let m = model.menu();
                key_ink(m, action.resolve(m).unwrap_or_default())
            },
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
pub(super) fn icon_key(model: model!(Town), action: Action, id: &'static str) -> Entity {
    ui! {
        Button (
            id: id,
            size: ButtonSize::Custom,
            grow: 1,
            height: Dimension::FULL,
            direction: FlexDirection::Row,
            align: AlignItems::Center,
            justify: JustifyContent::Center,
            column_gap: ${ if matches!(action, Action::Primary) { layout(model.viewport()).gap } else { 2 } },
            normal_color: CLEAR,
            pressed_color: CLEAR
        ) [
            Finish {
                model: model.clone(),
                part: Part::Key(action),
            },
        ] {
            if ${ action.mark(model.menu()).is_some() } {
                View (
                    width: ${ layout(model.viewport()).mark() },
                    height: ${ layout(model.viewport()).mark() }
                ) [
                    Finish {
                        model: model.clone(),
                        part: Part::Mark(action),
                    },
                ]
            }
            Text (
                text: ${
                    let m = model.menu();
                    let command = action.resolve(m).unwrap_or_default();
                    if m.docked && command == Command::Book {
                        words::hint(model.hud())
                    } else {
                        words::action(m, command)
                    }
                },
                capacity: 64,
                font_size: ${
                    let l = layout(model.viewport());
                    if matches!(action, Action::Primary) && model.page() == Page::Pier {
                        l.launch_font()
                    } else {
                        l.body
                    }
                },
                text_color: ${
                    let m = model.menu();
                    key_ink(m, action.resolve(m).unwrap_or_default())
                },
                paragraph: ParagraphStyle::label()
            )
        } on Tap {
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

pub(super) fn on_board(p: Page) -> bool {
    matches!(p, Page::Pastime | Page::Album)
}

#[compose]
pub(super) fn header(model: model!(Town)) -> Entity {
    ui! {
        Row (
            width: Dimension::FULL,
            height: ${ layout(model.viewport()).top },
            column_gap: ${ layout(model.viewport()).gap },
            padding: Padding::hv_px(4, 0),
            bg_color: ${ if matches!(model.page(), Page::Sea | Page::Haven) { CLEAR } else { INK } },
            align: AlignItems::Center,
            visible: ${ !dialog(model.page()) }
        ) [
            Finish {
                model: model.clone(),
                part: Part::Rail,
            },
        ] {
            if ${ model.page() == Page::Sea } {
                View (grow: 1, height: Dimension::FULL) [
                    Finish {
                        model: model.clone(),
                        part: Part::Hearts,
                    },
                ]
                counter (model, true, "town_tide")
            }
            if ${
                model.page() == Page::Sea && !model.hud().docked
                    && (model.hud().order.job.is_some() || model.menu().ledger.active != 0)
            } {
                View (
                    left: ${ layout(model.viewport()).gap },
                    top: ${
                        let l = layout(model.viewport());
                        l.hud_size() + l.gap + 2
                    },
                    width: ${ layout(model.viewport()).hud_size() * 6 },
                    height: ${ layout(model.viewport()).hud_size() }
                ) [
                    Finish {
                        model: model.clone(),
                        part: Part::Task,
                    },
                ]
            }
            if ${ model.page() == Page::Haven } {
                key (model, ButtonFor(Command::Pier), "town_dock")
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
                Row (
                    width: ${ layout(model.viewport()).nav_slot(model.page()) },
                    height: Dimension::FULL
                ) {
                    if ${ model.page() != Page::Found } {
                        icon_key (model, ButtonFor(Command::Back), "town_back")
                    }
                }
                Text (
                    text: ${
                        if on_board(model.page()) {
                            words::activity(model.menu(), model.meter())
                        } else {
                            words::title(model.menu()).into()
                        }
                    },
                    capacity: 64,
                    grow: 1,
                    height: Dimension::FULL,
                    paragraph: ParagraphStyle::label(),
                    text_color: ${
                        match model.meter() {
                            Meter::Rod(Cast::Bite, ..) => super::art::GOLD,
                            Meter::Rod(Cast::Reeling, _, danger, tight) if danger || tight => super::art::RED,
                            _ => WHITE,
                        }
                    },
                    font_size: ${
                        let l = layout(model.viewport());
                        if on_board(model.page()) { l.body } else { l.title }
                    }
                )
            }
            if ${ !on_board(model.page()) && !matches!(model.page(), Page::Pier | Page::Chart) } {
                counter (model, false, "town_materials")
            }
            if ${ on_board(model.page()) || matches!(model.page(), Page::Pier | Page::Chart) } {
                Row (
                    width: ${ layout(model.viewport()).nav_slot(model.page()) },
                    height: Dimension::FULL
                ) {
                    if ${
                        Action::Context.resolve(model.menu()).is_some()
                            && (model.page() != Page::Pastime || model.menu().game != Game::Fishing
                                || matches!(model.meter(), Meter::Rod(Cast::Ready,..)))
                    } {
                        icon_key (model, Action::Context, "town_context")
                    }
                }
            }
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
            text: ${ words::card(model.menu(), slot(model.menu(), i)) },
            capacity: 32,
            size: ButtonSize::Custom,
            grow: 1,
            height: Dimension::FULL,
            align: AlignItems::Center,
            justify: JustifyContent::Center,
            padding: @(id(shell_town).width, id(shell_town).height) {
                let plan = layout((
                    shell_town.width.round().to_int() as u16,
                    shell_town.height.round().to_int() as u16,
                ));
                Padding {
                    top: Dimension::px(plan.card - plan.line() - 6),
                    ..Padding::ZERO
                }
            },
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: ${ key_ink(model.menu(), Command::Select(slot(model.menu(), i))) },
            font_size: ${ layout(model.viewport()).body }
        ) [
            Finish {
                model: model.clone(),
                part: Part::Card(i),
            },
        ] on Tap {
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
