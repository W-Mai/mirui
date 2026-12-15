use super::catalog::search_icon;
use super::choices::choice;
use super::consoles::{Platform, console};
use super::data::{Page, Snapshot};
use super::input::{PaneScope, SelectionTarget};
use super::list_layout::first;
use super::model::DisplayState;
use super::pixel::{Scenery, Stage::Search, art};
use super::style::*;
use super::widgets::{caption, label, paragraph, shadow, text_block};
use crate::prelude::*;
use crate::types::Transform;
use crate::ui::widgets::TextAlign::{Center, Start};

const DECK_PEEK: Fixed = Fixed::from_ratio(14, 100);
const DECK_FULL: Fixed = Fixed::from_ratio(86, 100);
const DECK_MIN_SCALE: Fixed = Fixed::from_ratio(44, 100);

fn sheet_transform(expansion: Fixed, height: Fixed) -> Transform {
    let scale = DECK_MIN_SCALE + (Fixed::ONE - DECK_MIN_SCALE) * expansion;
    Transform::translate(Fixed::ZERO, (scale - Fixed::ONE) * height * DECK_FULL / 2)
        .compose(&Transform::scale(scale, scale))
}

fn sheet_share(expansion: Fixed) -> Fixed {
    DECK_PEEK + (DECK_FULL - DECK_PEEK) * expansion
}

#[compose]
pub(super) fn lobby(view: &Snapshot, state: model!(DisplayState), metrics: Metrics) -> Entity {
    let mut mode = view.clone();
    mode.page = Page::Mode;
    mode.network_only = false;
    ui! {
        Column (grow: 1, min_height: 0, container: true) {
            walk [false, true].into_iter() with actions {
                Column (
                    width: Dimension::FULL,
                    top: 0,
                    height: ${
                        Dimension::Percent(
                            sheet_share(
                                if actions { state.motion().deck } else { Fixed::ONE - state.motion().deck },
                            ) * Fixed::from_int(100),
                        )
                    },
                    transform: ${
                        Transform::translate(
                            Fixed::ZERO,
                            if actions {
                                state.deck_height() * sheet_share(Fixed::ONE - state.motion().deck)
                            } else {
                                Fixed::ZERO
                            },
                        )
                    },
                    shrink: 0,
                    min_height: 0,
                    clip_children: true
                ) {
                    Column (
                        width: Dimension::FULL,
                        height: @(height as deck_height) { deck_height * DECK_FULL },
                        top: 0,
                        transform: ${
                            sheet_transform(
                                if actions { state.motion().deck } else { Fixed::ONE - state.motion().deck },
                                state.deck_height(),
                            )
                        },
                        shrink: 0,
                        gap: metrics.gap,
                        padding: Padding::all(metrics.gap)
                    ) [
                        PaneScope(if actions { Page::Mode } else { Page::Lobby }),
                    ] {
                        if actions {
                            label ("仅组网 / 选择游戏", metrics.body, SECONDARY, Start)
                            choice (&mode, state, metrics)
                        } else {
                            label ("附近正在玩的伙伴", metrics.title, FOREGROUND, Start)
                            discovery_status (state, metrics)
                            rooms (view, state, metrics)
                        }
                    } on Tap { state.expand_discovery(actions); }
                }
            }
        } on SizeChanged { state.set_deck_height(event.new.height); }
    }
}

#[compose]
fn discovery_status(state: model!(DisplayState), metrics: Metrics) -> Entity {
    ui! {
        caption (${ state.status() }, SECONDARY, metrics.small, Start, LABEL_LEADING)
    }
}

#[compose]
pub(super) fn rooms(view: &Snapshot, state: model!(DisplayState), metrics: Metrics) -> Entity {
    ui! {
        Column (grow: 1, min_height: 0) [
            Scenery::Ridge,
        ] {
            rows (view, state, metrics, true)
        }
    }
}

#[compose]
pub(super) fn games(view: &Snapshot, state: model!(DisplayState), metrics: Metrics) -> Entity {
    ui! {
        Row (grow: 1, min_height: 0, gap: metrics.gap) [
            Scenery::Ridge,
        ] {
            Column (grow: 46, min_width: 0, min_height: 0) {
                rows (view, state, metrics, false)
            }
            Column (grow: 54, min_width: 0, min_height: 0, gap: metrics.gap) {
                Column (
                    grow: 1,
                    min_height: 0,
                    bg_color: PANEL,
                    container: true,
                    clip_children: true
                ) {
                    walk ${ core::iter::once(state.selected_platform()) } with platform by platform {
                        console (platform)
                    }
                }
                preview_title (state, metrics)
            }
        }
    }
}

#[compose]
fn preview_title(state: model!(DisplayState), metrics: Metrics) -> Entity {
    ui! {
        Text (
            text: ${ state.selected_title() },
            frame: (Dimension::FULL, metrics.preview_title_height()),
            min_width: 0,
            shrink: 0,
            font: font(metrics.title),
            font_size: metrics.title,
            text_color: FOREGROUND,
            bg_color: BACKGROUND,
            paragraph: paragraph(Center, 2)
        ) [
            FONT_PAINT,
        ]
    }
}

#[compose]
pub(super) fn rows(
    view: &Snapshot,
    state: model!(DisplayState),
    metrics: Metrics,
    has_signal: bool,
) -> Entity {
    let view = view.clone();
    let total = if has_signal {
        view.rooms.len()
    } else {
        view.entries.len()
    };
    ui! {
        Column (grow: 1, min_height: 0, gap: metrics.gap) {
            if ${
                if has_signal {
                    !state.rooms_visible() || total == 0
                } else {
                    state.presentation().entries_empty
                }
            } {
                Column (grow: 1, min_height: 0) {
                    Column (
                        grow: 1,
                        min_height: 0,
                        bg_color: PANEL,
                        padding: Padding::all(metrics.inset),
                        justify: JustifyContent::Center,
                        gap: metrics.gap
                    ) {
                        if has_signal {
                            art (state, Search, if metrics.compact { 48 } else { 88 })
                            label (
                                "正在搜索附近的房间",
                                metrics.title,
                                FOREGROUND,
                                Center
                            )
                            Text (
                                "请好友先创建房间，并把两台掌机放近一些",
                                frame: (Dimension::FULL, Dimension::Content),
                                font: font(metrics.small),
                                font_size: metrics.small,
                                text_color: SECONDARY,
                                paragraph: paragraph(Center, 2)
                            ) [
                                FONT_PAINT,
                            ]
                        } else {
                            Row (
                                frame: (96, 48),
                                shrink: 0,
                                gap: metrics.gap,
                                style: StylePreset::CENTER
                            ) {
                                search_icon (32)
                                View (frame: (32, 48), shrink: 0) [
                                    super::pixel::ActorAnchor(Search),
                                ]
                            }
                            label ("没有匹配的游戏", metrics.body, SECONDARY, Center)
                        }
                    }
                    shadow (metrics)
                }
            } else {
                Column (grow: 1, min_height: 0, gap: metrics.gap) {
                    walk ${
                        let rows = if has_signal { 4 } else { state.list_layout().rows() };
                        let start = first(state.selected(), total, rows);
                        start..(start + rows).min(total)
                    } with index by index {
                        list_row (&view, state, index, metrics, has_signal)
                    }
                }
            }
        } on SizeChanged {
            if !has_signal {
                state
                    .list_layout()
                    .resize(event.new.height, metrics.library_row_min_height(), metrics.gap);
            }
        }
    }
}

#[compose]
fn list_row(
    view: &Snapshot,
    state: model!(DisplayState),
    index: usize,
    metrics: Metrics,
    has_signal: bool,
) -> Entity {
    let platform = Platform::from_id(
        super::launcher::PLATFORMS[if has_signal {
            0
        } else {
            view.entries[index].platform
        }]
        .1,
    );
    let (title, detail, available, strength) = if has_signal {
        let row = &view.rooms[index];
        (
            row.name.as_str(),
            row.detail.as_str(),
            row.available,
            row.signal,
        )
    } else {
        let row = &view.entries[index];
        (row.name.as_str(), row.detail.as_str(), true, 0)
    };
    ui! {
        Column (
            grow: 1,
            min_height: if has_signal { metrics.row_min_height() } else { metrics.library_row_min_height() },
            max_height: if has_signal {
                metrics.row_height()
            } else {
                metrics.library_row_height().max(metrics.library_row_min_height())
            },
            min_width: 0,
            transform: ${ state.card_motion().card_transform(index) }
        ) {
            Row (
                grow: 1,
                min_height: 0,
                padding: metrics.row_padding(),
                gap: metrics.gap,
                bg_color: ${ state.card_motion().card_color(index) },
                align: AlignItems::Center
            ) [
                SelectionTarget {
                    index,
                    scope: has_signal.then_some(Page::Rooms),
                },
            ] {
                View (
                    frame: (metrics.rail_width(), Dimension::FULL),
                    shrink: 0,
                    bg_color: ${ if available && state.selected() == index { ACCENT } else { DIVIDER } }
                )
                if !has_signal {
                    View (frame: 24, shrink: 0) {
                        console (platform)
                    }
                }
                Column (grow: 1, min_width: 0, justify: JustifyContent::Center) {
                    row_label (
                        title,
                        if has_signal { metrics.row_title } else { 24 },
                        if available { FOREGROUND } else { DISABLED }
                    )
                    if has_signal || view.page == Page::Candidates || view.entries[index].directory {
                        row_label (
                            detail,
                            metrics.row_detail,
                            if available { SECONDARY } else { DISABLED }
                        )
                    }
                }
                if ${ !has_signal && state.entry_favorite(index) } {
                    Image (
                        src: path!(
                            M 8 0 H 12 V 4 H 20 V 8 H 16 V 12 H 18 V 20 H 12 V 16 H 8 V 20 H 2 V 12 H 4 V 8 H
                            0 V 4 H 8 Z
                        ),
                        viewbox: 20,
                        frame: 12,
                        shrink: 0,
                        color: WARNING
                    )
                }
                View (width: Dimension::percent(18), min_width: 32, shrink: 0)
                if has_signal {
                    View (frame: (30, if metrics.compact { 26 } else { 30 }), shrink: 0) [
                        super::pixel::SignalSprite {
                            state: state.clone(),
                            index,
                            strength,
                            available,
                        },
                    ]
                }
            }
                on HoverChanged(super::input::hover::callback(state, index))
                on Tap {
                    if has_signal {
                        state.choose_room(index);
                    } else {
                        state.activate(index);
                    }
                }
            shadow (metrics)
        }
    }
}

#[compose]
fn row_label(value: &str, size: u16, color: ColorToken) -> Entity {
    ui! {
        text_block (value, color, size, Start, ROW_LEADING, 1)
    }
}
