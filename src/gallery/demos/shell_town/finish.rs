//! Slice the background behind the native hit target, label and focus state.
use super::art::*;
use super::layout::{dialog, layout};
use super::scene::port_id;
use super::words;
use crate::gallery::play::art::inset;
use crate::gallery::play::paint::PlayPainter;
use crate::gallery::play::shell_town::{Command, GEAR, GUIDE_PAGES, Menu, Page, Port, Town};
use crate::prelude::*;
use crate::ui::theme::WidgetState;

#[derive(Clone, Copy)]
pub(super) enum Action {
    Fixed(Command),
    Primary,
    Secondary,
}

impl Action {
    pub fn resolve(self, menu: Menu) -> Option<Command> {
        use Command::*;
        Some(match self {
            Self::Fixed(c) => c,
            Self::Primary if menu.page == Page::Guide => Next,
            Self::Primary if menu.page == Page::Sea => Tide,
            Self::Primary => Confirm,
            Self::Secondary => match menu.page {
                Page::Haven => Claim,
                Page::Fleet
                    if menu
                        .home
                        .upgrade_price(Port::ALL[menu.selection as usize])
                        .is_some() =>
                {
                    Upgrade
                }
                Page::Forge if menu.from_port => Next,
                Page::Landfall | Page::Retreat | Page::Guide => Back,
                _ => return None,
            },
        })
    }
}

#[derive(Clone, Copy)]
pub(super) enum Part {
    Key(Action),
    Detail,
    Card(u8),
    Wallet,
    Hearts,
    Dial,
    Pause,
    Head,
    Note,
    Sheet,
    Emblem,
}

#[component]
pub(super) struct Finish {
    pub model: model!(Town),
    pub part: Part,
}

fn skin(m: Menu, c: Command) -> u8 {
    match c {
        Command::Confirm if m.page == Page::Retreat => 8,
        Command::Rest if m.home.can_rest(&m.trip) => 6,
        Command::Rest => 3,
        Command::Confirm if !words::available(m) => 3,
        Command::Confirm | Command::Next if m.page != Page::Forge || c == Command::Confirm => 2,
        Command::Aid if m.home.assist => 2,
        Command::Sound if !m.home.quiet => 2,
        Command::Select(i) if m.selection == i => 4,
        Command::Select(_) => 3,
        Command::Other | Command::Back => 0,
        Command::Claim if m.home.claimable() > 0 => 6,
        Command::Upgrade
            if m.home
                .upgrade_price(Port::ALL[m.selection as usize])
                .is_some_and(|price| m.home.timber >= price) =>
        {
            6
        }
        _ => 1,
    }
}

pub(super) fn key_ink(m: Menu, c: Command) -> Color {
    if matches!(skin(m, c), 2 | 4 | 6) {
        INK
    } else {
        WHITE
    }
}

pub(super) fn slot(m: Menu, i: u8) -> u8 {
    if m.page == Page::Forge && m.selection >= 3 {
        (i + 3).min(4)
    } else {
        i
    }
}

#[view(component=Finish,name="ShellTownFinish",priority=61)]
pub(super) fn finish_render(
    component: component!(),
    model: model!(component.model, watch(viewport, hud, menu, focus)),
    art: res!(Artwork),
    paint: paint!(),
) {
    let plan = layout(model.viewport);
    let mut area = paint.rect();
    let h = Fixed::from_int(plan.hud_size());
    let pressed = matches!(paint.state(), WidgetState::Pressed);
    let transform = paint.transform();
    let accent = model.focus;
    let m = model.menu();
    let r = area;
    let mut highlight = false;
    if pressed {
        area.y += Fixed::from_int(2);
        area.h -= Fixed::from_int(2);
    }
    let token = match component.part {
        Part::Key(action) => {
            let Some(c) = action.resolve(m) else { return };
            highlight = Some(c) == accent;
            Some(skin(m, c))
        }
        Part::Card(i) => {
            let n = slot(m, i);
            Some(skin(m, Command::Select(n)))
        }
        Part::Note | Part::Head => Some(0),
        Part::Sheet if dialog(m.page) => Some(5),
        Part::Detail if matches!(m.page, Page::Sea | Page::Haven | Page::Chart) => Some(0),
        Part::Dial | Part::Wallet => {
            area.h = h;
            if model.page == Page::Sea {
                area.y += Fixed::from_int(plan.gap);
            } else {
                area.y += (r.h - h) / 2;
            }
            Some(0)
        }
        _ => None,
    };
    if let Some(tile) = token {
        art.faces
            .cap(paint, tile, area, if pressed { 218 } else { 255 });
    }
    let mut p = PlayPainter::new(paint, transform);
    let mx = area.x + area.w / 2;
    let my = area.y + area.h / 2;
    if highlight {
        p.border(inset(area, 3), GOLD, Fixed::from_int(2), Fixed::from_int(4));
    }
    match component.part {
        Part::Card(i) => {
            let n = slot(m, i);
            let side =
                (area.h - Fixed::from_int(plan.body as i32 + 10)).min(area.w - Fixed::from_int(10));
            let box_area = Rect::new(mx - side / 2, area.y + Fixed::from_int(4), side, side);
            if model.page == Page::Forge {
                let gear = GEAR[n as usize];
                let busy = model.home.has(gear);
                let locked = model.home.plans & gear.bit() == 0;
                art.actors.overlay(
                    &mut p,
                    GEAR_BASE + n,
                    box_area,
                    if locked { 125 } else { 255 },
                );
                if locked || busy {
                    let stamp = side / 3;
                    let badge = Rect::new(
                        area.x + area.w - stamp - Fixed::from_int(8),
                        area.y + Fixed::from_int(6),
                        stamp,
                        stamp,
                    );
                    if locked {
                        art.actors.draw(&mut p, LOCK, badge)
                    } else {
                        p.fill(badge, INK, stamp / 2);
                        p.fill(badge.inset_uniform(stamp / 4), GOLD, stamp / 4);
                    }
                }
            } else {
                let closed = model.page == Page::Fleet && model.home.ports[n as usize] == 0;
                art.coasts
                    .overlay(&mut p, port_id(n), box_area, if closed { 120 } else { 255 });
                if model.page == Page::Fleet && !closed {
                    let rank = model.home.rank[n as usize];
                    let d = (area.w / 14).min(Fixed::from_int(8));
                    for j in 0..3u8 {
                        let x = area.x + area.w - d * 2;
                        let y = area.y + d + (d * 3 / 2) * i32::from(j);
                        p.fill(
                            Rect::new(
                                x - Fixed::ONE,
                                y - Fixed::ONE,
                                d + Fixed::ONE * 2,
                                d + Fixed::ONE * 2,
                            ),
                            INK,
                            d,
                        );
                        p.fill(
                            Rect::new(x, y, d, d),
                            if j < rank {
                                GOLD
                            } else {
                                WHITE.scale_alpha(70)
                            },
                            d,
                        );
                    }
                }
                if closed {
                    let stamp = side / 3;
                    art.actors.draw(
                        &mut p,
                        LOCK,
                        Rect::new(
                            area.x + area.w - stamp - Fixed::from_int(6),
                            area.y + Fixed::from_int(4),
                            stamp,
                            stamp,
                        ),
                    );
                }
            }
        }
        Part::Wallet => art.actors.draw(
            &mut p,
            WOOD,
            Rect::new(area.x + Fixed::from_int(1), my - h / 2, h, h),
        ),
        Part::Hearts => {
            let count = i32::from(model.home.max_hearts());
            let side = ((area.w - Fixed::from_int(plan.gap)) / count).min(h);
            for i in 0..count {
                let target = Rect::new(
                    area.x + Fixed::from_int(plan.gap) + side * i,
                    area.y + Fixed::from_int(plan.gap) + (h - side) / 2,
                    side,
                    side,
                );
                let full = i < i32::from(model.trip.hearts);
                if !full {
                    p.fill(target.inset_uniform(Fixed::from_int(2)), INK, side / 2);
                }
                art.actors
                    .overlay(&mut p, HEART, target, if full { 255 } else { 74 });
            }
        }
        Part::Pause => {
            let side = h;
            let x = mx - side / 2;
            let y = area.y + Fixed::from_int(plan.gap);
            let button = Rect::new(x, y, side, side);
            p.fill(button, INK, side / 2);
            p.border(inset(button, 2), WHITE, Fixed::ONE, side / 2);
            for offset in [-3, 1] {
                p.fill(
                    Rect::new(mx + side * offset / 16, y + side / 4, side / 8, side / 2),
                    WHITE,
                    Fixed::ZERO,
                );
            }
        }
        Part::Dial => {
            let x = area.x + h / 2;
            let c = if model.sea.high { GOLD } else { CYAN };
            let side = h / 2;
            if model.sea.high {
                p.fill(
                    Rect::new(x - side / 2, my - side / 2, side, side),
                    GOLD,
                    side / 2,
                );
                p.fill(
                    Rect::new(x - side / 4, my - side * 2 / 3, side, side),
                    INK,
                    side / 2,
                );
            } else {
                for (i, y) in [2, 1, 0, -2, -3, -3, -2, -1, 0, 1, 1, 0].iter().enumerate() {
                    p.fill(
                        Rect::new(
                            x + side * (i as i32 - 5) / 11,
                            my + side * *y / 9,
                            side / 6,
                            side / 4,
                        ),
                        c,
                        Fixed::ZERO,
                    );
                }
                if model.can_call_tide() {
                    let half = area.w / 4;
                    p.fill(
                        Rect::new(mx - half, my + h / 2 - Fixed::from_int(3), half * 2, 2),
                        CYAN,
                        Fixed::ONE,
                    );
                }
            }
        }
        Part::Emblem => {
            let side = area.w.min(area.h);
            let badge = Rect::new(mx - side / 2, my - side / 2, side, side);
            match m.page {
                Page::Landfall if m.trip.leg == 2 => {
                    art.boss.region(&mut p, Rect::new(168, 144, 84, 84), badge)
                }
                Page::Landfall => art.actors.draw(&mut p, CHEST, badge),
                Page::Guide => {
                    let icon =
                        [WOOD, URCHIN, ROCK, FIRE, BOAT][(m.selection % GUIDE_PAGES) as usize];
                    art.actors.draw(&mut p, icon, badge);
                }
                _ => art.actors.draw(&mut p, BOAT, badge),
            }
        }
        _ => {}
    }
}
