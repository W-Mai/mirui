//! Describe what the selected socket will actually do. The second line
//! can be replaced by a cost or warning without hiding the activation.
use super::words::{Label, island};
use crate::core::i18n::{self, Locale, Phrase};
use crate::gallery::play::shell_town::{
    Fitting, Menu, Outfit, Page, Pair, SAIL_PRICE, TOOLS, TRIGGERS, Tip, Tool, Trigger, Weather,
};
use crate::tr;
use core::fmt::{self, Display};

pub(super) fn name(part: Fitting) -> Phrase {
    match part {
        Fitting::Trigger(t) => match t {
            Trigger::Ratchet => tr!(en:"Ratchet",zh:"齿轮"),
            Trigger::Wheel => tr!(en:"Turbine",zh:"水轮"),
            Trigger::Rudder => tr!(en:"Rudder",zh:"船舵"),
            Trigger::Hook => tr!(en:"Hook",zh:"打捞钩"),
            Trigger::Guard => tr!(en:"Guard",zh:"护甲"),
            Trigger::Bell => tr!(en:"Bell",zh:"船铃"),
        },
        Fitting::Tool(t) => match t {
            Tool::Fan => tr!(en:"Spikes",zh:"尖刺"),
            Tool::Coil => tr!(en:"Coil",zh:"电石"),
            Tool::Oil => tr!(en:"Oil pot",zh:"火油罐"),
            Tool::Raft => tr!(en:"Raft",zh:"木圈"),
            Tool::Barbs => tr!(en:"Barbs",zh:"刺壳"),
            Tool::Whistle => tr!(en:"Whistle",zh:"鱼哨"),
        },
    }
}
pub(super) fn weather(w: Weather) -> Phrase {
    match w {
        Weather::Current => tr!(en:"Crosscurrent",zh:"急流"),
        Weather::Moon => tr!(en:"Moonlit",zh:"月夜"),
        Weather::Squall => tr!(en:"Storm",zh:"雷雨"),
        Weather::Sun => tr!(en:"Clear",zh:"晴天"),
    }
}
pub(super) fn card(m: Menu, i: u8) -> Phrase {
    match m.page {
        Page::Sails => name(Fitting::Trigger(TRIGGERS[i as usize])),
        Page::Patterns => name(Fitting::Tool(TOOLS[i as usize])),
        Page::Passage if i == 0 => tr!(en:"Normal",zh:"普通"),
        Page::Passage => tr!(en:"Pursuit",zh:"追兵"),
        _ => name(m.outfit.offers.item(i)),
    }
}

#[derive(Clone, Copy)]
pub(super) enum Line {
    Effect(Pair),
    Replace(Fitting, bool),
    Balance(u16, u16),
    Landing(u16, u16),
    Limit(u16),
    Found(Phrase, u8),
    Guarantee(Phrase),
    Catch(u16, u8),
}

impl Display for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let zh = i18n::locale() == Locale::ZhCn;
        match *self {
            Self::Effect(pair) => {
                if pair.matched() {
                    return match pair.trigger{
                        Some(Trigger::Ratchet)=>tr!(en:"Every 3 hits, fire 3 spikes.",zh:"每打中3次，向3个敌人各射一根刺"),
                        Some(Trigger::Wheel)=>tr!(en:"In deep water, zap up to 4.",zh:"在深水里游，最多电到4个敌人"),
                        Some(Trigger::Rudder)=>tr!(en:"Dash or parry to set 3 fires.",zh:"冲刺或弹回火球，沿路留下3团火"),
                        Some(Trigger::Hook)=>tr!(en:"Grab a log to spin two rafts.",zh:"捡到木头，两个木圈绕着你转"),
                        Some(Trigger::Guard)=>tr!(en:"Block to strike twice.",zh:"挡住攻击，震伤周围的敌人两次"),
                        _=>tr!(en:"Two waves of fish every 4s.",zh:"每4秒，两群鱼从两边冲向敌人"),
                    }.fmt(f);
                }
                let trigger = match pair.trigger {
                    None => tr!(en:"Every 6s",zh:"每6秒"),
                    Some(Trigger::Ratchet) => tr!(en:"Every 3 hits",zh:"每打中3次"),
                    Some(Trigger::Wheel) => tr!(en:"In deep water",zh:"在深水区游泳时"),
                    Some(Trigger::Rudder) => tr!(en:"Dash or parry",zh:"冲刺或弹回火球时"),
                    Some(Trigger::Hook) => tr!(en:"Pick up a log",zh:"捡到木头时"),
                    Some(Trigger::Guard) => tr!(en:"Block a hit",zh:"挡住攻击时"),
                    Some(Trigger::Bell) => tr!(en:"Every 4s",zh:"每4秒"),
                };
                let tool = match pair.tool {
                    None => tr!(en:"fire a spike",zh:"射出一根刺" ),
                    Some(Tool::Fan) => tr!(en:"fire two spikes",zh:"射出两根刺"),
                    Some(Tool::Coil) => tr!(en:"zap two foes",zh:"电击两个敌人"),
                    Some(Tool::Oil) => tr!(en:"light a fire",zh:"留下一团火"),
                    Some(Tool::Raft) => tr!(en:"spin a raft",zh:"木圈绕着你转"),
                    Some(Tool::Barbs) => tr!(en:"hit nearby foes",zh:"震伤附近的敌人"),
                    Some(Tool::Whistle) => tr!(en:"call fish",zh:"叫来一群鱼"),
                };
                if zh {
                    if matches!(pair.trigger, None | Some(Trigger::Bell))
                        && pair.tool != Some(Tool::Raft)
                    {
                        write!(f, "{trigger}{tool}")
                    } else {
                        write!(f, "{trigger}，{tool}")
                    }
                } else if matches!(
                    pair.trigger,
                    Some(Trigger::Wheel | Trigger::Rudder | Trigger::Hook | Trigger::Guard)
                ) {
                    write!(f, "{trigger} → {tool}")
                } else {
                    write!(f, "{trigger}, {tool}")
                }
            }
            Self::Replace(p, keep) => {
                let old = name(p);
                match (zh, keep) {
                    (true, true) => write!(f, "换掉{old}"),
                    (true, false) => write!(f, "打完换回{old}"),
                    (false, true) => write!(f, "Replaces {old} until port."),
                    (false, false) => write!(f, "Back to {old} after battle."),
                }
            }
            Self::Balance(h, c) if zh => write!(f, "仓库 {h}   船上 {c}"),
            Self::Balance(h, c) => write!(f, "Port {h}   Cargo {c}"),
            Self::Landing(a, b) if zh => write!(f, "现在能带回{a}根，过关后能带{b}根"),
            Self::Landing(a, b) => write!(f, "Leave now {a}   After win {b}"),
            Self::Limit(n) if zh => write!(f, "仓库还能放 {n} 根"),
            Self::Limit(n) => write!(f, "Room for {n} more wood."),

            Self::Found(t, n) => write!(f, "{t}   {n}/6"),
            Self::Guarantee(t) if zh => write!(f, "第一关能选{t}"),
            Self::Guarantee(t) => write!(f, "{t} in the first pick."),
            Self::Catch(n, r) if zh => write!(f, "木材 {n}（含奖励 {r}）"),
            Self::Catch(n, r) => write!(f, "Wood {n} ({r} bonus)"),
        }
    }
}

pub(super) fn second(m: Menu) -> bool {
    let kit = m.outfit;
    let offers = kit.offers;
    match m.page {
        Page::Refit => {
            kit.tip != Tip::None
                || kit.rig.sides[offers.right as usize]
                    .replaced(offers.item(m.selection))
                    .is_some()
        }
        Page::Passage => m.selection != 0,
        Page::Sails => false,
        Page::Loadout => kit.rig.sides.iter().all(|p| *p != Pair::default()),
        Page::Hold => {
            m.home.landing(&m.trip, false) != m.home.landing(&m.trip, true)
                || m.trip.catch > m.home.landing(&m.trip, true)
        }
        Page::Patterns => true,
        _ => false,
    }
}

pub(super) fn lines(m: Menu, second: bool) -> Label {
    let kit = m.outfit;
    let o = kit.offers;
    let id = m.selection;
    match m.page {
        Page::Hold if !second => return Label::Deck(Line::Balance(m.home.timber, m.trip.catch)),
        Page::Hold if m.trip.catch > m.home.landing(&m.trip, true) => {
            return Label::Deck(Line::Limit(u16::MAX - m.home.timber));
        }
        Page::Hold => {
            return Label::Deck(Line::Landing(
                m.home.landing(&m.trip, false),
                m.home.landing(&m.trip, true),
            ));
        }
        Page::Refit if !second => return Label::Deck(Line::Effect(kit.preview(id))),
        Page::Refit if kit.tip == Tip::More && o.bundles == 0 => {
            tr!(en:"Need 2 more logs",zh:"还差两捆木头")
        }
        Page::Refit if matches!(kit.tip, Tip::More | Tip::Keep) => {
            tr!(en:"Need 1 more log",zh:"还差一捆木头")
        }
        Page::Refit => {
            if let Some(old) = kit.rig.sides[o.right as usize].replaced(o.item(id)) {
                return Label::Deck(Line::Replace(old, o.price() != 0));
            }
            tr!(en:"",zh:"")
        }
        Page::Loadout => {
            let [left, right] = kit.rig.sides;
            let slot = if second || left == Pair::default() {
                right
            } else {
                left
            };
            if slot == Pair::default() {
                tr!(en:"",zh:"")
            } else {
                return Label::Deck(Line::Effect(slot));
            }
        }
        Page::Passage if !second => {
            let next = Outfit::next_sea(m.trip);
            return Label::Next(
                island(next.route),
                weather(Weather::forecast(&m.home, &next)),
            );
        }
        Page::Passage if id == 0 => tr!(en:"",zh:""),
        Page::Passage => {
            tr!(en:"Elite urchins. Win 3 for +18.",zh:"前两关有精英海胆，连过3关多拿18根")
        }
        Page::Sails => {
            let n = (0..6).filter(|col| kit.rig.owns(id * 6 + col)).count() as u8;
            return Label::Deck(Line::Found(card(m, id), n));
        }
        Page::Patterns if !second => {
            return Label::Deck(Line::Effect(Pair::from_pattern(kit.pattern(id))));
        }
        Page::Patterns if !kit.rig.owns(kit.pattern(id)) => {
            tr!(en:"Beat the boss with this pair.",zh:"用这对配件打赢章鱼")
        }
        Page::Patterns if m.home.timber < SAIL_PRICE => {
            return Label::Count(
                tr!(en:"Wood needed",zh:"还差"),
                (SAIL_PRICE - m.home.timber).into(),
            );
        }
        _ => {
            return Label::Deck(Line::Guarantee(name(Fitting::Trigger(
                TRIGGERS[kit.group as usize],
            ))));
        }
    }
    .into()
}
