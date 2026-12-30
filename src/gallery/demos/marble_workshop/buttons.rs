use super::art::*;
use super::layout::size;
use super::words;
use crate::gallery::play::art::CLEAR;
use crate::gallery::play::marble_workshop::{Choice, Command, Menu, Page, Workshop};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::*;
use crate::ui::theme::WidgetState;
use crate::ui::widgets::{ButtonSize, ParagraphStyle};

#[derive(Clone, Copy)]
pub(super) enum Face {
    Panel,
    Pause,
    Key(Key),
    Icon(u8),
    Fittings,
    Trophy,
}

/// Fixed rows serve every dialog. In particular, opening the chapter grid
/// does not construct another set of buttons, labels and gesture handlers.
#[derive(Clone, Copy)]
pub(super) enum Key {
    Cell(u8, u8),
    Offer(u8),
    Last,
}

impl Key {
    pub(super) fn index(self, m: Menu) -> Option<u8> {
        match self {
            Self::Offer(n) => (m.page == Page::Reward).then_some(n),
            Self::Last => matches!(
                m.page,
                Page::Choose | Page::Guide | Page::Lost | Page::Order | Page::Replace(_)
            )
            .then_some(m.count() - 1),
            Self::Cell(row, col) => match m.page {
                Page::Choose | Page::Next if col < 4 => Some(row * 4 + col),
                Page::Pause if row == 0 && col == 0 => Some(0),
                Page::Pause if row > 0 && col < 2 => Some(row * 2 - 1 + col),
                Page::Reset if row == 0 && col < 2 => Some(col),
                Page::Order | Page::Replace(_) if row == 0 && col < m.run.capacity() => Some(col),
                _ => None,
            },
        }
    }
    fn illustrated(self, m: Menu) -> bool {
        matches!(self, Self::Cell(..))
            && matches!(
                m.page,
                Page::Order | Page::Replace(_) | Page::Choose | Page::Next
            )
    }
}

#[component]
pub(super) struct Trim {
    pub(super) model: model!(Workshop),
    pub(super) face: Face,
}

fn lit(m: Menu, slot: u8) -> bool {
    m.enabled(slot) && (m.focus == slot || m.first == Some(slot))
}

fn ink(m: Menu, slot: u8) -> Color {
    if !m.enabled(slot) {
        WHITE.scale_alpha(152)
    } else if lit(m, slot) || m.page == Page::Reward {
        INK
    } else {
        WHITE
    }
}

#[view(component=Trim,name="MarbleWorkshopKey",priority=61)]
pub(super) fn skin(
    component: component!(),
    model: model!(component.model, watch(menu, viewport)),
    art: res!(Artwork),
    paint: paint!(),
) {
    let m = model.menu();
    let mut area = paint.rect();
    let transform = paint.transform();
    let pressed = paint.state() == WidgetState::Pressed;
    match component.face {
        Face::Panel => art.keys.cap(paint, 0, area, 255),
        Face::Key(key) => {
            let Some(slot) = key.index(m) else {
                return;
            };
            let active = m.enabled(slot);
            if active {
                let tile = if lit(m, slot) {
                    1
                } else if m.page == Page::Reward {
                    3
                } else {
                    2
                };
                art.keys.key(paint, tile);
            } else {
                art.keys.cap(paint, 2, area, 112);
            }
            if key.illustrated(m) {
                let mut p = PlayPainter::new(paint, transform);
                let alpha = if !active && m.page != Page::Order {
                    102
                } else {
                    255
                };
                let side = (area.h * 11 / 20).min(area.w * 2 / 3);
                let top = area.y + area.h / 12 + if pressed { f(2) } else { Fixed::ZERO };
                let icon = Rect::new(area.x + (area.w - side) / 2, top, side, side);
                if matches!(m.page, Page::Choose | Page::Next) {
                    art.pieces[slot as usize].overlay(&mut p, 3, icon, alpha);
                } else {
                    let ball = m.run.rack[slot as usize];
                    art.marble(&mut p, m.run.theme, ball, icon, alpha);
                    if m.run.upgraded(ball) {
                        art.hud.overlay(
                            &mut p,
                            7,
                            Rect::new(icon.x + side * 2 / 3, icon.y, side / 2, side / 2),
                            alpha,
                        );
                    }
                }
            }
        }
        Face::Fittings => {
            if m.page != Page::Order {
                return;
            }
            let mut p = PlayPainter::new(paint, transform);
            for (i, tile) in [3, 5, 4].into_iter().enumerate() {
                let alpha = if m.fittings()[i] > 0 { 255 } else { 116 };
                let x = area.x + area.w * i as i32 / 3;
                art.hud
                    .overlay(&mut p, tile, Rect::new(x, area.y, area.h, area.h), alpha);
            }
        }
        Face::Trophy | Face::Pause | Face::Icon(_) => {
            let mut p = PlayPainter::new(paint, transform);
            if pressed {
                area.y += f(2);
            }
            let side = area.w.min(area.h);
            let cx = area.x + area.w / 2;
            let cy = area.y + area.h / 2;
            let square = Rect::new(cx - side / 2, cy - side / 2, side, side);
            match component.face {
                Face::Trophy => art.hud.draw(&mut p, 10, square),
                Face::Pause => {
                    let s = side * 3 / 5;
                    art.hud
                        .draw(&mut p, 8, Rect::new(cx - s / 2, cy - s / 2 - f(3), s, s));
                }
                Face::Icon(i) if m.page == Page::Reward => {
                    let tile = match m.run.offers()[i as usize] {
                        Choice::Load(b) | Choice::Enhance(b) => (b as u8).saturating_sub(1),
                        Choice::Spring => 3,
                        Choice::Brake => 4,
                        Choice::Bank => 5,
                    };
                    art.hud.draw(&mut p, tile, square);
                    let marked = match m.run.offers()[i as usize] {
                        Choice::Enhance(_) => true,
                        Choice::Load(ball) => m.run.upgraded(ball),
                        _ => false,
                    };
                    if marked {
                        art.hud.draw(
                            &mut p,
                            7,
                            Rect::new(cx + side / 6, cy - side / 2, side / 2, side / 2),
                        );
                    }
                }
                _ => {}
            }
        }
    }
}

#[compose]
pub(super) fn button(model: model!(Workshop), key: Key) -> Entity {
    use crate::ui::layout::Padding;
    ui! {
        Button (
            text: ${
                let m = model.menu();
                words::action(m, key.index(m).unwrap_or(0))
            },
            capacity: 40,
            grow: 1,
            height: Dimension::FULL,
            size: ButtonSize::Custom,
            align: AlignItems::Center,
            justify: JustifyContent::Center,
            normal_color: CLEAR,
            pressed_color: CLEAR,
            style: ${
                let padding = if key.illustrated(model.menu()) {
                    Padding {
                        top: Dimension::percent(47),
                        ..Padding::ZERO
                    }
                } else {
                    Padding::ZERO
                };
                style!(padding : padding)
            },
            font_size: ${
                let l = size(model.viewport(), model.page());
                if key.illustrated(model.menu()) { l.small } else { l.body }
            },
            text_color: ${
                let m = model.menu();
                ink(m, key.index(m).unwrap_or(0))
            }
        ) [
            Trim {
                model: model.clone(),
                face: Face::Key(key),
            },
        ] on Tap {
            if let Some(i) = key.index(model.menu()) {
                model.act(Command::Select(i));
            }
        }
    }
}

#[compose]
pub(super) fn offer(model: model!(Workshop), slot: u8) -> Entity {
    ui! {
        Button (
            size: ButtonSize::Custom,
            width: Dimension::FULL,
            grow: 1,
            direction: FlexDirection::Row,
            align: AlignItems::Center,
            justify: JustifyContent::Center,
            column_gap: ${ size(model.viewport(), model.page()).gap },
            normal_color: CLEAR,
            pressed_color: CLEAR
        ) [
            Trim {
                model: model.clone(),
                face: Face::Key(Key::Offer(slot)),
            },
        ] {
            View (
                width: ${ size(model.viewport(), model.page()).key },
                height: ${ size(model.viewport(), model.page()).head }
            ) [
                Trim {
                    model: model.clone(),
                    face: Face::Icon(slot),
                },
            ]
            Column (
                width: ${ size(model.viewport(), model.page()).width * 2 / 3 },
                justify: JustifyContent::Center
            ) {
                Text (
                    text: ${ words::action(model.menu(), slot) },
                    capacity: 32,
                    paragraph: ParagraphStyle::label(),
                    text_color: INK,
                    font_size: ${ size(model.viewport(), model.page()).body }
                )
                Text (
                    text: ${ words::reward(model.menu(), slot) },
                    capacity: 48,
                    paragraph: ParagraphStyle::label(),
                    text_color: INK,
                    font_size: ${ size(model.viewport(), model.page()).small }
                )
            }
        } on Tap { model.act(Command::Select(slot)); }
    }
}
