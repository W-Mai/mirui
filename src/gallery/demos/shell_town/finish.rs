//! Slice the background behind the native hit target, label and focus state.
use super::art::*;
use super::layout::{Layout, dialog, layout};
use super::scene::port_id;
use super::words;
use crate::core::i18n::I18n;
use crate::gallery::play::art::inset;
use crate::gallery::play::paint::PlayPainter;
use crate::gallery::play::shell_town::{
    Bounty, Command, GEAR, Game, Menu, Page, Port, TRAIN_COST, Town,
};
use crate::prelude::*;
use crate::ui::theme::WidgetState;

#[derive(Clone, Copy)]
pub(super) enum Action {
    Fixed(Command),
    Primary,
    Secondary,
    Context,
    Reward,
    Previous,
}

#[derive(Clone, Copy)]
pub(super) enum Mark {
    Back = 64,
    Album,
    Route,
    Hint,
    Play,
    Pause,
    Wave,
    Moon,
    Swap,
    Built,
    Rank,
    EmptyRank,
}

impl Action {
    pub(super) fn mark(self, menu: Menu) -> Option<Mark> {
        match self {
            Self::Previous if self.resolve(menu) == Some(Command::Back) => Some(Mark::Back),
            Self::Fixed(Command::Back) => Some(Mark::Back),
            Self::Primary if menu.page == Page::Pier => Some(Mark::Play),
            Self::Context => match self.resolve(menu)? {
                Command::Journal => Some(Mark::Album),
                Command::Atlas => Some(Mark::Route),
                Command::Hint if menu.game != Game::Fishing => Some(Mark::Hint),
                _ => None,
            },
            _ => None,
        }
    }

    fn in_header(self, menu: Menu) -> bool {
        match self {
            Self::Context | Self::Previous | Self::Fixed(Command::Back) => true,
            Self::Fixed(_) => menu.page == Page::Haven,
            _ => false,
        }
    }

    pub fn resolve(self, menu: Menu) -> Option<Command> {
        use Command::*;
        Some(match self {
            Self::Fixed(c) => c,
            Self::Previous
                if menu.page == Page::Refit && menu.timed_out && !menu.outfit.offers.more =>
            {
                return None;
            }
            Self::Previous => Back,
            Self::Context => match menu.page {
                Page::Chart => Atlas,
                Page::Refit => More,
                Page::Pier => Journal,
                Page::Album if menu.ledger.companion(menu.selection).is_some() => Partner,
                Page::Pastime => Hint,
                _ => return None,
            },
            Self::Reward
                if menu.page == Page::Landfall
                    && menu.trip.leg < 2
                    && menu.trip.hearts < menu.home.max_hearts() =>
            {
                Rest
            }
            Self::Reward
                if menu.page == Page::Landfall
                    && menu.trip.leg == 2
                    && menu.ledger.trainee().is_some() =>
            {
                Train
            }
            Self::Reward if menu.page == Page::Prize && menu.game == Game::Fishing => Journal,
            Self::Reward => return None,
            Self::Primary if menu.page == Page::Guide => Next,
            Self::Primary if menu.docked => {
                if menu.order.job.is_some() {
                    Order
                } else {
                    Book
                }
            }
            Self::Primary if menu.page == Page::Sea => Tide,
            Self::Primary => Confirm,
            Self::Secondary => match menu.page {
                Page::Sea if menu.docked => Pier,
                Page::Pause if menu.can_fight => Tide,
                Page::Refit => Skip,
                Page::Hold if menu.can_fight => Tide,
                Page::Loadout if menu.outfit.rig.can_swap() => SwapTools,
                Page::Passage | Page::Sails | Page::Patterns => Other,
                Page::Chart if menu.home.towns() > 0 => Sails,
                Page::Haven => Claim,
                Page::Fleet if words::available(menu) => Upgrade,
                Page::Forge if menu.from_port => Next,
                Page::Landfall | Page::Retreat | Page::Guide | Page::Prize => Back,
                _ => return None,
            },
        })
    }
}

#[derive(Clone, Copy)]
pub(super) enum Part {
    Key(Action),
    Rail,
    Mark(Action),
    Detail,
    Card(u8),
    Wallet,
    Hearts,
    Dial,
    Pause,
    Note,
    Sheet,
    Emblem,
    Task,
}

#[component]
pub(super) struct Finish {
    pub model: model!(Town),
    pub part: Part,
}

fn skin(m: Menu, c: Command) -> Face {
    match c {
        Command::More if m.outfit.offers.bundles < 2 => Face::Muted,
        Command::Keep if m.outfit.offers.more => Face::Inset,
        Command::Keep if m.outfit.offers.keep => Face::Selected,
        Command::Confirm
            if m.page == Page::Refit && words::available(m) && m.outfit.offers.price() > 0 =>
        {
            Face::Gold
        }
        Command::Confirm if m.page == Page::Retreat => Face::Coral,
        Command::Partner if m.ledger.buddy == m.ledger.companion(m.selection) => Face::Inset,
        Command::Partner => Face::Launch,
        Command::Train if m.home.timber.saturating_add(m.trip.catch) >= TRAIN_COST => Face::Gold,
        Command::Train => Face::Muted,
        Command::Rest if m.home.can_rest(&m.trip) => Face::Gold,
        Command::Rest => Face::Muted,
        Command::Confirm if !words::available(m) => Face::Muted,
        Command::Confirm => Face::Launch,
        Command::Next if m.page != Page::Forge => Face::Launch,
        Command::Aid if m.home.assist => Face::Selected,
        Command::Sound if !m.home.quiet => Face::Selected,
        Command::Motion if !m.home.reduce_motion => Face::Selected,
        Command::Select(i) if m.selection == i => Face::Selected,
        Command::Select(_) => Face::Muted,
        Command::Book if m.docked => Face::Inset,
        Command::Other | Command::Back => Face::Navigation,
        Command::Pier if m.page != Page::Haven => Face::Violet,
        Command::Claim if m.collected > 0 => Face::Muted,
        Command::Claim if m.home.claimable() > 0 => Face::Gold,
        Command::Upgrade
            if m.home
                .upgrade_price(Port::ALL[m.selection as usize])
                .is_some_and(|price| m.home.timber >= price) =>
        {
            Face::Gold
        }
        Command::Upgrade => Face::Muted,
        _ => Face::Blue,
    }
}

pub(super) fn key_ink(m: Menu, c: Command) -> Color {
    if matches!(skin(m, c), Face::Launch | Face::Selected | Face::Gold) {
        INK
    } else {
        WHITE
    }
}

pub(super) fn card_action(m: Menu, i: u8) -> Command {
    // Share six hit targets between the album, refit and pause screens.
    match (m.page, i) {
        (Page::Pause, _) => [
            Command::Aid,
            Command::Sound,
            Command::Motion,
            Command::Book,
            Command::Pier,
            Command::Other,
        ][i as usize],
        (Page::Refit, 3) => Command::Side,
        (Page::Refit, 4) => Command::Keep,
        _ => Command::Select(slot(m, i)),
    }
}

fn slot(m: Menu, i: u8) -> u8 {
    if m.page == Page::Forge && m.selection >= 3 {
        (i + 3).min(4)
    } else if matches!(m.page, Page::Sails | Page::Patterns) {
        i
    } else {
        // The hidden second row is bound even on a three-card page.
        i % 3
    }
}

#[view(component=Finish,name="ShellTownFinish",priority=61)]
pub(super) fn finish_render(
    component: component!(),
    model: model!(component.model, watch(viewport, hud, menu, focus)),
    art: res!(Artwork),
    locale: res!(I18n),
    paint: paint!(),
) {
    let plan = layout(model.viewport).pane(model.page);
    let mut area = paint.rect();
    if matches!(component.part, Part::Emblem) && matches!(model.page, Page::Hold | Page::Loadout) {
        let (w, h) = (area.w.round().to_int(), area.h.round().to_int());
        if w >= 100 && h >= 48 {
            Frame::new(paint, &art, w, h, model.postcard_time()).inventory(model);
        }
        return;
    }
    if matches!(component.part, Part::Emblem) && model.page.postcard() {
        let (w, h) = (area.w.round().to_int(), area.h.round().to_int());
        if w >= 100 && h >= 54 {
            let mut card = Frame::new(paint, &art, w, h, model.postcard_time());
            card.postcard(model);
        }
        return;
    }
    let h = Fixed::from_int(plan.hud_size());
    let pressed = matches!(paint.state(), WidgetState::Pressed);
    let transform = paint.transform();
    let accent = model.focus;
    let m = model.menu();
    let mut highlight = false;
    let mut price = None;
    let trim = Fixed::from_int(plan.rail_gap());
    let token = match component.part {
        Part::Rail if !matches!(m.page, Page::Sea | Page::Haven) => Some(Face::Rail),
        Part::Key(Action::Reward)
            if m.page == Page::Landfall && Action::Reward.resolve(m).is_none() =>
        {
            None
        }
        Part::Key(action) => {
            let Some(c) = action.resolve(m) else { return };
            highlight = Some(c) == accent;
            if matches!(
                c,
                Command::Train
                    | Command::Rest
                    | Command::Confirm
                    | Command::Claim
                    | Command::Upgrade
            ) && let words::Label::Price(verb, amount) = words::action(m, c)
            {
                price = Some((verb.pick(locale.locale()), amount));
            }
            if action.in_header(m) {
                area.y += trim;
                area.h -= trim * 2;
                Some(if c == Command::Partner {
                    skin(m, c)
                } else {
                    Face::Navigation
                })
            } else {
                Some(skin(m, c))
            }
        }
        Part::Card(i) => {
            let c = card_action(m, i);
            highlight = accent == Some(c);
            Some(skin(m, c))
        }
        Part::Note => Some(Face::Inset),
        Part::Sheet if dialog(m.page) => Some(Face::Panel),
        Part::Detail if matches!(m.page, Page::Sea | Page::Haven | Page::Chart | Page::Atlas) => {
            Some(Face::Inset)
        }
        Part::Pause => {
            area.x = (area.x + (area.w - h) / 2).floor();
            area.y += Fixed::from_int(plan.gap);
            area.w = h;
            area.h = h;
            Some(Face::Navigation)
        }
        Part::Dial | Part::Wallet => {
            if model.page == Page::Sea
                && matches!(component.part, Part::Dial)
                && model.can_call_tide()
            {
                area.y += Fixed::ONE;
                area.h -= Fixed::ONE;
            } else if model.page == Page::Sea {
                area.h = h;
                area.y += Fixed::from_int(plan.gap);
            } else {
                area.y += trim;
                area.h -= trim * 2;
            }
            Some(Face::Counter)
        }
        _ => None,
    };
    if let Some(mut tile) = token {
        if pressed
            && !matches!(
                component.part,
                Part::Rail | Part::Sheet | Part::Note | Part::Detail
            )
        {
            let depth = Fixed::from_int(2);
            area.y += depth;
            area.h -= depth;
            tile = tile.pressed();
        }
        art.faces.cap(paint, tile as u8, area, 255);
    }
    let mut p = PlayPainter::new(paint, transform);
    let mx = area.x + area.w / 2;
    let my = area.y + area.h / 2;
    if highlight {
        p.border(inset(area, 3), GOLD, Fixed::from_int(2), Fixed::from_int(4));
    }
    if let Some((verb, amount)) = price {
        super::fittings::price(&mut p, &art, area, plan, verb, amount);
    }
    match component.part {
        Part::Mark(action) => {
            if let Some(mark) = action.mark(m) {
                art.marks.draw(&mut p, mark as u8, area);
            }
        }
        Part::Key(Action::Primary) if m.page == Page::Pier => {
            launch(&mut p, &art, area, plan, m.game)
        }
        Part::Card(i) if m.page == Page::Pause && i < 3 => {
            let c = card_action(m, i);
            let d = (area.w / 6).min(h * 2 / 3).floor();
            let at = Rect::new(area.x + Fixed::from_int(6), (my - d / 2).floor(), d, d);
            let checked = matches!(skin(m, c), Face::Selected);
            p.border(at, if checked { INK } else { DIM }, Fixed::ONE, Fixed::ZERO);
            if checked {
                art.tackle.draw(&mut p, 13, at);
            }
        }
        Part::Card(i) if m.page == Page::Refit && i >= 3 => {
            super::fittings::badges(&mut p, &art, area, plan, m, card_action(m, i))
        }
        Part::Card(i) if m.page != Page::Pause => choice(&mut p, &art, area, plan, &m, i),
        Part::Task => task(&mut p, &art, area, h, &m, model.hud().bounty),
        Part::Key(Action::Primary) if m.docked => {
            if let Some(job) = m.order.job {
                let d = (h * 4 / 5).min(area.w / 8);
                art.actors.draw(
                    &mut p,
                    contract_icon(job),
                    Rect::new(area.x + Fixed::from_int(4), my - d / 2, d, d),
                );
                art.marks.draw(
                    &mut p,
                    Mark::Swap as u8,
                    Rect::new(area.x + area.w - d - Fixed::from_int(5), my - d / 2, d, d),
                );
            } else {
                let d = h.min(area.w / 7).floor();
                art.marks.draw(
                    &mut p,
                    Mark::Album as u8,
                    Rect::new(area.x + area.w - d - Fixed::from_int(6), my - d / 2, d, d),
                );
            }
        }
        Part::Wallet => {
            art.actors.draw(
                &mut p,
                WOOD,
                Rect::new(area.x + Fixed::from_int(2), my - h / 2, h, h),
            );
            if m.page == Page::Sea && m.home.built != 0 && !m.high {
                let d = (area.w - Fixed::from_int(10)) / 3;
                let y = area.y + area.h;
                let gutter = Rect::new(
                    area.x + Fixed::from_int(2),
                    y - Fixed::from_int(2),
                    area.w - Fixed::from_int(4),
                    8,
                );
                p.fill(gutter, INK, Fixed::from_int(2));
                for i in 0..3 {
                    let ink = if i < i32::from(m.outfit.offers.bundles) {
                        GOLD
                    } else {
                        DIM.scale_alpha(74)
                    };
                    p.fill(
                        Rect::new(
                            area.x + Fixed::from_int(5) + d * i,
                            y,
                            d - Fixed::from_int(2),
                            4,
                        ),
                        ink,
                        Fixed::ONE,
                    );
                }
            }
        }
        // Keep the gap between departure and return inert, even on the
        // very next tap after healing or training.
        Part::Key(Action::Reward)
            if m.page == Page::Landfall && Action::Reward.resolve(m).is_none() =>
        {
            let count = i32::from(m.home.max_hearts());
            let side = (area.w / count).min(h);
            for i in 0..count {
                art.actors.draw(
                    &mut p,
                    HEART,
                    Rect::new(
                        (mx - side * count / 2 + side * i).floor(),
                        (my - side / 2).floor(),
                        side,
                        side,
                    ),
                );
            }
        }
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
            let d = (area.h * 3 / 4).floor();
            art.marks.draw(
                &mut p,
                Mark::Pause as u8,
                Rect::new((mx - d / 2).floor(), (my - d / 2).floor(), d, d),
            );
        }
        Part::Dial => {
            let mark = if model.sea.high {
                Mark::Moon
            } else {
                Mark::Wave
            };
            let d = (h * 4 / 5).floor();
            art.marks.draw(
                &mut p,
                mark as u8,
                Rect::new(
                    area.x + Fixed::from_int(4),
                    (area.y + (h - d) / 2).floor(),
                    d,
                    d,
                ),
            );
            if model.hud().ripple {
                let up = area.y + area.h - Fixed::from_int(4);
                for offset in [0, 1] {
                    p.fill(
                        Rect::new(
                            mx - h / 2 + Fixed::from_int(offset * 6),
                            up + Fixed::from_int(offset * 2),
                            h,
                            1,
                        ),
                        WHITE,
                        Fixed::ZERO,
                    );
                }
            }
        }
        _ => {}
    }
}

fn launch(p: &mut PlayPainter<'_, '_>, art: &Artwork, area: Rect, plan: Layout, game: Game) {
    let my = area.y + area.h / 2;
    let rim = (plan.key / 5).min(plan.gap + 4);
    let side = plan.launch_trim(area.w.round().to_int()) - rim;
    if side >= 12 {
        let size = Fixed::from_int(side);
        let edge = Fixed::from_int(rim);
        let y = (my - size / 2 - Fixed::ONE).floor();
        let left = Rect::new(area.x + edge, y, size, size);
        let right = Rect::new(area.x + area.w - edge - size, y, size, size);
        let ((a, first), (b, last)) = match game {
            Game::Market => ((&art.pier, 0), (&art.pier, 1)),
            Game::Fishing => ((&art.pier, 3), (&art.pier, 9)),
            Game::Beacon => ((&art.actors, BOAT), (&art.pier, 8)),
        };
        a.draw(p, first, left);
        b.draw(p, last, right);
    }
}

fn choice(p: &mut PlayPainter<'_, '_>, art: &Artwork, area: Rect, plan: Layout, m: &Menu, i: u8) {
    let mx = area.x + area.w / 2;
    let n = slot(*m, i);
    let side = (area.h - Fixed::from_int(plan.line() + 8)).min(area.w - Fixed::from_int(10));
    let box_area = Rect::new(mx - side / 2, area.y + Fixed::from_int(5), side, side);
    if m.page.outfitting() {
        super::fittings::card(p, art, area, box_area, *m, n);
    } else if m.page == Page::Pier {
        let stars = m.ledger.stars[n as usize];
        let prize = (m.ledger.ready | m.ledger.active) & (1 << n) != 0;
        let star = (side / 3).min(area.w / 6).min(Fixed::from_int(17)).floor();
        // Reserve the star and prize columns. Tall fishing rods used to
        // cross both badges on compact landscape screens.
        let start = if stars > 0 { star } else { Fixed::ZERO };
        let end = if prize { star } else { Fixed::ZERO };
        let d = side.min(area.w - Fixed::from_int(8) - start - end).floor();
        let x = mx - d / 2;
        let x = x.clamp(
            area.x + Fixed::from_int(4) + start,
            area.x + area.w - d - Fixed::from_int(4) - end,
        );
        let y = box_area.y + (side - d) / 2;
        art.pier
            .draw(p, n + 6, Rect::new(x.floor(), y.floor(), d, d));
        for i in 0..stars {
            art.pier.draw(
                p,
                0,
                Rect::new(
                    area.x + Fixed::from_int(4),
                    area.y + Fixed::from_int(4) + star * i32::from(i),
                    star,
                    star,
                ),
            );
        }
        if prize {
            let s = star;
            art.actors.draw(
                p,
                CHEST,
                Rect::new(
                    area.x + area.w - s - Fixed::from_int(4),
                    area.y + Fixed::from_int(5),
                    s,
                    s,
                ),
            );
        }
    } else if m.page == Page::Forge {
        let gear = GEAR[n as usize];
        let busy = m.home.has(gear);
        let locked = m.home.plans & gear.bit() == 0;
        art.actors
            .overlay(p, GEAR_BASE + n, box_area, if locked { 125 } else { 255 });
        if locked || busy {
            let stamp = side / 3;
            let badge = Rect::new(
                area.x + area.w - stamp - Fixed::from_int(8),
                area.y + Fixed::from_int(6),
                stamp,
                stamp,
            );
            if locked {
                art.actors.draw(p, LOCK, badge)
            } else {
                art.marks.draw(p, Mark::Built as u8, badge);
            }
        }
    } else {
        let closed = m.page == Page::Fleet && m.home.ports[n as usize] == 0;
        art.coasts
            .overlay(p, port_id(n), box_area, if closed { 120 } else { 255 });
        if m.page == Page::Fleet && !closed {
            if m.home.partner as u8 == n {
                let flag = (area.w / 4).min(area.h / 3);
                art.actors.draw(
                    p,
                    BOAT,
                    Rect::new(
                        area.x + Fixed::from_int(3),
                        area.y + Fixed::from_int(4),
                        flag,
                        flag,
                    ),
                );
            }
            let rank = m.home.rank[n as usize];
            let d = Fixed::from_int(if area.w >= 124 { 16 } else { 8 });
            for j in 0..3u8 {
                let x = area.x + area.w - d - Fixed::from_int(4);
                let y = area.y + Fixed::from_int(5) + (d + Fixed::ONE) * i32::from(j);
                let mark = if j < rank {
                    Mark::Rank
                } else {
                    Mark::EmptyRank
                };
                art.marks.draw(p, mark as u8, Rect::new(x, y, d, d));
            }
        }
        if closed {
            let stamp = side / 3;
            art.actors.draw(
                p,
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

fn task(
    p: &mut PlayPainter<'_, '_>,
    art: &Artwork,
    area: Rect,
    h: Fixed,
    m: &Menu,
    bounty: Bounty,
) {
    let my = area.y + area.h / 2;
    let mut x = area.x;
    let d = h * 4 / 5;
    if bounty != Bounty::None {
        let badge = Rect::new(area.x + area.w - h * 3 - area.h / 2, area.y, h * 3, h);
        art.faces.case(p, Face::Inset as u8, badge);
        let shield = Rect::new(badge.x + Fixed::from_int(2), my - d / 2, d, d);
        art.tackle.draw(p, 4, shield);
        if bounty == Bounty::Blocked {
            art.tackle
                .draw(p, 13, Rect::new(shield.x + d / 3, my - d / 3, d, d));
        }
        art.actors
            .draw(p, WOOD, Rect::new(badge.x + h, my - d / 2, d, d));
        art.tackle.draw(
            p,
            15,
            Rect::new(badge.x + h * 2 - Fixed::from_int(2), area.y, h, h),
        );
    }
    if let Some(job) = m.order.job {
        let badge = Rect::new(x, area.y, h * 3, h);
        art.faces.case(p, Face::Inset as u8, badge);
        art.actors.draw(
            p,
            contract_icon(job),
            Rect::new(x + Fixed::ONE, my - d / 2, d, d),
        );
        let quota = i32::from(job.quota());
        let step = (badge.w - h - Fixed::from_int(4)) / quota;
        for n in 0..quota {
            let at = x + h + step * n;
            let ink = if m.order.complete() {
                GOLD
            } else if n < i32::from(m.order.progress) {
                CYAN
            } else {
                DIM.scale_alpha(87)
            };
            p.fill(
                Rect::new(at, my - h / 8, step - Fixed::ONE, h / 4),
                ink,
                Fixed::ONE,
            );
        }
        x += badge.w + Fixed::from_int(2);
    }
    for i in 0..3 {
        if m.ledger.active & (1 << i) != 0 {
            p.fill(Rect::new(x, my - d / 2, d, d), INK.scale_alpha(218), d / 2);
            art.pier.draw(p, 6 + i, Rect::new(x, my - d / 2, d, d));
            x += d + Fixed::ONE;
        }
    }
}
