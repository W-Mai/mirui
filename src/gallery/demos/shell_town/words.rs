use super::captions::{self, Line};
use crate::core::i18n::{self, Locale, Phrase};
use crate::gallery::play::shell_town::{
    Build, Cast, Command, Companion, FREIGHT, GEAR, GUIDE_PAGES, Game, Gear, HZ, Home, Hud, Job,
    Menu, Meter, Notice, Page, Port, REST_COST, Route, TRAIN_COST,
};
use crate::tr;
use core::fmt::{self, Display};

#[derive(Clone, Copy)]
pub(super) enum Label {
    Words(Phrase),
    Deck(Line),
    Count(Phrase, u32),
    Time(u16, bool),
    Logs(u16),
    Price(Phrase, u16),
    Goal(Job),
    Missing(u8),
    Support(Port, u16, Option<u16>),
    Leg(u32, u16),
    Record(u32, u16),
    Hearts(u8, u8),
    Fish(Phrase, u16),
    Score(u16, u8),
    Fraction(Phrase, u16, u16),
    Order(u16, u16, u8),
    Lamps(u8, u8, u16),
    Task(Job, u8, bool),
    Next(Phrase, Phrase),
    Areas(Phrase, u8),
}

impl From<Phrase> for Label {
    fn from(p: Phrase) -> Self {
        Self::Words(p)
    }
}

impl Display for Label {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Words(p) => p.fmt(f),
            Self::Deck(line) => line.fmt(f),
            // Leave space for the wood icon on the button.
            Self::Price(action, cost) => write!(f, "{action}      {cost}"),
            Self::Missing(n) => match i18n::locale() {
                Locale::ZhCn => write!(f, "还差{n}枚印记"),
                _ if *n == 1 => f.write_str("Need 1 seal"),
                _ => write!(f, "Need {n} seals"),
            },
            Self::Goal(job) => {
                let n = job.quota();
                match (i18n::locale(), job) {
                    (Locale::ZhCn, Job::Timber) => write!(f, "捡够{n}根木材"),
                    (Locale::ZhCn, Job::Escort) => write!(f, "打败{n}个敌人"),
                    (Locale::ZhCn, Job::Guard) => write!(f, "挡住{n}次攻击"),
                    (Locale::ZhCn, Job::Rescue) => write!(f, "救起{n}名船员"),
                    (_, Job::Timber) => write!(f, "Collect {n} wood"),
                    (_, Job::Escort) => write!(f, "Defeat {n} enemies"),
                    (_, Job::Guard) => write!(f, "Block {n} hits"),
                    (_, Job::Rescue) => write!(f, "Save {n} sailor"),
                }
            }
            Self::Support(site, current, next) => {
                let effect = match site {
                    Port::Fishery => tr!(en:"Wood on return",zh:"回港奖励"),
                    Port::Mill => tr!(en:"Ship reload",zh:"小船开炮间隔"),
                    Port::Beacon => tr!(en:"Block time",zh:"格挡时间"),
                };
                let amount = |f: &mut fmt::Formatter<'_>, value: u16| {
                    if *site == Port::Fishery {
                        write!(f, "{value}")
                    } else {
                        write!(f, "{}.{:02}", value / HZ, value % HZ * 100 / HZ)
                    }
                };
                write!(f, "{effect} ")?;
                amount(f, *current)?;
                if let Some(value) = next {
                    f.write_str(" → ")?;
                    amount(f, *value)?;
                }
                if *site != Port::Fishery {
                    write!(f, " {}", tr!(en:"s",zh:"秒"))?;
                }
                Ok(())
            }
            Self::Task(job, got, show_reward) => {
                write!(f, "{}  {got}/{}", job_name(*job), job.quota())?;
                if *show_reward {
                    write!(f, "  ·  {} +{FREIGHT}", tr!(en:"Wood",zh:"木材"))?;
                }
                Ok(())
            }
            Self::Areas(p, n) => write!(f, "{p}  {n}/4"),
            Self::Next(a, b) => write!(f, "{a} · {b}"),
            Self::Count(p, n) => write!(f, "{p} {n}"),
            Self::Fish(name, cm) => write!(f, "{name}  {cm} cm"),
            Self::Score(points, chain) => write!(
                f,
                "{} {points}  ·  {} ×{chain}",
                tr!(en:"Shells",zh:"海货"),
                tr!(en:"Chain",zh:"连消")
            ),
            Self::Fraction(p, a, b) => write!(f, "{p}  {a}/{b}"),
            Self::Order(a, b, n) => write!(
                f,
                "{} {a}/{b}   {} {n}",
                tr!(en:"Goal",zh:"收集"),
                tr!(en:"Left",zh:"剩余步数")
            ),
            Self::Lamps(a, b, n) => write!(
                f,
                "{} {a}/{b}   {} {n}",
                tr!(en:"Lit",zh:"亮灯"),
                tr!(en:"Turns",zh:"转动")
            ),
            Self::Logs(n) => write!(f, "{n}"),
            Self::Time(s, true) => write!(
                f,
                "     {:02}:{:02}\n{}",
                s / 60,
                s % 60,
                tr!(en:"Fight now",zh:"提前开战")
            ),
            Self::Time(s, false) => write!(f, "{:02}:{:02}", s / 60, s % 60),
            Self::Leg(n, wood) => match i18n::locale() {
                Locale::ZhCn => write!(f, "第 {n} 关  ·  木材 {wood}"),
                _ => write!(f, "Tide {n}  ·  Wood {wood}"),
            },
            Self::Record(0, saved) => match i18n::locale() {
                Locale::ZhCn => write!(f, "救起 {saved} 人"),
                _ => write!(f, "Crew rescued {saved}"),
            },
            Self::Record(n, saved) => match i18n::locale() {
                Locale::ZhCn => write!(f, "第 {n} 关 · 救起 {saved} 人"),
                _ => write!(f, "Best {n} · Saved {saved}"),
            },
            Self::Hearts(n, max) => write!(f, "{} {n}/{max}", tr!(en:"HP",zh:"生命")),
        }
    }
}

fn equipment(gear: Gear) -> Phrase {
    match gear {
        Gear::Cannon => tr!(en:"Cannon",zh:"海胆炮"),
        Gear::Net => tr!(en:"Net",zh:"收集网"),
        Gear::Sail => tr!(en:"Sail",zh:"冲浪帆"),
        Gear::Lamp => tr!(en:"Lamp",zh:"水母灯"),
        Gear::Mallet => tr!(en:"Mallet",zh:"鲸骨槌"),
    }
}

fn port(site: Port) -> Phrase {
    match site {
        Port::Fishery => tr!(en:"Fishery",zh:"渔港"),
        Port::Mill => tr!(en:"Mill",zh:"风车港"),
        Port::Beacon => tr!(en:"Beacon",zh:"灯塔港"),
    }
}

pub(super) fn island(route: Route) -> Phrase {
    match route {
        Route::Shoal => tr!(en:"Sandbar",zh:"白沙洲"),
        Route::Mill => tr!(en:"Mill Cay",zh:"风车岛"),
        Route::Cove => tr!(en:"Jelly Bay",zh:"水母湾"),
        Route::Caldera => tr!(en:"Caldera",zh:"火山岛"),
        Route::Fjord => tr!(en:"Ice Floe",zh:"浮冰湾"),
        Route::Wreck => tr!(en:"Wreck",zh:"沉船礁"),
        Route::Temple => tr!(en:"Ruins",zh:"海底遗迹"),
        Route::Mangrove => tr!(en:"Mangrove",zh:"红树林"),
    }
}

fn job_name(job: Job) -> Phrase {
    match job {
        Job::Timber => tr!(en:"Get wood",zh:"捡木头"),
        Job::Escort => tr!(en:"Defeat foes",zh:"打败敌人"),
        Job::Guard => tr!(en:"Block hits",zh:"挡住攻击"),
        Job::Rescue => tr!(en:"Save crew",zh:"救起船员"),
    }
}

pub(super) fn title(m: Menu) -> Phrase {
    match m.page {
        Page::Sea => island(m.trip.route),
        Page::Hold => tr!(en:"Cargo",zh:"木材"),
        Page::Loadout => tr!(en:"My gear",zh:"我的配件"),
        Page::Refit if m.outfit.offers.more => tr!(en:"More gear",zh:"更多配件"),
        Page::Refit => tr!(en:"Pick gear",zh:"选择配件"),
        Page::Sails => tr!(en:"Sails",zh:"船帆"),
        Page::Patterns => tr!(en:"Patterns",zh:"船帆图案"),
        Page::Passage => tr!(en:"Next route",zh:"选择航线"),
        Page::Atlas => tr!(en:"Route log",zh:"航线图"),
        Page::Pier => tr!(en:"The pier",zh:"码头"),
        Page::Pastime => game(m.game),
        Page::Album => tr!(en:"Catch log",zh:"图鉴"),
        Page::Prize if m.receipt.stars == 0 => match m.game {
            Game::Fishing => tr!(en:"It got away",zh:"鱼跑了"),
            _ => tr!(en:"Out of moves",zh:"步数用完了"),
        },
        Page::Prize if m.receipt.personal_best => tr!(en:"New record!",zh:"新纪录"),
        Page::Prize => match m.game {
            Game::Fishing => tr!(en:"Caught!",zh:"钓到了"),
            Game::Market => tr!(en:"Order filled",zh:"过关"),
            Game::Beacon => tr!(en:"Boat home safe",zh:"船到岸了"),
        },
        Page::Forge => tr!(en:"Workshop",zh:"工坊"),
        Page::Haven if m.home.towns() == 0 => tr!(en:"Camp",zh:"营地"),
        Page::Haven => tr!(en:"Port",zh:"港口"),
        Page::Chart => tr!(en:"Sea chart",zh:"航海图"),
        Page::Found => tr!(en:"Choose a port",zh:"选港口"),
        Page::Fleet => tr!(en:"Ports",zh:"港口加成"),
        Page::Guide => {
            let lessons: [Phrase; GUIDE_PAGES as usize] = [
                tr!(en:"Low tide",zh:"捡木头"),
                tr!(en:"Brace",zh:"格挡和反击"),
                tr!(en:"Reefs",zh:"礁石"),
                tr!(en:"The octopus",zh:"打章鱼"),
                tr!(en:"Build a port",zh:"建港口"),
                tr!(en:"Orders",zh:"任务"),
                tr!(en:"Parts",zh:"配件"),
                tr!(en:"Wood",zh:"木材"),
                tr!(en:"Early start",zh:"提前开战"),
                tr!(en:"Sails",zh:"船帆"),
            ];
            lessons[(m.selection % GUIDE_PAGES) as usize]
        }
        Page::Landfall if m.trip.leg == 2 => port(m.home.berth),
        Page::Landfall => island(m.trip.route),
        Page::Wreck => tr!(en:"Washed ashore",zh:"没过关"),
        Page::Pause => tr!(en:"Shell Town",zh:"壳上小镇"),
        Page::Retreat => tr!(en:"Turn back?",zh:"现在回港？"),
    }
}

// Routine events already have sprites, sounds and counters. Only put a
// banner over the steering area for a blocked action or a live hazard.
pub(super) fn alert(h: Hud) -> Option<Phrase> {
    Some(match h.notice {
        Notice::Island => tr!(en:"Rock ahead",zh:"前面有礁石"),
        Notice::Shoal => tr!(en:"Surf sail needed",zh:"需要冲浪帆"),
        Notice::Cracked => tr!(en:"Counter to break the rock",zh:"反击能撞碎这块石头"),
        Notice::Squall => tr!(en:"Lightning!",zh:"小心闪电"),
        _ => return None,
    })
}

pub(super) fn second(m: Menu) -> bool {
    match m.page {
        Page::Wreck => false,
        Page::Pause => m.order.job.is_some() || m.home.record > 0 || m.home.rescues > 0,
        Page::Landfall => {
            m.home.landing(&m.trip, true) < m.trip.catch
                || m.outfit.new_sails > 0
                || (m.trip.leg == 2 && m.ledger.buddy.is_some())
                || m.trip.hearts < m.home.max_hearts()
        }
        Page::Retreat => m.outfit.rig.filled() && m.trip.catch > 0,
        Page::Prize => m.receipt.stars != 0,
        Page::Fleet | Page::Guide => true,
        page if page.outfitting() => captions::second(m),
        _ => false,
    }
}

pub(super) fn card(m: Menu, i: u8) -> Phrase {
    if m.page.outfitting() {
        captions::card(m, i)
    } else if m.page == Page::Pier {
        game(Game::ALL[i as usize])
    } else if m.page == Page::Forge {
        equipment(GEAR[i as usize])
    } else {
        port(Port::ALL[i as usize])
    }
}

pub(super) fn available(m: Menu) -> bool {
    match m.page {
        Page::Refit => m.outfit.offers.price() <= m.outfit.offers.bundles,
        Page::Patterns => {
            m.outfit.rig.owns(m.outfit.pattern(m.selection))
                && m.home.timber >= crate::gallery::play::shell_town::SAIL_PRICE
        }
        Page::Forge => !matches!(
            m.home.offer(GEAR[m.selection as usize], m.trip.catch),
            Build::Locked | Build::Short(_)
        ),
        Page::Atlas => {
            let route = Route::ALL[m.selection as usize];
            m.ledger.surveyed(route) || Route::chart(&m.home).contains(&route)
        }
        Page::Fleet => m.home.ports[m.selection as usize] != 0,
        _ => true,
    }
}

pub(super) fn action(m: Menu, c: Command) -> Label {
    use Command::*;
    match c {
        Atlas => tr!(en:"Routes",zh:"航线"),
        Order => {
            return m.order.job.map_or_else(
                || tr!(en:"Sail",zh:"出海").into(),
                |j| Label::Task(j, m.order.progress, m.page == Page::Pause),
            );
        }
        Pier => tr!(en:"Pier",zh:"码头"),
        Journal => tr!(en:"Log",zh:"图鉴"),
        Partner if m.ledger.buddy == m.ledger.companion(m.selection) => tr!(en:"Rest",zh:"休息"),
        Partner => tr!(en:"Join",zh:"带上"),
        Train => {
            let wood = m.home.timber.saturating_add(m.trip.catch);
            return if wood >= TRAIN_COST {
                Label::Price(tr!(en:"Train",zh:"训练"), TRAIN_COST)
            } else {
                Label::Price(tr!(en:"Need",zh:"还差"), TRAIN_COST - wood)
            };
        }
        Hint if m.game == Game::Fishing => fishing_spot(m.spot),
        Hint => tr!(en:"Hint",zh:"提示"),
        Aid => tr!(en:"Assist",zh:"辅助"),
        Sound => tr!(en:"Sound",zh:"音效"),
        Motion => tr!(en:"Motion",zh:"动效"),
        Book => tr!(en:"Guide",zh:"玩法"),
        Other if matches!(m.page, Page::Sails | Page::Patterns) => tr!(en:"No sail",zh:"不用船帆"),
        Other if m.page == Page::Passage => tr!(en:"Dock",zh:"回港"),
        Other => tr!(en:"Retreat",zh:"提前回港"),
        Next if m.page == Page::Forge && m.selection >= 3 => tr!(en:"Basics",zh:"基础"),
        Next if m.page == Page::Forge => tr!(en:"Plans",zh:"图纸"),
        Next if m.selection + 1 == GUIDE_PAGES => tr!(en:"Done",zh:"完成"),
        Next => tr!(en:"Next",zh:"下一页"),
        Claim if m.collected > 0 => {
            return Label::Count(tr!(en:"Wood +",zh:"木材 +"), m.collected.into());
        }
        Claim if m.home.claimable() > 0 => {
            return Label::Price(tr!(en:"Collect",zh:"领取"), m.home.claimable());
        }
        Upgrade => {
            let Some(price) = m.home.upgrade_price(Port::ALL[m.selection as usize]) else {
                return tr!(en:"Max level",zh:"已满级").into();
            };
            return if price > m.home.timber {
                Label::Price(tr!(en:"Need",zh:"还差"), price - m.home.timber)
            } else {
                Label::Price(tr!(en:"Upgrade",zh:"升级"), price)
            };
        }
        Rest if !m.home.can_rest(&m.trip) => tr!(en:"Low wood",zh:"木材不足"),
        Rest => return Label::Price(tr!(en:"Heal",zh:"回血"), REST_COST),
        Claim => tr!(en:"To sea",zh:"赶海"),
        Fleet => tr!(en:"Ports",zh:"港口"),
        Forge => tr!(en:"Gear",zh:"工坊"),
        Tide => tr!(en:"Fight now",zh:"提前开战"),
        Side if m.outfit.offers.right => tr!(en:"Right",zh:"装在右边"),
        Side => tr!(en:"Left",zh:"装在左边"),
        Keep => tr!(en:"Till port",zh:"留到回港"),
        More => tr!(en:"More",zh:"更多配件"),
        Skip => tr!(en:"Skip",zh:"跳过"),
        Loadout => tr!(en:"Gear",zh:"配件"),
        SwapTools if m.outfit.rig.sides.iter().any(|p| p.tool.is_none()) => {
            tr!(en:"Move tool",zh:"移到另一边")
        }
        SwapTools => tr!(en:"Swap tools",zh:"交换工具"),
        Sails => tr!(en:"Sails",zh:"船帆"),
        Select(i) => card(m, i),
        Back => match m.page {
            Page::Retreat => tr!(en:"Keep going",zh:"继续"),
            Page::Landfall => tr!(en:"Dock",zh:"回港"),
            _ => tr!(en:"Back",zh:"返回"),
        },
        Confirm => match m.page {
            Page::Refit if m.outfit.offers.more && m.outfit.offers.bundles < 3 => {
                tr!(en:"Need 1 log",zh:"还差一捆")
            }
            Page::Refit if m.outfit.offers.price() == 0 => tr!(en:"Equip",zh:"装上"),
            Page::Refit => {
                return Label::Price(tr!(en:"Equip",zh:"装上"), m.outfit.offers.price().into());
            }
            Page::Hold => tr!(en:"Resume",zh:"继续"),
            Page::Passage => tr!(en:"Set sail",zh:"出海"),
            Page::Loadout => tr!(en:"Done",zh:"完成"),
            Page::Sails => tr!(en:"View patterns",zh:"看图案"),
            Page::Patterns if !m.outfit.rig.owns(m.outfit.pattern(m.selection)) => {
                tr!(en:"Not earned",zh:"未解锁")
            }
            Page::Patterns if !available(m) => tr!(en:"Need wood",zh:"木材不足"),
            Page::Patterns => {
                return Label::Price(
                    tr!(en:"Use sail",zh:"用这面帆"),
                    crate::gallery::play::shell_town::SAIL_PRICE,
                );
            }
            Page::Pier => tr!(en:"Play",zh:"开始"),
            Page::Prize => tr!(en:"Again",zh:"再玩一次"),
            Page::Pastime | Page::Album => tr!(en:"Back",zh:"返回"),
            Page::Sea | Page::Pause => tr!(en:"Resume",zh:"继续"),
            Page::Atlas if !available(m) => {
                return Label::Missing(
                    4 - m
                        .ledger
                        .sealed(Route::ALL[m.selection as usize])
                        .count_ones() as u8,
                );
            }
            Page::Atlas | Page::Chart if m.outfit.chosen > 0 => {
                return Label::Price(
                    tr!(en:"Sail",zh:"出海"),
                    crate::gallery::play::shell_town::SAIL_PRICE,
                );
            }
            Page::Atlas | Page::Chart => tr!(en:"Set sail",zh:"出海"),
            Page::Haven => tr!(en:"Sea chart",zh:"航海图"),
            Page::Wreck => tr!(en:"To port",zh:"回港"),
            Page::Landfall => tr!(en:"Next tide",zh:"下一关"),
            Page::Found => tr!(en:"Build port",zh:"建港口"),
            Page::Fleet if !available(m) => tr!(en:"Not built",zh:"还没建"),
            Page::Fleet if m.home.partner as u8 == m.selection => tr!(en:"Done",zh:"确定"),
            Page::Fleet => tr!(en:"Switch port",zh:"选这个"),
            Page::Retreat => tr!(en:"Retreat",zh:"回港"),
            Page::Guide => tr!(en:"Next",zh:"下一页"),
            Page::Forge => match m.home.offer(GEAR[m.selection as usize], m.trip.catch) {
                Build::Buy(n) => return Label::Price(tr!(en:"Build",zh:"打造"), n),
                Build::Short(n) => return Label::Price(tr!(en:"Need",zh:"还差"), n),
                Build::Locked => tr!(en:"Plan needed",zh:"缺图纸"),
                Build::Equip => tr!(en:"Equip",zh:"装上"),
                Build::Remove => tr!(en:"Remove",zh:"卸下"),
            },
        },
    }
    .into()
}

pub(super) fn detail(m: Menu, second: bool) -> Label {
    if m.page.outfitting() {
        return captions::lines(m, second);
    }
    match m.page {
        Page::Chart | Page::Atlas if m.outfit.chosen > 0 && available(m) => {
            return Label::Deck(Line::Guarantee(captions::name(
                crate::gallery::play::shell_town::Fitting::Trigger(
                    crate::gallery::play::shell_town::TRIGGERS[(m.outfit.chosen as usize - 1) / 6],
                ),
            )));
        }
        Page::Atlas => {
            let route = Route::ALL[m.selection as usize];
            if let Some(job) = m.ledger.missing(route) {
                return Label::Goal(job);
            }
            tr!(en:"Direct route open",zh:"可以直达")
        }
        Page::Pier if m.ledger.wins[m.game as usize] == 0 => return perk(m.game).into(),
        Page::Pier => {
            return match m.game {
                Game::Market => {
                    Label::Count(tr!(en:"Most collected",zh:"最高分"), m.ledger.best.into())
                }
                Game::Fishing => Label::Fraction(
                    tr!(en:"Species",zh:"鱼种"),
                    m.ledger.caught().count_ones() as u16,
                    9,
                ),
                Game::Beacon => Label::Count(
                    tr!(en:"Boats guided",zh:"送回港的船"),
                    m.ledger.wins[2].into(),
                ),
            };
        }
        Page::Prize if !second => {
            return match m.game {
                Game::Market => Label::Score(m.receipt.total, m.receipt.chain),
                Game::Fishing if m.receipt.stars == 0 => fishing_spot(m.spot).into(),
                Game::Fishing => Label::Fish(fish(m.receipt.fish), m.receipt.total),
                Game::Beacon => Label::Count(tr!(en:"Turns",zh:"转动"), m.receipt.total.into()),
            };
        }
        Page::Prize if !m.receipt.loaded => tr!(en:"Already packed",zh:"上次的奖励还没用"),
        Page::Prize => perk(m.game),
        Page::Forge => {
            let gear = GEAR[m.selection as usize];
            match gear {
                Gear::Cannon => tr!(en:"Auto-fires three spikes",zh:"自动发射三根尖刺"),
                Gear::Net => tr!(en:"Pulls in distant loot",zh:"自动捡附近的东西"),
                Gear::Sail => tr!(en:"Swim faster, dash over shoals",zh:"游得更快，冲刺能越过浅礁"),
                Gear::Lamp if !available(m) && m.home.plans & gear.bit() == 0 => {
                    tr!(en:"Block a jelly bolt",zh:"先挡住水母的电球")
                }
                Gear::Mallet if !available(m) && m.home.plans & gear.bit() == 0 => {
                    tr!(en:"Block a pufferfish",zh:"先挡住河豚的冲撞")
                }
                Gear::Lamp => tr!(en:"Blocks charge your gear",zh:"格挡给装备充电"),
                Gear::Mallet => tr!(en:"Dash through armour",zh:"冲刺能破甲"),
            }
        }
        Page::Chart => {
            let route = Route::chart(&m.home)[m.selection as usize];
            let trip = crate::gallery::play::shell_town::Trip::sail(&m.home, route);
            match route {
                Route::Cove if m.home.plans & Gear::Lamp.bit() == 0 => {
                    tr!(en:"Block a bolt for the lamp",zh:"挡住电球能拿到水母灯图纸")
                }
                Route::Caldera if m.home.plans & Gear::Mallet.bit() == 0 => {
                    tr!(en:"Block a puffer for the mallet",zh:"挡住河豚能拿到鲸骨槌图纸")
                }
                Route::Fjord => tr!(en:"Slippery ice",zh:"冰面打滑"),
                _ => captions::weather(crate::gallery::play::shell_town::Weather::forecast(
                    &m.home, &trip,
                )),
            }
        }
        Page::Fleet if !second && available(m) => {
            let site = Port::ALL[m.selection as usize];
            let rank = m.home.rank[site as usize];
            let effect = |level| match site {
                Port::Fishery => Home::fishery_supply(level),
                Port::Mill => Home::reload_ticks(level),
                Port::Beacon => u16::from(m.home.guard_ticks(level)),
            };
            let next = m.home.upgrade_price(site).map(|_| effect(rank + 1));
            return Label::Support(site, effect(rank), next);
        }
        Page::Fleet if !second => tr!(en:"Build after a boss fight",zh:"打败章鱼就能建"),
        Page::Found | Page::Fleet => {
            let new_hull = m.home.towns() >= 3
                || (m.home.towns() == 2 && (m.page == Page::Found || !available(m)));
            match Port::ALL[m.selection as usize] {
                Port::Fishery if new_hull && !second => {
                    tr!(en:"Two escorts, extra wood",zh:"多两艘小船，回港多拿木材")
                }
                Port::Fishery if new_hull => {
                    tr!(en:"Two escort boats",zh:"两艘小船帮你打怪")
                }
                Port::Mill if new_hull => {
                    tr!(en:"Swim faster, dash twice",zh:"游得更快，能连冲两次")
                }
                Port::Beacon if new_hull => {
                    tr!(en:"See chests, save a counter",zh:"能看到宝箱，还能攒一次反击")
                }
                Port::Fishery => tr!(en:"More wood on return",zh:"回港多拿木材"),
                Port::Mill => tr!(en:"Swim faster",zh:"在深水里游得更快"),
                Port::Beacon => tr!(en:"Find hidden chests",zh:"能看到隐藏的宝箱"),
            }
        }
        Page::Pause if !second => {
            return Label::Leg(m.trip.cleared.saturating_add(1), m.trip.catch);
        }
        Page::Pause if m.order.job.is_some() => return action(m, Command::Order),
        Page::Pause => return Label::Record(m.home.record, m.home.rescues),
        Page::Retreat if !second && m.outfit.rig.filled() => {
            tr!(en:"You'll lose your parts.",zh:"配件带不回港")
        }
        Page::Retreat if m.trip.catch == 0 => tr!(en:"",zh:""),
        Page::Retreat => {
            return Label::Count(
                tr!(en:"Wood kept",zh:"带回的木材"),
                m.home.landing(&m.trip, false).into(),
            );
        }
        Page::Wreck if !second => {
            return Label::Count(tr!(en:"Wood kept",zh:"带回的木材"), m.landed.into());
        }
        Page::Landfall if !second && m.outfit.reward != 0 => {
            return Label::Deck(Line::Catch(m.trip.catch, m.outfit.reward));
        }
        Page::Landfall if !second => return Label::Leg(m.trip.cleared, m.trip.catch),
        Page::Landfall if m.home.landing(&m.trip, true) < m.trip.catch => {
            return Label::Deck(Line::Limit(u16::MAX - m.home.timber));
        }
        Page::Landfall if m.outfit.new_sails != 0 => {
            return Label::Count(tr!(en:"Sails +",zh:"船帆 +"), m.outfit.new_sails.into());
        }
        Page::Landfall if m.trip.leg == 2 => {
            if let Some(buddy) = m.ledger.buddy {
                let who = if m.ledger.trainee().is_some() {
                    tr!(en:"Next rank",zh:"训练后")
                } else {
                    fish(buddy as u8)
                };
                return Label::Next(who, specialty(buddy, true));
            }
            tr!(en:"",zh:"")
        }
        Page::Landfall => return Label::Hearts(m.trip.hearts, m.home.max_hearts()),
        Page::Guide => match (m.selection, second) {
            (0, false) => tr!(en:"Drag to pick up logs",zh:"拖动小蟹去捡木头"),
            (0, true) => tr!(en:"Build your gear with 20 wood",zh:"攒够20根木材就能做装备"),
            (1, false) => tr!(en:"Release before a hit",zh:"快撞上时松手格挡"),
            (1, true) => tr!(en:"Swipe when your shell glows",zh:"壳发亮时，往敌人那边滑"),
            (2, false) => tr!(en:"Counter to smash cracked rock",zh:"反击能撞碎有裂缝的紫色石头"),
            (2, true) => tr!(en:"Dash over shoals with a sail",zh:"装上冲浪帆，冲刺能越过浅礁"),
            (3, false) => tr!(en:"Block, then swipe to reflect",zh:"松手挡住火球，再滑一下弹回去"),
            (3, true) => tr!(en:"Hit all 3 locks with fireballs",zh:"用火球砸开三把锁"),
            (4, false) => tr!(en:"Build a port every 3 tides",zh:"每过3关就能用旧壳建港口"),
            (4, true) => tr!(en:"Rescue 4 for +1 HP (max 5)",zh:"每救4人多一颗心，最多5颗"),
            (5, false) => tr!(en:"Tap an order to change it.",zh:"出海前点一下任务就能换"),
            (5, true) => {
                tr!(en:"4 seals unlock a direct route.",zh:"同一条航线攒齐4枚印记就能直达")
            }
            (6, false) => tr!(en:"1 trigger + 1 tool per side",zh:"左右两边各装一个机关和一件工具"),
            (6, true) => tr!(en:"Swap tools at the dock.",zh:"过关后点小船，左右交换工具"),
            (7, false) => {
                tr!(en:"Try it free. Keep for 1 wood.",zh:"免费用一场，花1根木材留到回港")
            }
            (7, true) => tr!(en:"3 logs buy a different part.",zh:"捡够3捆，能花3根木材选别的配件"),
            (8, false) => tr!(en:"Tap the clock in the first 15s.",zh:"前15秒内点倒计时"),
            (8, true) => tr!(en:"Block once for +2 wood.",zh:"挡住一次攻击，过关多拿2根木材"),
            (_, false) => {
                tr!(en:"Use a pair to beat the octopus.",zh:"用一对配件打赢章鱼，就能拿到船帆")
            }
            (_, true) => {
                tr!(en:"Its sail offers that trigger.",zh:"带帆出海，第一关能选帆上的机关")
            }
        },
        _ => return Label::Record(m.home.record, m.home.rescues),
    }
    .into()
}

pub(super) fn fish(i: u8) -> Phrase {
    [
        tr!(en:"Clownfish",zh:"小丑鱼"),
        tr!(en:"Flying fish",zh:"飞鱼"),
        tr!(en:"Puffer",zh:"金河豚"),
        tr!(en:"Lionfish",zh:"狮子鱼"),
        tr!(en:"Seahorse",zh:"翡翠海马"),
        tr!(en:"Anglerfish",zh:"提灯鱼"),
        tr!(en:"Butterflyfish",zh:"蝶鱼"),
        tr!(en:"Star jelly",zh:"星水母"),
        tr!(en:"Moon ray",zh:"月光鳐"),
    ][i as usize]
}

fn perk(k: Game) -> Phrase {
    match k {
        Game::Market => tr!(en:"High tide · +8 wood",zh:"下次涨潮多拿8根木材"),
        Game::Fishing => tr!(en:"Next tide · block one hit",zh:"下一关替你挡一次攻击"),
        Game::Beacon => tr!(en:"Next tide · block +0.2 s",zh:"下一关格挡时间 +0.2 秒"),
    }
}

fn game(k: Game) -> Phrase {
    match k {
        Game::Market => tr!(en:"Market",zh:"三消"),
        Game::Fishing => tr!(en:"Fishing",zh:"钓鱼"),
        Game::Beacon => tr!(en:"Mirrors",zh:"点灯"),
    }
}

fn fishing_spot(i: u8) -> Phrase {
    match i {
        0 => tr!(en:"Reef",zh:"浅湾"),
        1 => tr!(en:"Wreck",zh:"沉船"),
        _ => tr!(en:"Moon",zh:"月湾"),
    }
}

pub(super) fn activity(m: Menu, meter: Meter) -> Label {
    match meter {
        Meter::Order(a, b, n, _) => Label::Order(a, b, n),
        Meter::Arriving => game(Game::Beacon).into(),
        Meter::Lights(a, b, n) => Label::Lamps(a, b, n),
        Meter::Rod(stage, held, pulling, red) => match stage {
            Cast::Ready => tr!(en:"Tap to cast",zh:"点水面抛竿"),
            Cast::Waiting => fishing_spot(m.spot),
            Cast::Bite if held => tr!(en:"Let go · Hold",zh:"松手，再按住"),
            Cast::Bite => tr!(en:"Hold",zh:"按住提竿"),
            Cast::Reeling if pulling || red => tr!(en:"Release",zh:"松手"),
            Cast::Reeling => tr!(en:"Hold to reel",zh:"按住收线"),
            Cast::Landed => tr!(en:"Caught!",zh:"钓到了"),
            Cast::Snapped => tr!(en:"Line snapped",zh:"断线了"),
            Cast::Missed | Cast::Escaped => tr!(en:"Swam away",zh:"鱼跑了"),
        }
        .into(),
        Meter::None if m.page == Page::Album && m.ledger.companion(m.selection).is_some() => {
            Label::Fish(
                fish(m.selection),
                m.ledger.fish[m.selection as usize].into(),
            )
        }
        Meter::None if m.page == Page::Album => Label::Fraction(
            tr!(en:"Log",zh:"图鉴"),
            m.ledger.caught().count_ones() as u16,
            9,
        ),
        _ => title(m).into(),
    }
}

pub(super) fn album_note(m: Menu) -> Label {
    let Some(buddy) = m.ledger.companion(m.selection) else {
        let i = m.selection.min(8);
        return Label::Count(fishing_spot(i / 3), u32::from(i % 3) + 1);
    };
    let perk = specialty(buddy, m.ledger.trained & buddy.bit() != 0);
    let scheduled = m.ledger.buddy == Some(buddy);
    let aboard = m.sailing_with == Some(buddy);
    match (scheduled, aboard) {
        (true, false) => Label::Next(tr!(en:"Next tide",zh:"下关上船"), perk),
        (false, true) => Label::Next(tr!(en:"This tide",zh:"下关休息"), perk),
        _ => perk.into(),
    }
}

fn specialty(fish: Companion, trained: bool) -> Phrase {
    use Companion::*;
    match (fish, trained) {
        (Clown, false) => tr!(en:"+1 wood per log",zh:"每捡一捆多拿1根木材"),
        (Clown, true) => tr!(en:"+2 wood per log",zh:"每捡一捆多拿2根木材"),
        (Flying, false) => tr!(en:"Swim speed +9",zh:"深水游速 +9"),
        (Flying, true) => tr!(en:"Swim speed +18",zh:"深水游速 +18"),
        (Puffer, false) => tr!(en:"Immunity +0.5 s",zh:"无敌时间 +0.5 秒"),
        (Puffer, true) => tr!(en:"Immunity +1 s",zh:"无敌时间 +1 秒"),
        (Lion, false) => tr!(en:"Claw damage +1",zh:"蟹钳伤害 +1"),
        (Lion, true) => tr!(en:"Claw +2",zh:"蟹钳伤害 +2"),
        (Seahorse, false) => tr!(en:"Block +0.1 s",zh:"格挡 +0.1 秒"),
        (Seahorse, true) => tr!(en:"Block +0.2 s",zh:"格挡 +0.2 秒"),
        (Angler, false) => tr!(en:"Pickup range +14",zh:"拾取范围 +14"),
        (Angler, true) => tr!(en:"Pickup range +28",zh:"拾取范围 +28"),
        (Butterfly, false) => tr!(en:"Rescue +4 wood",zh:"每救1人多拿4根木材"),
        (Butterfly, true) => tr!(en:"Rescue +8 wood",zh:"每救1人多拿8根木材"),
        (Jelly, false) => tr!(en:"Reload −0.14 s",zh:"装弹时间 −0.14 秒"),
        (Jelly, true) => tr!(en:"Reload −0.28 s",zh:"装弹时间 −0.28 秒"),
        (Ray, false) => tr!(en:"Fires every 2 s",zh:"每 2 秒攻击一次"),
        (Ray, true) => tr!(en:"Fires every 1.5 s",zh:"每 1.5 秒攻击一次"),
    }
}
