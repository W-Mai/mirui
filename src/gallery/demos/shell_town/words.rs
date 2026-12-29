use crate::core::i18n::Phrase;
use crate::gallery::play::shell_town::{
    Build, Command, GEAR, GUIDE_PAGES, Gear, Hud, Menu, Notice, Page, Port, REST_COST, Route,
};
use crate::tr;
use core::fmt::{self, Display};

#[derive(Clone, Copy)]
pub(super) enum Label {
    Words(Phrase),
    Count(Phrase, u32),
    Time(u16),
    Logs(u16),
    Leg(u32, u16),
    Record(u32, u16),
    Hearts(u8, u8),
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
            Self::Count(p, n) => write!(f, "{p} {n}"),
            Self::Logs(n) => write!(f, "{n}"),
            Self::Time(s) => write!(f, "{:02}:{:02}", s / 60, s % 60),
            Self::Leg(n, wood) => write!(
                f,
                "{} {n} · {} {wood}",
                tr!(en:"Tide",zh:"潮次"),
                tr!(en:"Wood",zh:"木材")
            ),
            Self::Record(n, saved) => write!(
                f,
                "{} {n} · {} {saved}",
                tr!(en:"Best",zh:"最远"),
                tr!(en:"Saved",zh:"救援")
            ),
            Self::Hearts(n, max) => write!(
                f,
                "{} {n}/{max} · {}",
                tr!(en:"HP",zh:"生命"),
                tr!(en:"Bank all at port",zh:"返港存下全部木材")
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

pub(super) fn title(m: Menu) -> Phrase {
    match m.page {
        Page::Sea => island(m.trip.route),
        Page::Forge => tr!(en:"Workshop",zh:"壳上工坊"),
        Page::Haven if m.home.towns() == 0 => tr!(en:"Camp",zh:"潮汐营地"),
        Page::Haven => tr!(en:"First Port",zh:"初潮港"),
        Page::Chart => tr!(en:"Sea chart",zh:"航海图"),
        Page::Found => tr!(en:"Settle",zh:"旧壳筑港"),
        Page::Fleet => tr!(en:"Escort",zh:"选择援港"),
        Page::Guide => [
            tr!(en:"Low tide",zh:"退潮赶海"),
            tr!(en:"Brace",zh:"缩壳反击"),
            tr!(en:"Reefs",zh:"绕开岛礁"),
            tr!(en:"The lantern",zh:"夺回灯塔"),
            tr!(en:"Coming home",zh:"归航与筑港"),
        ][(m.selection % GUIDE_PAGES) as usize],
        Page::Landfall if m.trip.leg == 2 => tr!(en:"A new home",zh:"灯塔重燃"),
        Page::Landfall => tr!(en:"Safe ashore",zh:"平安过潮"),
        Page::Wreck => tr!(en:"Washed ashore",zh:"随浪归来"),
        Page::Pause => tr!(en:"Shell Town",zh:"壳上小镇"),
        Page::Retreat => tr!(en:"Turn back?",zh:"现在返航？"),
    }
}

pub(super) fn hint(h: Hud) -> Label {
    match h.notice {
        Notice::None => tr!(en:"",zh:""),
        Notice::Steering if h.wave == 1 && h.timber == 18 => {
            tr!(en:"Drag to collect 2 logs",zh:"拖动小蟹，捡两捆漂木")
        }
        Notice::Steering => tr!(en:"Hold to explore",zh:"按住拖动，探索新海岸"),
        Notice::Island => tr!(en:"Steer around this island",zh:"小岛挡路，贴边绕过去"),
        Notice::Shoal => tr!(en:"Sail dash skips shoals",zh:"装帆后，冲刺越过浅礁"),
        Notice::Cracked => tr!(en:"Counter to break the rock",zh:"缩壳反击能撞碎裂岩"),
        Notice::Equip => tr!(en:"Hold to explore the coast",zh:"装好了，按住拖动去远处看看"),
        Notice::High => tr!(en:"High tide! Keep moving",zh:"涨潮了，躲开冲撞"),
        Notice::Parry => tr!(en:"Release to block",zh:"快撞上时松手格挡"),
        Notice::Swipe => tr!(en:"Swipe to counter!",zh:"划一下，撞回去！"),
        Notice::Reflect => tr!(en:"Swipe to send it back!",zh:"朝灯塔划一下，弹回火球"),
        Notice::NewLamp => tr!(en:"Lamp plan unlocked",zh:"学会了制作水母灯"),
        Notice::NewMallet => tr!(en:"Mallet plan unlocked",zh:"学会了制作鲸骨槌"),
        Notice::Pet => tr!(en:"An urchin joined you!",zh:"小海胆成了你的伙伴"),
        Notice::Moonlit => tr!(en:"Moon pearls give 8 wood",zh:"月潮来了，捡珍珠换八根木头"),
        Notice::Safe => tr!(en:"Crew aboard!",zh:"船员已获救"),
        Notice::Rescue => tr!(en:"Sailor rescued!",zh:"救起船员，恢复一颗心"),
        Notice::Vitality => tr!(en:"A new heart!",zh:"船员加入，生命上限增加"),
        Notice::Split => tr!(en:"Light restored!",zh:"灯塔重燃！"),
        Notice::Refit => tr!(en:"Change gear in port",zh:"返港后可以改装装备"),
        Notice::Cargo => return Label::Count(tr!(en:"Salvaged",zh:"收到漂木"), h.amount.into()),
        Notice::Heal => tr!(en:"Heart restored",zh:"恢复一颗心"),
        Notice::Squall => tr!(en:"Lightning! Move!",zh:"快离开落雷区"),
        Notice::Locks => tr!(en:"Reflect 3 fireballs",zh:"反弹火球，打掉三把锁"),
        Notice::Last => tr!(en:"One heart left",zh:"只剩一颗心"),
    }
    .into()
}

pub(super) fn card(m: Menu, i: u8) -> Phrase {
    if m.page == Page::Forge {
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
        Page::Fleet => m.home.ports[m.selection as usize] != 0,
        _ => true,
    }
}

pub(super) fn action(m: Menu, c: Command) -> Label {
    use Command::*;
    match c {
        Aid if m.home.assist => tr!(en:"Assist on",zh:"辅助开"),
        Aid => tr!(en:"Assist off",zh:"辅助关"),
        Sound if m.home.quiet => tr!(en:"Sound off",zh:"音效关"),
        Sound => tr!(en:"Sound on",zh:"音效开"),
        Book => tr!(en:"Guide",zh:"玩法"),
        Other => tr!(en:"Retreat",zh:"提前返航"),
        Next if m.page == Page::Forge && m.selection >= 3 => tr!(en:"Basics",zh:"基础"),
        Next if m.page == Page::Forge => tr!(en:"Rare",zh:"图纸"),
        Next if m.selection + 1 == GUIDE_PAGES => tr!(en:"Done",zh:"知道了"),
        Next => tr!(en:"Next",zh:"下一页"),
        Claim if m.home.claimable() > 0 => {
            return Label::Count(tr!(en:"Take",zh:"收取"), m.home.claimable().into());
        }
        Upgrade => {
            let price = m
                .home
                .upgrade_price(Port::ALL[m.selection as usize])
                .unwrap_or(0);
            return if price > m.home.timber {
                Label::Count(tr!(en:"Need",zh:"还差木材"), (price - m.home.timber).into())
            } else {
                Label::Count(tr!(en:"Upgrade",zh:"升级"), price.into())
            };
        }
        Rest if m.trip.hearts >= m.home.max_hearts() => tr!(en:"Full HP",zh:"生命已满"),
        Rest if !m.home.can_rest(&m.trip) => tr!(en:"Low",zh:"木材少"),
        Rest => return Label::Count(tr!(en:"Heal",zh:"补心"), REST_COST.into()),
        Claim => tr!(en:"To sea",zh:"去赶海"),
        Fleet => tr!(en:"Fleet",zh:"船队"),
        Forge => tr!(en:"Gear",zh:"工坊"),
        Tide => tr!(en:"High tide",zh:"迎战"),
        Select(i) => card(m, i),
        Back => match m.page {
            Page::Retreat => tr!(en:"Stay",zh:"留下"),
            Page::Landfall => tr!(en:"Dock",zh:"返港"),
            _ => tr!(en:"Back",zh:"返回"),
        },
        Confirm => match m.page {
            Page::Sea | Page::Pause => tr!(en:"Resume",zh:"继续游玩"),
            Page::Chart => tr!(en:"Set sail",zh:"出航"),
            Page::Haven => tr!(en:"Sea chart",zh:"航海图"),
            Page::Wreck => tr!(en:"To port",zh:"回到港口"),
            Page::Landfall => tr!(en:"Deeper",zh:"再走一潮"),
            Page::Found => tr!(en:"Build port",zh:"在此筑港"),
            Page::Fleet if !available(m) => tr!(en:"Not built",zh:"尚未筑港"),
            Page::Fleet => tr!(en:"Send escort",zh:"派船接应"),
            Page::Retreat => tr!(en:"Retreat",zh:"确认返航"),
            Page::Guide => tr!(en:"Next",zh:"下一页"),
            Page::Forge => match m.home.offer(GEAR[m.selection as usize], m.trip.catch) {
                Build::Buy(n) => return Label::Count(tr!(en:"Build",zh:"安装"), n.into()),
                Build::Short(n) => return Label::Count(tr!(en:"Need",zh:"还差木材"), n.into()),
                Build::Locked => tr!(en:"Plan needed",zh:"还没拿到图纸"),
                Build::Equip => tr!(en:"Equip",zh:"免费安装"),
                Build::Remove => tr!(en:"Remove",zh:"免费卸下"),
            },
        },
    }
    .into()
}

pub(super) fn detail(m: Menu, second: bool) -> Label {
    match m.page {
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
            Route::Shoal => tr!(en:"Gather wood and rescue",zh:"赶海拾木，救援船员"),
            Route::Caldera => tr!(en:"Storms and puffers",zh:"雷暴与铁甲河豚"),
            Route::Fjord => tr!(en:"Slippery ice floes",zh:"冰面打滑，提前转向"),
            Route::Wreck => tr!(en:"Chest among the rocks",zh:"沉船礁里藏着宝箱"),
            Route::Temple => tr!(en:"Seek the shrine",zh:"守住遗迹，夺回灯塔"),
            Route::Mangrove => tr!(en:"Rescue stranded crews",zh:"在林中寻找落水船员"),
        },
        Page::Fleet if available(m) => match Port::ALL[m.selection as usize] {
            Port::Fishery => tr!(en:"+2 wood per return / rank",zh:"每升一级，归航多捞两木材"),
            Port::Mill => tr!(en:"Reload 0.08s faster / rank",zh:"每级缩短援船装填 0.08 秒"),
            Port::Beacon => tr!(en:"+0.04s to block per rank",zh:"每级延长格挡 0.04 秒"),
        },
        Page::Found | Page::Fleet => match Port::ALL[m.selection as usize] {
            Port::Fishery if m.home.towns() >= 3 => {
                tr!(en:"Two escorts and salvage",zh:"船坞壳 · 双船护航")
            }
            Port::Mill if m.home.towns() >= 3 => {
                tr!(en:"Turn and dash twice",zh:"轻壳 · 连续冲刺两次")
            }
            Port::Beacon if m.home.towns() >= 3 => {
                tr!(en:"Store a second counter",zh:"厚壳 · 多存一次反击")
            }
            Port::Fishery => tr!(en:"Extra driftwood on return",zh:"归航时捞回更多漂木"),
            Port::Mill => tr!(en:"A faster crossing",zh:"派船加快移动速度"),
            Port::Beacon => tr!(en:"Reveals a hidden chest",zh:"照亮隐藏的宝箱"),
        },
        Page::Pause if !second => {
            return Label::Leg(m.trip.cleared.saturating_add(1), m.trip.catch);
        }
        Page::Pause => return Label::Record(m.home.record, m.home.rescues),
        Page::Retreat if !second => {
            tr!(en:"Keep gear and half the haul",zh:"保留装备和本趟一半木材")
        }
        Page::Retreat => {
            return Label::Count(
                tr!(en:"To bring home",zh:"能带回木材"),
                (m.trip.catch / 2).into(),
            );
        }
        Page::Wreck if !second => {
            return Label::Count(tr!(en:"Saved wood",zh:"保住木材"), m.landed.into());
        }
        Page::Wreck => tr!(en:"Your gear is safe",zh:"装备和图纸都还在"),
        Page::Landfall if !second => return Label::Leg(m.trip.cleared, m.trip.catch),
        Page::Landfall if m.trip.leg == 2 => {
            tr!(en:"New shell and escort",zh:"新壳入手，旧家派船来援")
        }
        Page::Landfall => return Label::Hearts(m.trip.hearts, m.home.max_hearts()),
        Page::Guide => match (m.selection, second) {
            (0, false) => tr!(en:"Hold and steer to explore",zh:"按住拖动，沿海岸探索"),
            (0, true) => tr!(en:"Pick up logs to build gear",zh:"攒够二十根漂木造装备"),
            (1, false) => tr!(en:"Release before a hit",zh:"快撞上时松手，缩进壳里"),
            (1, true) => tr!(en:"Swipe when the shell glows",zh:"螺纹亮起时划动反击"),
            (2, false) => tr!(en:"Counter to smash cracked rock",zh:"反击能撞碎紫色裂岩"),
            (2, true) => tr!(en:"Sail dash skips blue shoals",zh:"装帆冲刺，越过蓝色浅礁"),
            (3, false) => tr!(en:"Catch fireballs in your shell",zh:"第三潮挡住章鱼的火球"),
            (3, true) => tr!(en:"Swipe to break three locks",zh:"划动弹回，击开三把锁"),
            (_, false) => tr!(en:"A new port every three tides",zh:"每过三潮，留下旧壳筑港"),
            (_, true) => tr!(en:"Rescue four for a heart",zh:"每救四人，多一颗心"),
        },
        _ => return Label::Record(m.home.record, m.home.rescues),
    }
    .into()
}
