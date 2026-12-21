use mirui::anim::TransformState;
use mirui::ecs::{DeltaTimeMs, Entity};
use mirui::input::event::focus::FocusState;
use mirui::input::event::scroll::ScrollOffset;
use mirui::prelude::*;
use mirui::types::Transform;
use mirui::ui::state::{InteractionState, UserState};
use mirui::ui::widgets::{Text, WidgetTransform};
use mirui::ui::{ComputedRect, Hidden, NodeOpacity, OffscreenRender, WidgetRoot};

#[component]
pub struct Speed(pub Fixed);
#[component]
pub struct Mark;
#[component]
pub struct Spin {
    pub speed: Fixed,
    pub active: bool,
}
#[component]
pub struct Big(pub i32, pub i32, pub i32, pub i32, pub i32);
#[component]
pub struct Out {
    pub count: u32,
    pub flag: bool,
    pub value: Fixed,
    pub number: i32,
}
#[component]
pub struct Copied;
#[component]
pub struct Doomed;

#[compose(export)]
pub fn panel() -> Entity {
    ui! {
        Column (id: "group") [
            Out { count: 0, flag: false, value: Fixed::ZERO, number: 0 },
            Copied,
        ] {
            View (id: "moving", width: 4, height: 4, bg_color: Color::rgb(255, 0, 0)) [
                Speed(Fixed::ONE),
                Mark,
                Spin {
                    speed: Fixed::ONE,
                    active: false,
                },
                Big(1, 2, 3, 4, 5),
                HitTarget,
            ]
            View (id: "hidden", width: 4, height: 4) [
                Speed(Fixed::ONE),
                Mark,
                Hidden,
                HitTarget,
                Doomed,
            ]
        } on Tap(resources::callback())
    }
}

#[system(export)]
pub fn tick(
    q: query!(Entity, mut Speed, mut TransformState, optional UserState; with Mark; with HitTarget; without Hidden;),
    c: commands!(),
    dt: res!(DeltaTimeMs),
    out: query!(mut Out),
) {
    let mut matched = 0u32;
    for (e, mut speed, mut tr, opt) in q {
        matched += 1;
        if let Some(_user) = opt {
            c.insert(e, UserState::Errored);
        }
        speed.0 += Fixed::from_int(dt.0 as i32);
        tr.tx += Fixed::ONE;
        c.insert(
            e,
            Spin {
                speed: speed.0,
                active: true,
            },
        );
        c.insert(e, Big(1, 2, 3, 4, 6));
        c.insert(e, Mark);
        c.insert(e, HitTarget);
    }
    for mut o in out {
        o.count = matched;
    }
}

#[compose(export)]
pub fn probe(target: Entity) -> Entity {
    let width = if let Some(speed) = com!(target, Speed) {
        speed.0
    } else {
        Fixed::ONE
    };
    ui! {
        View (id: "probe", width: Dimension::Px(width), height: 2)
    }
}

#[system(export)]
pub fn style(
    q: query!(mut Style; with Mark; without Hidden;),
    rects: query!(ComputedRect),
    out: query!(mut Out),
) {
    for mut s in q {
        s.layout.left = Dimension::Px(Fixed::from_int(2));
        s.layout.row_gap = Dimension::Px(Fixed::ONE);
        s.layout.direction = FlexDirection::Column;
        s.border_width += Fixed::ONE;
        s.bg_color = Some(Color::rgb(255, 0, 0).into());
    }
    for rect in rects {
        if rect.0.w > Fixed::ZERO {
            for mut o in out {
                o.value = rect.0.w;
            }
            return;
        }
    }
}

#[system(export)]
pub fn access(
    focus: res!(FocusState),
    q: query!(Entity, mut Speed; without Hidden;),
    out: query!(mut Out),
) {
    let mut seen = Fixed::ZERO;
    if let Some(e) = focus.focused {
        if let Some((_, mut speed)) = q.get(e) {
            speed.0 += Fixed::ONE;
        }
        if let Some((_, speed)) = q.get(e) {
            seen = speed.0;
        }
    }
    for mut o in out {
        o.value = seen;
    }
}

#[system(export)]
pub fn cursor(q: query!(Entity, Speed), all: query!(Speed), out: query!(mut Out)) {
    let mut count = 0u32;
    for (_, &_) in q {
        count += 1;
        if count == 1 {
            continue;
        }
        break;
    }
    for _ in all {
        count += 1;
    }
    for mut o in out {
        o.count = count;
    }
}

#[event]
pub fn resources(
    e: entity!(),
    dt: res!(DeltaTimeMs),
    root: res!(WidgetRoot),
    motion: res!(MotionPolicy),
    focus: res!(FocusState),
    out: query!(mut Out),
) {
    let mut seen = 0u32;
    if root.0 != e && focus.focused == Some(e) && *motion == MotionPolicy::Reduced {
        seen = dt.0 as u32;
    }
    for mut o in out {
        o.count = seen;
    }
}

#[system(export)]
pub fn builtins(
    effects: query!(mut OffscreenRender),
    opacities: query!(mut NodeOpacity),
    text: query!(mut Text),
    interaction: query!(InteractionState),
    out: query!(mut Out),
) {
    for mut fx in effects {
        fx.scale += Fixed::ONE;
    }
    for mut op in opacities {
        op.0 = 100;
    }
    for mut t in text {
        let _ = t.try_set_str("updated");
    }
    let mut hovered = false;
    for state in interaction {
        if *state == InteractionState::Hovered {
            hovered = true;
        }
    }
    for mut o in out {
        o.flag = hovered;
    }
}

#[system(export)]
pub fn optional(focus: res!(optional FocusState), out: query!(mut Out)) {
    let mut unfocused = false;
    if let Some(value) = focus {
        unfocused = value.focused.is_none();
    }
    for mut o in out {
        o.flag = unfocused;
    }
}

#[system(export)]
pub fn copy(
    focus: res!(FocusState),
    targets: query!(Entity; with Copied;),
    q: query!(Text),
    c: commands!(),
) {
    if let Some(src) = focus.focused {
        for e in targets {
            if let Some(t) = q.get(src) {
                let _ = t.is_localized();
            }
            c.insert(
                e,
                ScrollOffset {
                    x: Fixed::from_int(3),
                    y: Fixed::ZERO,
                },
            );
            c.insert(
                e,
                WidgetTransform(Transform::translate(Fixed::from_int(3), Fixed::ZERO)),
            );
        }
    }
}

#[system(export)]
pub fn invalid_command(focus: res!(FocusState), c: commands!()) {
    if let Some(e) = focus.focused {
        c.insert(e, Hidden);
        c.insert(e, OffscreenRender::with_scale(Fixed::ZERO));
    }
}

#[system(export)]
pub fn remove(focus: res!(FocusState), c: commands!()) {
    if let Some(e) = focus.focused {
        c.remove::<HitTarget>(e);
        c.remove::<Spin>(e);
    }
}

#[system(export)]
pub fn despawn(focus: res!(FocusState), c: commands!()) {
    if let Some(e) = focus.focused {
        c.despawn(e);
    }
}

#[system(export)]
pub fn insert(focus: res!(FocusState), c: commands!()) {
    if let Some(e) = focus.focused {
        c.insert(e, HitTarget);
    }
}

#[system(export)]
pub fn trap(
    focus: res!(FocusState),
    others: query!(Entity; with Doomed;),
    dt: res!(DeltaTimeMs),
    c: commands!(),
    out: query!(mut Out),
) {
    if let Some(e) = focus.focused {
        c.insert(e, Hidden);
        c.remove::<Spin>(e);
        for other in others {
            c.despawn(other);
        }
        let result = 1u32 / dt.0 as u32;
        for mut o in out {
            o.count = result;
        }
    }
}

// Only the first row: the loop ends after it.
#[allow(clippy::never_loop)]
#[system(export)]
pub fn update_local(q: query!(mut Big, mut Spin), out: query!(mut Out)) {
    for (mut big, mut spin) in q {
        big.4 += 1;
        spin.active = false;
        for mut o in out {
            o.number = big.4;
        }
        return;
    }
}

#[system(export)]
pub fn count_style(q: query!(Style), out: query!(mut Out)) {
    let mut count = 0u32;
    for _ in q {
        count += 1;
    }
    for mut o in out {
        o.count = count;
    }
}

#[system(export)]
pub fn empty(q: query!(Speed; with Hidden; without HitTarget;), out: query!(mut Out)) {
    let mut none = true;
    for _ in q {
        none = false;
    }
    for mut o in out {
        o.flag = none;
    }
}
