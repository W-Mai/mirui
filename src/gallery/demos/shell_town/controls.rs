use super::art::{INK, WHITE};
use super::finish::{Action, Action::Fixed as ButtonFor, Finish, Part, card_action, key_ink};
use super::layout::{dialog, layout};
use super::words::{self, Label};
use crate::gallery::play::art::CLEAR;
use crate::gallery::play::shell_town::{Bounty, Cast, Command, Game, Meter, Page, Town};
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
                match action.resolve(m) {
                    Some(c) => words::action(m, c),
                    None => Label::from(crate::tr!(en : "", zh : "")),
                }
            },
            capacity: 64,
            size: ButtonSize::Custom,
            grow: 1,
            width: ${
                if matches!(action, Action::Secondary) && model.menu().docked {
                    Dimension::px(layout(model.viewport()).pane(model.page()).wallet() + 3)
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
            font_size: ${ layout(model.viewport()).pane(model.page()).body }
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
            column_gap: ${
                if matches!(action, Action::Primary) {
                    layout(model.viewport()).pane(model.page()).gap
                } else {
                    2
                }
            },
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
                    width: ${ layout(model.viewport()).pane(model.page()).mark() },
                    height: ${ layout(model.viewport()).pane(model.page()).mark() }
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
                    words::action(m, command)
                },
                capacity: 64,
                font_size: ${
                    let l = layout(model.viewport()).pane(model.page());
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
                let l = layout(model.viewport()).pane(model.page());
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
                    if timer {
                        Label::Time(status.seconds, status.skip)
                    } else {
                        Label::Logs(status.timber)
                    }
                },
                capacity: 32,
                left: ${
                    if timer && model.hud().skip {
                        0
                    } else {
                        layout(model.viewport()).pane(model.page()).hud_size() - 2
                    }
                },
                top: ${
                    let l = layout(model.viewport()).pane(model.page());
                    if model.page() != Page::Sea {
                        (l.top - l.hud_size()) / 2
                    } else if timer && model.hud().skip {
                        0
                    } else {
                        l.gap
                    }
                },
                width: ${
                    let l = layout(model.viewport()).pane(model.page());
                    if timer && model.hud().skip {
                        l.dial()
                    } else {
                        (if timer { l.dial() } else { l.wallet() }) - l.hud_size() - 2
                    }
                },
                height: ${
                    let l = layout(model.viewport()).pane(model.page());
                    if timer && model.hud().skip { l.top } else { l.hud_size() }
                },
                paragraph: ParagraphStyle::label(),
                text_color: ${ if timer && model.hud().skip { super::art::CYAN } else { WHITE } },
                font_size: ${ layout(model.viewport()).pane(model.page()).body }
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

fn uses_context(m: crate::gallery::play::shell_town::Menu) -> bool {
    on_board(m.page)
        || matches!(m.page, Page::Pier | Page::Chart)
        || (m.page == Page::Refit && !m.outfit.offers.more)
}

#[compose]
pub(super) fn header(model: model!(Town)) -> Entity {
    ui! {
        Row (
            left: ${
                let l = layout(model.viewport());
                l.w - l.pane(model.page()).w
            },
            top: 0,
            width: ${ layout(model.viewport()).pane(model.page()).w },
            height: ${ layout(model.viewport()).pane(model.page()).top },
            column_gap: ${ layout(model.viewport()).pane(model.page()).gap },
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
                    && (model.hud().order.job.is_some() || model.menu().ledger.active != 0
                        || model.hud().bounty != Bounty::None)
            } {
                View (
                    left: ${ layout(model.viewport()).pane(model.page()).gap },
                    top: ${
                        let l = layout(model.viewport()).pane(model.page());
                        l.top + 2
                    },
                    width: ${
                        let l = layout(model.viewport());
                        l.w - 2 * l.gap
                    },
                    height: ${ layout(model.viewport()).pane(model.page()).hud_size() }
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
                    && (model.menu().home.towns() == 0
                        || layout(model.viewport()).pane(model.page()).w >= 310)
            } {
                key (model, ButtonFor(Command::Book), "town_guide")
            }
            if ${ !matches!(model.page(), Page::Sea | Page::Haven) } {
                Row (
                    width: ${ layout(model.viewport()).pane(model.page()).nav_slot(model.page()) },
                    height: Dimension::FULL
                ) {
                    if ${ model.page() != Page::Found && Action::Previous.resolve(model.menu()).is_some() } {
                        icon_key (model, Action::Previous, "town_back")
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
                        let l = layout(model.viewport()).pane(model.page());
                        if on_board(model.page()) { l.body } else { l.title }
                    }
                )
            }
            if ${ !uses_context(model.menu()) } {
                counter (model, false, "town_materials")
            }
            if ${ uses_context(model.menu()) } {
                Row (
                    width: ${ layout(model.viewport()).pane(model.page()).nav_slot(model.page()) },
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
                    width: ${ layout(model.viewport()).pane(model.page()).top },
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
            text: ${
                let m = model.menu();
                match card_action(m, i) {
                    Command::Select(n) => Label::from(words::card(m, n)),
                    command => words::action(m, command),
                }
            },
            capacity: 32,
            size: ButtonSize::Custom,
            grow: 1,
            height: Dimension::FULL,
            align: AlignItems::Center,
            justify: JustifyContent::Center,
            padding: @(height, id(shell_town).width, id(shell_town).height) {
                let view = layout((
                    shell_town.width.round().to_int() as u16,
                    shell_town.height.round().to_int() as u16,
                ));
                let h = height.round().to_int();
                if h <= view.key {
                    Padding::ZERO
                } else {
                    Padding {
                        top: Dimension::px((h - view.line() - 6).max(0)),
                        ..Padding::ZERO
                    }
                }
            },
            normal_color: CLEAR,
            pressed_color: CLEAR,
            text_color: ${ key_ink(model.menu(), card_action(model.menu(), i)) },
            font_size: ${ layout(model.viewport()).pane(model.page()).body }
        ) [
            Finish {
                model: model.clone(),
                part: Part::Card(i),
            },
        ] on Tap { model.act(card_action(model.menu(), i)); }
    }
}

#[compose]
pub(super) fn choices(model: model!(Town)) -> Entity {
    ui! {
        Row (
            width: Dimension::FULL,
            height: ${
                let l = layout(model.viewport()).pane(model.page());
                if model.page() == Page::Pause { l.key } else { l.card }
            },
            container: true,
            column_gap: ${ layout(model.viewport()).pane(model.page()).gap }
        ) {
            card (model, 0, "town_card_0")
            card (model, 1, "town_card_1")
            if ${
                model.page() != Page::Passage
                    && (model.page() != Page::Forge || model.selection() < 3)
            } {
                card (model, 2, "town_card_2")
            }
        }
    }
}

#[compose]
pub(super) fn more_choices(model: model!(Town)) -> Entity {
    ui! {
        Row (
            width: Dimension::FULL,
            height: ${
                let l = layout(model.viewport()).pane(model.page());
                if matches!(model.page(), Page::Pause | Page::Refit) { l.key } else { l.card }
            },
            container: true,
            column_gap: ${ layout(model.viewport()).pane(model.page()).gap }
        ) {
            card (model, 3, "town_book")
            card (model, 4, "town_arcade")
            if ${ model.page() != Page::Refit } {
                card (model, 5, "town_retreat")
            }
        }
    }
}
