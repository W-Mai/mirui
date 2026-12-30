use crate::core::i18n::{self, Locale, Phrase};
use crate::gallery::play::marble_workshop::{Choice, Marble, Menu, Page, Theme};
use crate::tr;
use core::fmt::{self, Display};

#[derive(Clone, Copy)]
pub(super) enum Label {
    Words(Phrase),
    Counter(u32),
    Count(u8),
    Stage(Theme, u32),
    Best(u32),
    Swap(Marble),
    Attempts(u32),
}

impl From<Phrase> for Label {
    fn from(w: Phrase) -> Self {
        Self::Words(w)
    }
}

impl Display for Label {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let zh = i18n::locale() == Locale::ZhCn;
        match *self {
            Self::Words(p) => p.fmt(f),
            Self::Count(n) => n.fmt(f),
            Self::Counter(n) if n <= 9 => write!(f, "{n} / 9"),
            Self::Counter(n) => write!(f, "{n}"),
            Self::Stage(theme, n) if zh => write!(f, "{}  ·  第{n}关", chapter(theme)),
            Self::Stage(theme, n) => write!(f, "{}  ·  {n}", chapter(theme)),
            Self::Best(n) if zh => write!(f, "最好成绩  {n} 关"),
            Self::Best(n) => write!(f, "Best  {n}"),
            Self::Swap(m) if zh => write!(f, "把{}放在哪？", ball(m)),
            Self::Swap(m) => write!(f, "Load {}", ball(m)),
            Self::Attempts(n) if zh => write!(f, "过了 {n} 关"),
            Self::Attempts(n) => write!(f, "{n} cleared"),
        }
    }
}

pub(super) fn chapter(t: Theme) -> Phrase {
    use Theme::*;
    match t {
        Candy => tr!(en:"Candy",zh:"软糖"),
        Forge => tr!(en:"Forge",zh:"熔炉"),
        Pond => tr!(en:"Pond",zh:"荷塘"),
        Magnet => tr!(en:"Magnet",zh:"磁力台"),
        Windows => tr!(en:"Popups",zh:"弹窗"),
        Ink => tr!(en:"Ink",zh:"破格"),
        Pocket => tr!(en:"Kitten",zh:"口袋猫"),
        Theatre => tr!(en:"Puppets",zh:"皮影戏"),
        Hotpot => tr!(en:"Hotpot",zh:"火锅"),
        Deep => tr!(en:"Abyss",zh:"深海"),
        Flats => tr!(en:"Flats",zh:"公寓"),
        Vinyl => tr!(en:"Vinyl",zh:"跳针"),
    }
}

fn ball(m: Marble) -> Phrase {
    match m {
        Marble::Plain => tr!(en:"Plain",zh:"普通珠"),
        Marble::Iron => tr!(en:"Iron",zh:"铁珠"),
        Marble::Volt => tr!(en:"Volt",zh:"电珠"),
        Marble::Ember => tr!(en:"Fire",zh:"火珠"),
    }
}

pub(super) fn title(m: Menu) -> Label {
    match m.page {
        Page::Play => Label::Counter(m.run.stage),
        Page::Pause => Label::Stage(m.run.theme, m.run.stage),
        Page::Guide => chapter(m.run.theme).into(),
        Page::Order if m.run.capacity() == 1 => tr!(en:"Marbles",zh:"弹珠").into(),
        Page::Order => tr!(en:"Firing order",zh:"发射顺序").into(),
        Page::Reset => tr!(en:"Start over?",zh:"重新开始？").into(),
        Page::Choose => tr!(en:"Chapters",zh:"选章节").into(),
        Page::Next if m.run.stage == 10 => tr!(en:"Encore",zh:"继续挑战").into(),
        Page::Next => tr!(en:"Next chapter",zh:"下一章").into(),
        Page::Reward if m.run.stage == 9 => tr!(en:"Nine stages cleared",zh:"九关全过了").into(),
        Page::Reward => tr!(en:"Upgrades",zh:"升级").into(),
        Page::Replace(ball) => Label::Swap(ball),
        Page::Lost => tr!(en:"Over the line",zh:"越线了").into(),
    }
}

pub(super) fn action(m: Menu, slot: u8) -> Phrase {
    let back = tr!(en:"Back",zh:"返回");
    match m.page {
        Page::Pause => match slot {
            0 => tr!(en:"Resume",zh:"继续"),
            1 => tr!(en:"Marbles",zh:"弹珠"),
            2 => tr!(en:"How to play",zh:"玩法"),
            3 if m.run.muted => tr!(en:"Sound off",zh:"音效关"),
            3 => tr!(en:"Sound on",zh:"音效开"),
            _ if m.fresh() => tr!(en:"Chapters",zh:"选章节"),
            _ => tr!(en:"New run",zh:"重新开始"),
        },
        Page::Order | Page::Replace(_) if slot < m.run.capacity() => {
            ball(m.run.rack[slot as usize])
        }
        Page::Choose | Page::Next if slot < 12 => chapter(Theme::ALL[slot as usize]),
        Page::Reset if slot == 1 => tr!(en:"New run",zh:"重新开始"),
        Page::Lost => tr!(en:"Play again",zh:"再来一局"),
        Page::Reward if slot < 3 => match m.run.offers()[slot as usize] {
            Choice::Load(b) => ball(b),
            Choice::Enhance(Marble::Iron) => tr!(en:"Drill",zh:"穿甲"),
            Choice::Enhance(Marble::Volt) => tr!(en:"Chain",zh:"连锁闪电"),
            Choice::Enhance(_) => tr!(en:"Fireball",zh:"爆燃"),
            Choice::Spring => tr!(en:"Spring",zh:"弹簧"),
            Choice::Bank => tr!(en:"Rails",zh:"弹力墙"),
            Choice::Brake => tr!(en:"Frost",zh:"冰盾"),
        },
        _ => back,
    }
}

pub(super) fn reward(m: Menu, slot: u8) -> Phrase {
    match m.run.offers()[slot as usize] {
        Choice::Load(Marble::Iron) if m.run.upgraded(Marble::Iron) => {
            tr!(en:"Pierce the first foe",zh:"穿透第一个小怪")
        }
        Choice::Load(Marble::Ember) if m.run.upgraded(Marble::Ember) => {
            tr!(en:"Wider blast",zh:"撞上目标时大范围爆炸")
        }
        Choice::Load(Marble::Volt) if m.run.upgraded(Marble::Volt) => {
            tr!(en:"Shock two foes",zh:"撞钉时电击两个敌人")
        }
        Choice::Load(Marble::Iron) => tr!(en:"Pierce one shield",zh:"打穿第一面盾"),
        Choice::Load(Marble::Volt) => tr!(en:"Pins shock nearby foes",zh:"撞钉时电击附近的敌人"),
        Choice::Load(Marble::Ember) => tr!(en:"Blast on impact",zh:"撞上目标时爆炸"),
        Choice::Enhance(Marble::Iron) => tr!(en:"Iron pierces a foe",zh:"铁珠穿透第一个小怪"),
        Choice::Enhance(Marble::Volt) => tr!(en:"Volt hits two foes",zh:"电珠能电到两个敌人"),
        Choice::Enhance(Marble::Ember) => tr!(en:"Bigger fire blasts",zh:"火珠爆炸范围变大"),
        Choice::Spring => tr!(en:"Boost the first ramp",zh:"第一次撞弹板时弹得更高"),
        Choice::Bank => tr!(en:"Bounce faster off walls",zh:"撞墙后加速"),
        Choice::Brake => tr!(en:"Stop one losing turn",zh:"挡住一次越线"),
        _ => tr!(en:"",zh:""),
    }
}

pub(super) fn note(m: Menu) -> Label {
    match m.page {
        Page::Reset => tr!(en:"This run will end.",zh:"当前进度会清空").into(),
        Page::Order if !m.can_swap() => tr!(en:"",zh:"").into(),
        Page::Order if m.first.is_some() => {
            tr!(en:"Swap with which marble?",zh:"和哪颗换？").into()
        }
        Page::Order => tr!(en:"Tap two to swap",zh:"点两颗球换位置").into(),
        Page::Replace(_) => tr!(en:"Replace a marble",zh:"选一颗换掉").into(),
        Page::Lost => Label::Attempts(m.run.stage - 1),
        Page::Reward if m.run.adds_slot() => tr!(en:"+1 shot per turn",zh:"每轮多一颗球").into(),
        Page::Pause if m.jade || m.run.best == 0 => guide(m, 3).into(),
        _ => Label::Best(m.run.best),
    }
}

pub(super) fn detail(m: Menu, i: u8) -> Label {
    if m.page == Page::Order {
        Label::Count(m.fittings()[i as usize])
    } else {
        guide(m, i).into()
    }
}

pub(super) fn guide(m: Menu, row: u8) -> Phrase {
    if row == 0 {
        return tr!(en:"Drag to aim. Release to fire.",zh:"拖动瞄准，松手发射。");
    }
    if row == 1 {
        return tr!(en:"Fire when the ball returns.",zh:"球滚回来就能再打。");
    }
    if row == 2 {
        return tr!(en:"Keep foes above the red line.",zh:"别让目标越过红线。");
    }
    use Theme::*;
    match m.run.theme {
        Candy => tr!(en:"Jelly pads launch you higher.",zh:"撞软糖能弹得更高。"),
        Forge => tr!(en:"Coils carry the spark.",zh:"打线圈能隔墙电到蝙蝠。"),
        Pond => tr!(en:"Leaves flip after a hit.",zh:"荷叶每撞一次翻一次面。"),
        Magnet => tr!(en:"Magnets pull shields off.",zh:"打中磁铁能吸走钢盾。"),
        Windows => tr!(en:"Hit X to close a window.",zh:"打中叉号能直接消灭虫子。"),
        Ink => tr!(en:"Break a frame to open a lane.",zh:"撞碎画框就能穿过去。"),
        Pocket => tr!(en:"Aim for the thread's middle.",zh:"打在金线中间弹得最高。"),
        Theatre if m.jade => tr!(en:"Hit the jade under the chin.",zh:"打掉龙下巴的玉扣。"),
        Theatre => tr!(en:"Lanterns hurt nearby lions.",zh:"灯笼爆炸能炸到旁边的狮子。"),
        Hotpot => tr!(en:"Beef rolls speed up the ball.",zh:"穿过肥牛卷能加速。"),
        Deep => tr!(en:"Moving rings bend your shot.",zh:"磁环会让球转弯。"),
        Flats => tr!(en:"Light every window.",zh:"打亮所有的灯。"),
        Vinyl => tr!(en:"Light the dots. Hit the eye.",zh:"点亮圆靶，从缺口打眼睛。"),
    }
}
