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
    Count(Phrase, u32),
    Time(u16),
    Logs(u16),
    Price(Phrase, u16),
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
            Self::Price(action, cost) => match i18n::locale() {
                Locale::ZhCn => write!(f, "{action} {cost} 木材"),
                _ => write!(f, "{action} {cost}"),
            },
            Self::Support(site, current, next) => {
                let effect = match site {
                    Port::Fishery => tr!(en:"Wood on return",zh:"返港补给  木材"),
                    Port::Mill => tr!(en:"Ship reload",zh:"护航船装填时间"),
                    Port::Beacon => tr!(en:"Base block",zh:"基础格挡时间"),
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
                    write!(f, "  ·  {} +{FREIGHT}", tr!(en:"Wood",zh:"奖励木材"))?;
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
                tr!(en:"Chain",zh:"连锁")
            ),
            Self::Fraction(p, a, b) => write!(f, "{p}  {a}/{b}"),
            Self::Order(a, b, n) => write!(
                f,
                "{} {a}/{b}   {} {n}",
                tr!(en:"Goal",zh:"收集"),
                tr!(en:"Left",zh:"余步")
            ),
            Self::Lamps(a, b, n) => write!(
                f,
                "{} {a}/{b}   {} {n}",
                tr!(en:"Lit",zh:"亮灯"),
                tr!(en:"Turns",zh:"转动")
            ),
            Self::Logs(n) => write!(f, "{n}"),
            Self::Time(s) => write!(f, "{:02}:{:02}", s / 60, s % 60),
            Self::Leg(n, wood) => match i18n::locale() {
                Locale::ZhCn => write!(f, "第 {n} 潮  ·  木材 {wood}"),
                _ => write!(f, "Tide {n}  ·  Wood {wood}"),
            },
            Self::Record(0, saved) => match i18n::locale() {
                Locale::ZhCn => write!(f, "已救起 {saved} 人"),
                _ => write!(f, "Crew rescued {saved}"),
            },
            Self::Record(n, saved) => match i18n::locale() {
                Locale::ZhCn => write!(f, "最远第 {n} 潮 · 救起 {saved} 人"),
                _ => write!(f, "Best {n} · Saved {saved}"),
            },
            Self::Hearts(n, max) => write!(
                f,
                "{} {n}/{max} · {}",
                tr!(en:"HP",zh:"生命"),
                tr!(en:"Dock to keep all wood",zh:"返港可带回全部木材")
            ),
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
        Route::Caldera => tr!(en:"Caldera",zh:"熔岩湾"),
        Route::Fjord => tr!(en:"Ice Floe",zh:"冰晶峡"),
        Route::Wreck => tr!(en:"Wreck",zh:"沉船礁"),
        Route::Temple => tr!(en:"Ruins",zh:"沉星遗迹"),
        Route::Mangrove => tr!(en:"Redwood",zh:"红树湾"),
    }
}

fn job_name(job: Job) -> Phrase {
    match job {
        Job::Timber => tr!(en:"Get wood",zh:"收集木材"),
        Job::Escort => tr!(en:"Defeat foes",zh:"击退敌人"),
        Job::Guard => tr!(en:"Block hits",zh:"格挡攻击"),
        Job::Rescue => tr!(en:"Save crew",zh:"救起船员"),
    }
}

pub(super) fn title(m: Menu) -> Phrase {
    match m.page {
        Page::Sea => island(m.trip.route),
        Page::Atlas => tr!(en:"Route log",zh:"航线印记"),
        Page::Pier => tr!(en:"The pier",zh:"潮汐码头"),
        Page::Pastime => game(m.game),
        Page::Album => tr!(en:"Catch log",zh:"海洋图鉴"),
        Page::Prize if m.receipt.stars == 0 => match m.game {
            Game::Fishing => tr!(en:"It got away",zh:"溜走了"),
            _ => tr!(en:"Out of moves",zh:"步数用完了"),
        },
        Page::Prize if m.receipt.personal_best => tr!(en:"New record!",zh:"新纪录！"),
        Page::Prize => match m.game {
            Game::Fishing => tr!(en:"Caught!",zh:"钓到了！"),
            Game::Market => tr!(en:"Order filled",zh:"订单完成"),
            Game::Beacon => tr!(en:"Boat home safe",zh:"引航成功"),
        },
        Page::Forge => tr!(en:"Workshop",zh:"壳上工坊"),
        Page::Haven if m.home.towns() == 0 => tr!(en:"Camp",zh:"潮汐营地"),
        Page::Haven => tr!(en:"First Port",zh:"初潮港"),
        Page::Chart => tr!(en:"Sea chart",zh:"航海图"),
        Page::Found => tr!(en:"New port",zh:"用旧壳建港"),
        Page::Fleet => tr!(en:"Support",zh:"港口支援"),
        Page::Guide => {
            let lessons: [Phrase; GUIDE_PAGES as usize] = [
                tr!(en:"Low tide",zh:"退潮赶海"),
                tr!(en:"Brace",zh:"缩壳反击"),
                tr!(en:"Reefs",zh:"绕开岛礁"),
                tr!(en:"The lantern",zh:"夺回灯塔"),
                tr!(en:"Coming home",zh:"归航与筑港"),
                tr!(en:"Ship orders",zh:"出航委托"),
            ];
            lessons[(m.selection % GUIDE_PAGES) as usize]
        }
        Page::Landfall if m.trip.leg == 2 => tr!(en:"Port built!",zh:"新港落成"),
        Page::Landfall if m.order.complete() => tr!(en:"Order filled",zh:"委托完成"),
        Page::Landfall => tr!(en:"Safe ashore",zh:"顺利靠岸"),
        Page::Wreck => tr!(en:"Washed ashore",zh:"遇险返港"),
        Page::Pause => tr!(en:"Shell Town",zh:"壳上小镇"),
        Page::Retreat => tr!(en:"Turn back?",zh:"现在返航？"),
    }
}

pub(super) fn hint(h: Hud) -> Label {
    match h.notice {
        Notice::None => tr!(en:"",zh:""),
        Notice::Steering if h.wave == 1 && h.timber == 18 => {
            tr!(en:"Pick up 2 logs",zh:"捡起两捆漂木")
        }
        Notice::Steering => tr!(en:"Drag to move",zh:"拖动屏幕移动"),
        Notice::Island => tr!(en:"Go around the rock",zh:"绕开礁石"),
        Notice::Shoal => tr!(en:"Equip a sail to dash across",zh:"装上冲浪帆就能冲过浅礁"),
        Notice::Cracked => tr!(en:"Counter to break the rock",zh:"反击能撞碎裂岩"),
        Notice::Equip => tr!(en:"Drag to move",zh:"按住拖动，去海里看看"),
        Notice::High => tr!(en:"Tide rising!",zh:"涨潮了！"),
        Notice::Parry => tr!(en:"Release to block",zh:"快撞上时松手格挡"),
        Notice::Swipe => tr!(en:"Swipe back!",zh:"划动反击"),
        Notice::Reflect => tr!(en:"Swipe to reflect!",zh:"划动，把火球弹回去！"),
        Notice::NewLamp => tr!(en:"Lamp plan unlocked",zh:"学会了制作水母灯"),
        Notice::NewMallet => tr!(en:"Mallet plan unlocked",zh:"学会了制作鲸骨槌"),
        Notice::Pet => tr!(en:"An urchin joined you!",zh:"小海胆成了你的伙伴"),
        Notice::Moonlit => tr!(en:"Pearl worth 8 wood",zh:"拾取珍珠，木材 +8"),
        Notice::Safe => tr!(en:"Crew aboard!",zh:"船员已获救"),
        Notice::Rescue => tr!(en:"Sailor rescued!",zh:"救起船员，恢复一颗心"),
        Notice::Vitality => tr!(en:"Max HP +1",zh:"救起船员，生命上限 +1"),
        Notice::Split => tr!(en:"Light restored!",zh:"灯塔重燃！"),
        Notice::Refit => tr!(en:"Change gear in port",zh:"回港后可以更换装备"),
        Notice::Cargo => return Label::Count(tr!(en:"Wood gained",zh:"获得木材"), h.amount.into()),
        Notice::Heal => tr!(en:"Heart restored",zh:"恢复一颗心"),
        Notice::Squall => tr!(en:"Lightning! Move!",zh:"快离开落雷区"),
        Notice::Locks => tr!(en:"Reflect fireballs at the locks",zh:"弹回火球，砸开三把锁"),
        Notice::Last => tr!(en:"One heart left",zh:"只剩一颗心"),
    }
    .into()
}

pub(super) fn card(m: Menu, i: u8) -> Phrase {
    if m.page == Page::Pier {
        game(Game::ALL[i as usize])
    } else if m.page == Page::Forge {
        equipment(GEAR[i as usize])
    } else {
        port(Port::ALL[i as usize])
    }
}

pub(super) fn available(m: Menu) -> bool {
    match m.page {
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
                || tr!(en:"Sail",zh:"出航").into(),
                |j| Label::Task(j, m.order.progress, m.page == Page::Pause),
            );
        }
        Pier => tr!(en:"Pier",zh:"码头"),
        Journal => tr!(en:"Log",zh:"图鉴"),
        Partner if m.ledger.buddy == m.ledger.companion(m.selection) => tr!(en:"Rest",zh:"休息"),
        Partner => tr!(en:"Join",zh:"结伴"),
        Train if m.ledger.trainee().is_none() => tr!(en:"Trained",zh:"已训练"),
        Train => {
            let wood = m.home.timber.saturating_add(m.trip.catch);
            return if wood >= TRAIN_COST {
                Label::Count(tr!(en:"Train",zh:"训练"), TRAIN_COST.into())
            } else {
                Label::Count(tr!(en:"Need",zh:"还差"), (TRAIN_COST - wood).into())
            };
        }
        Hint if m.game == Game::Fishing => fishing_spot(m.spot),
        Hint => tr!(en:"Hint",zh:"提示"),
        Aid if m.home.assist => tr!(en:"Assist on",zh:"辅助 开"),
        Aid => tr!(en:"Assist off",zh:"辅助 关"),
        Sound if m.home.quiet => tr!(en:"Sound off",zh:"音效 关"),
        Sound => tr!(en:"Sound on",zh:"音效 开"),
        Book => tr!(en:"Guide",zh:"玩法"),
        Other => tr!(en:"Retreat",zh:"提前返航"),
        Next if m.page == Page::Forge && m.selection >= 3 => tr!(en:"Basics",zh:"基础"),
        Next if m.page == Page::Forge => tr!(en:"Rare",zh:"图纸"),
        Next if m.selection + 1 == GUIDE_PAGES => tr!(en:"Done",zh:"知道了"),
        Next => tr!(en:"Next",zh:"下一页"),
        Claim if m.collecting => tr!(en:"Collected",zh:"已领取"),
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
        Rest if m.trip.hearts >= m.home.max_hearts() => tr!(en:"Full HP",zh:"生命已满"),
        Rest if !m.home.can_rest(&m.trip) => tr!(en:"Low wood",zh:"木材不足"),
        Rest => return Label::Count(tr!(en:"Heal",zh:"治疗"), REST_COST.into()),
        Claim => tr!(en:"To sea",zh:"去赶海"),
        Fleet => tr!(en:"Ports",zh:"支援"),
        Forge => tr!(en:"Gear",zh:"工坊"),
        Tide => tr!(en:"High tide",zh:"迎战"),
        Select(i) => card(m, i),
        Back => match m.page {
            Page::Retreat => tr!(en:"Keep going",zh:"继续航行"),
            Page::Landfall => tr!(en:"Dock",zh:"返港"),
            _ => tr!(en:"Back",zh:"返回"),
        },
        Confirm => match m.page {
            Page::Pier => match m.game {
                Game::Market => tr!(en:"Swap shells",zh:"开始三消"),
                Game::Fishing => tr!(en:"Go fishing",zh:"去钓鱼"),
                Game::Beacon => tr!(en:"Light the way",zh:"点亮航道"),
            },
            Page::Prize => tr!(en:"Again",zh:"再玩一次"),
            Page::Pastime | Page::Album => tr!(en:"Back",zh:"返回"),
            Page::Sea | Page::Pause => tr!(en:"Resume",zh:"继续游戏"),
            Page::Atlas if !available(m) => tr!(en:"4 seals",zh:"需 4 枚印记"),
            Page::Atlas | Page::Chart => tr!(en:"Set sail",zh:"出航"),
            Page::Haven => tr!(en:"Sea chart",zh:"航海图"),
            Page::Wreck => tr!(en:"To port",zh:"回到港口"),
            Page::Landfall => tr!(en:"Next tide",zh:"下一潮"),
            Page::Found => tr!(en:"Build port",zh:"建造港口"),
            Page::Fleet if !available(m) => tr!(en:"Not built",zh:"尚未建造"),
            Page::Fleet if m.home.partner as u8 == m.selection => tr!(en:"Done",zh:"确定"),
            Page::Fleet => tr!(en:"Switch port",zh:"切换支援"),
            Page::Retreat => tr!(en:"Retreat",zh:"确认返航"),
            Page::Guide => tr!(en:"Next",zh:"下一页"),
            Page::Forge => match m.home.offer(GEAR[m.selection as usize], m.trip.catch) {
                Build::Buy(n) => return Label::Price(tr!(en:"Build",zh:"打造"), n),
                Build::Short(n) => return Label::Price(tr!(en:"Need",zh:"还差"), n),
                Build::Locked => tr!(en:"Plan needed",zh:"缺少图纸"),
                Build::Equip => tr!(en:"Equip",zh:"装上"),
                Build::Remove => tr!(en:"Remove",zh:"卸下"),
            },
        },
    }
    .into()
}

pub(super) fn detail(m: Menu, second: bool) -> Label {
    match m.page {
        Page::Atlas => {
            let route = Route::ALL[m.selection as usize];
            if let Some(job) = m.ledger.missing(route) {
                return Label::Next(tr!(en:"Seal",zh:"下一枚印记"), job_name(job));
            }
            tr!(en:"Direct route open",zh:"已开通直航")
        }
        Page::Pier if m.ledger.wins[m.game as usize] > 0 => {
            return match m.game {
                Game::Market => {
                    Label::Count(tr!(en:"Most collected",zh:"最高纪录"), m.ledger.best.into())
                }
                Game::Fishing => Label::Fraction(
                    tr!(en:"Species",zh:"已钓到"),
                    m.ledger.caught().count_ones() as u16,
                    9,
                ),
                Game::Beacon => Label::Count(
                    tr!(en:"Boats guided",zh:"引航成功"),
                    m.ledger.wins[2].into(),
                ),
            };
        }
        Page::Pier => match m.game {
            Game::Market => tr!(en:"Swap tiles to match 3",zh:"交换相邻海货，凑成三连"),
            Game::Fishing => tr!(en:"Hold to reel, release on red",zh:"按住收线，鱼线变红就松手"),
            Game::Beacon => {
                tr!(en:"Light the lamps and the boat",zh:"转动镜子，把光引到浮灯和船上")
            }
        },
        Page::Prize if !second => {
            return match m.game {
                Game::Market => Label::Score(m.receipt.total, m.receipt.chain),
                Game::Fishing if m.receipt.stars == 0 => {
                    tr!(en:"Hold when the float dips",zh:"浮标下沉时按住").into()
                }
                Game::Fishing => Label::Fish(fish(m.receipt.fish), m.receipt.total),
                Game::Beacon => Label::Count(tr!(en:"Turns",zh:"转动次数"), m.receipt.total.into()),
            };
        }
        Page::Prize if m.receipt.stars == 0 => match m.game {
            Game::Market => tr!(en:"Match 4 for a rainbow shell",zh:"连成四个能得到彩贝"),
            _ => tr!(en:"Ease off as the line tightens",zh:"线绷紧时松手"),
        },
        Page::Prize if !m.receipt.loaded => tr!(en:"Already packed",zh:"这份补给已经备好了"),
        Page::Prize => match m.game {
            Game::Market => tr!(en:"Next high tide · +8 wood",zh:"下次涨潮时，木材 +8"),
            Game::Fishing => tr!(en:"Next tide · Block one hit",zh:"下一潮能抵挡一次伤害"),
            Game::Beacon => tr!(en:"Next tide · Block +0.2 s",zh:"下一潮格挡时间 +0.2 秒"),
        },
        Page::Forge => {
            let gear = GEAR[m.selection as usize];
            match gear {
                Gear::Cannon => tr!(en:"Auto-fires three spikes",zh:"自动发射三根尖刺"),
                Gear::Net => tr!(en:"Pulls in distant loot",zh:"把远处的漂木拉到身边"),
                Gear::Sail => tr!(en:"Swim faster, dash over shoals",zh:"水中加速，冲刺越过浅礁"),
                Gear::Lamp if !available(m) && m.home.plans & gear.bit() == 0 => {
                    tr!(en:"Block a jelly bolt",zh:"挡住水母的电球解锁")
                }
                Gear::Mallet if !available(m) && m.home.plans & gear.bit() == 0 => {
                    tr!(en:"Block a pufferfish",zh:"挡住河豚的撞击解锁")
                }
                Gear::Lamp => tr!(en:"Blocks charge your gear",zh:"格挡后给装备充电"),
                Gear::Mallet => tr!(en:"Dash through armour",zh:"冲刺能击碎硬甲"),
            }
        }
        Page::Chart => match Route::chart(&m.home)[m.selection as usize] {
            Route::Cove if m.home.plans & Gear::Lamp.bit() != 0 => {
                tr!(en:"Catch pearls in moonlight",zh:"月潮时，追逐发光的珍珠")
            }
            Route::Cove => tr!(en:"Block a bolt for the lamp",zh:"挡住电球，学做水母灯"),
            Route::Mill => tr!(en:"Strong crosscurrents",zh:"当心横流和飞鳐"),
            Route::Shoal => tr!(en:"Find wood and rescue crew",zh:"捡漂木，救起落水的船员"),
            Route::Caldera => tr!(en:"Storms and puffers",zh:"雷暴与铁甲河豚"),
            Route::Fjord => tr!(en:"Slippery ice floes",zh:"冰面打滑，提前转向"),
            Route::Wreck => tr!(en:"Chest among the rocks",zh:"沉船礁里藏着宝箱"),
            Route::Temple => tr!(en:"Seek the shrine",zh:"守住遗迹，夺回灯塔"),
            Route::Mangrove => tr!(en:"Rescue stranded crews",zh:"在林中寻找落水船员"),
        },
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
        Page::Fleet if !second => tr!(en:"Build after a boss fight",zh:"打败章鱼后可建造"),
        Page::Found | Page::Fleet => {
            let new_hull = m.home.towns() >= 3
                || (m.home.towns() == 2 && (m.page == Page::Found || !available(m)));
            match Port::ALL[m.selection as usize] {
                Port::Fishery if new_hull && !second => {
                    tr!(en:"Two escorts, extra wood",zh:"两艘船护航，返港多领木材")
                }
                Port::Fishery if new_hull => {
                    tr!(en:"Two escort boats",zh:"出航时有两艘船护航")
                }
                Port::Mill if new_hull => {
                    tr!(en:"Swim faster, dash twice",zh:"游得更快，还能连续冲刺两次")
                }
                Port::Beacon if new_hull => {
                    tr!(en:"Find loot, bank a counter",zh:"照出宝箱，还能保留一次反击")
                }
                Port::Fishery => tr!(en:"Clear a tide, then collect",zh:"撑过一潮，返港就能领木材"),
                Port::Mill => tr!(en:"Swim faster",zh:"在深水里游得更快"),
                Port::Beacon => tr!(en:"Find hidden chests",zh:"照出藏在海里的宝箱"),
            }
        }
        Page::Pause if !second => {
            return Label::Leg(m.trip.cleared.saturating_add(1), m.trip.catch);
        }
        Page::Pause if m.order.job.is_some() => return action(m, Command::Order),
        Page::Pause => return Label::Record(m.home.record, m.home.rescues),
        Page::Retreat if !second => {
            tr!(en:"Keep gear and half the wood",zh:"装备保留，本次木材只能带回一半")
        }
        Page::Retreat => {
            return Label::Count(
                tr!(en:"Wood to keep",zh:"可带回的木材"),
                (m.trip.catch / 2).into(),
            );
        }
        Page::Wreck if !second => {
            return Label::Count(tr!(en:"Wood saved",zh:"带回的木材"), m.landed.into());
        }
        Page::Wreck => tr!(en:"Your gear is safe",zh:"装备和图纸都还在"),
        Page::Landfall if !second => return Label::Leg(m.trip.cleared, m.trip.catch),
        Page::Landfall if m.trip.leg == 2 => {
            if let Some(buddy) = m.ledger.buddy {
                let who = if m.ledger.trainee().is_some() {
                    tr!(en:"Next rank",zh:"训练后")
                } else {
                    fish(buddy as u8)
                };
                return Label::Next(who, specialty(buddy, true));
            }
            tr!(en:"Escort ready",zh:"护航船准备好了")
        }
        Page::Landfall => return Label::Hearts(m.trip.hearts, m.home.max_hearts()),
        Page::Guide => match (m.selection, second) {
            (0, false) => tr!(en:"Hold and steer to explore",zh:"按住拖动，沿海岸探索"),
            (0, true) => tr!(en:"Build your gear with 20 wood",zh:"收集木材，打造第一件装备"),
            (1, false) => tr!(en:"Release before a hit",zh:"快撞上时松手，缩进壳里"),
            (1, true) => tr!(en:"Swipe when your shell glows",zh:"壳一亮，就划动反击"),
            (2, false) => tr!(en:"Counter to smash cracked rock",zh:"反击能撞碎紫色裂岩"),
            (2, true) => tr!(en:"Dash over shoals with a sail",zh:"装上冲浪帆，还能冲过蓝色浅礁"),
            (3, false) => tr!(en:"Block the fireballs",zh:"第 3 潮，缩壳挡住章鱼的火球"),
            (3, true) => tr!(en:"Swipe to break the locks",zh:"挡住后划动，用火球砸开三把锁"),
            (4, false) => tr!(en:"Build a port every 3 tides",zh:"每过 3 潮，就能用旧壳建一座港口"),
            (4, true) => tr!(en:"Rescue 4 for +1 HP (max 5)",zh:"每救 4 人加一颗心，最多 5 颗"),
            (_, false) => tr!(en:"Tap an order to swap it",zh:"出航前点一下委托就能换"),
            (_, true) => tr!(en:"Earn 4 seals to sail direct",zh:"一条航线集齐 4 枚印记就能直航"),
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

fn game(k: Game) -> Phrase {
    match k {
        Game::Market => tr!(en:"Market",zh:"海货三消"),
        Game::Fishing => tr!(en:"Fishing",zh:"海钓"),
        Game::Beacon => tr!(en:"Mirrors",zh:"灯塔引航"),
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
        Meter::Order(_, _, _, true) => tr!(en:"Clear one color",zh:"彩贝能消除同色海货").into(),
        Meter::Order(a, b, n, _) => Label::Order(a, b, n),
        Meter::Arriving => tr!(en:"Safe passage!",zh:"引航成功！").into(),
        Meter::Lights(a, b, _) if a == b => tr!(en:"Aim at the boat",zh:"把光引向帆船").into(),
        Meter::Lights(a, b, n) => Label::Lamps(a, b, n),
        Meter::Rod(stage, held, pulling, red) => match stage {
            Cast::Ready => tr!(en:"Tap to cast",zh:"轻触水面抛竿"),
            Cast::Waiting => tr!(en:"Watch the float",zh:"等浮标下沉"),
            Cast::Bite if held => tr!(en:"Let go · Hold",zh:"松手，再按住"),
            Cast::Bite => tr!(en:"Hold now!",zh:"按住提竿！"),
            Cast::Reeling if pulling || red => tr!(en:"Let go!",zh:"松手卸力"),
            Cast::Reeling => tr!(en:"Hold to reel",zh:"按住收线"),
            Cast::Landed => tr!(en:"Caught!",zh:"钓到了！"),
            Cast::Snapped => tr!(en:"Line snapped",zh:"断线了"),
            Cast::Missed | Cast::Escaped => tr!(en:"Swam away",zh:"溜走了"),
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
        (true, true) => Label::Next(tr!(en:"Aboard",zh:"同行中"), perk),
        (true, false) => Label::Next(tr!(en:"Next tide",zh:"下一潮同行"), perk),
        (false, true) => Label::Next(tr!(en:"This tide",zh:"本潮结束后休息"), perk),
        (false, false) => perk.into(),
    }
}

fn specialty(fish: Companion, trained: bool) -> Phrase {
    use Companion::*;
    match (fish, trained) {
        (Clown, false) => tr!(en:"+1 wood per log",zh:"捡到漂木时，木材 +1"),
        (Clown, true) => tr!(en:"+2 wood per log",zh:"捡到漂木时，木材 +2"),
        (Flying, false) => tr!(en:"Swim speed +9",zh:"深水游速 +9"),
        (Flying, true) => tr!(en:"Swim speed +18",zh:"深水游速 +18"),
        (Puffer, false) => tr!(en:"Hit grace +0.5 s",zh:"受击保护 +0.5 秒"),
        (Puffer, true) => tr!(en:"Grace +1 s",zh:"受击保护 +1 秒"),
        (Lion, false) => tr!(en:"Claw damage +1",zh:"蟹钳伤害 +1"),
        (Lion, true) => tr!(en:"Claw +2",zh:"蟹钳伤害 +2"),
        (Seahorse, false) => tr!(en:"Block +0.1 s",zh:"格挡 +0.1 秒"),
        (Seahorse, true) => tr!(en:"Block +0.2 s",zh:"格挡 +0.2 秒"),
        (Angler, false) => tr!(en:"Pickup range +14",zh:"拾取范围 +14"),
        (Angler, true) => tr!(en:"Pickup range +28",zh:"拾取范围 +28"),
        (Butterfly, false) => tr!(en:"Rescue +4 wood",zh:"每救 1 人，木材 +4"),
        (Butterfly, true) => tr!(en:"Rescue +8 wood",zh:"每救 1 人，木材 +8"),
        (Jelly, false) => tr!(en:"Reload −0.14 s",zh:"装弹时间 −0.14 秒"),
        (Jelly, true) => tr!(en:"Load −0.28 s",zh:"装弹时间 −0.28 秒"),
        (Ray, false) => tr!(en:"Fires every 2 s",zh:"每 2 秒攻击一次"),
        (Ray, true) => tr!(en:"Fires every 1.5 s",zh:"每 1.5 秒攻击一次"),
    }
}
