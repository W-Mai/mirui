use crate::anim::{PropertyAnimationPool, Transition};
use crate::ecs::{Entity, World};
use crate::input::event::gesture::Tap;
use crate::render::command::DrawCommand;
use crate::types::{Color, Fixed, Rect};
use crate::ui::ComputedRect;
use crate::ui::property::PropertyChange;
use crate::ui::theme::{ColorToken, ThemedColor};

crate::input::event::contract::widget_events! {
    Switch;
    Toggled as "SwitchToggled" { now: bool },
}

#[mirui::native(component)]
#[crate::component]
#[derive(Clone)]
pub struct Switch {
    pub on: bool,
    pub on_color: ThemedColor,
    pub off_color: ThemedColor,
    pub thumb_color: ThemedColor,
}

#[mirui::native]
impl Default for Switch {
    fn default() -> Self {
        Self {
            on: false,
            on_color: ThemedColor::Token(ColorToken::Success),
            off_color: ThemedColor::Token(ColorToken::SurfaceVariant),
            thumb_color: ThemedColor::Token(ColorToken::OnPrimary),
        }
    }
}

#[mirui::native]
impl Switch {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_on_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.on_color = color.into();
        self
    }

    pub fn with_off_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.off_color = color.into();
        self
    }

    pub fn with_thumb_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.thumb_color = color.into();
        self
    }

    pub fn toggle(&mut self) {
        self.on = !self.on;
    }

    #[native(skip)]
    pub fn build() -> SwitchBuilder {
        SwitchBuilder {
            switch: Switch::new(),
            style: (),
            properties: (),
            bindings: (),
        }
    }
}

pub struct SwitchBuilder<P = (), B = (), S = ()> {
    switch: Switch,
    style: S,
    properties: P,
    bindings: B,
}

impl<P, B, S> SwitchBuilder<P, B, S> {
    pub fn on(mut self, on: bool) -> Self {
        self.switch.on = on;
        self
    }

    pub fn on_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.switch.on_color = color.into();
        self
    }

    pub fn off_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.switch.off_color = color.into();
        self
    }

    pub fn thumb_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.switch.thumb_color = color.into();
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(SwitchBuilder, Switch, data(switch));

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for SwitchBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> ((S, P), B) {
        crate::anim::PropertyAnimationPool::install_field_driver(world);
        crate::ui::view::insert_component(world, entity, self.switch);

        ((self.style, self.properties), self.bindings)
    }
}

#[crate::component]
struct SwitchPresentation {
    on: bool,
    bg_t: Fixed,
    thumb_t: Fixed,
}

fn endpoint(on: bool) -> Fixed {
    if on { Fixed::ONE } else { Fixed::ZERO }
}

#[inline]
fn switch_thumb_margin(height: Fixed) -> Fixed {
    if height >= Fixed::from_int(12) {
        Fixed::from_int(3)
    } else {
        (height / Fixed::from_int(8))
            .floor()
            .clamp(Fixed::ZERO, Fixed::from_int(3))
    }
}

#[crate::view(
    component = Switch,
    name = "Switch",
    priority = 60,
    input = (switch_tap::callback(), switch_key::callback())
)]
fn switch_render(
    rows: query!(Switch, optional SwitchPresentation),
    entity: entity!(),
    theme: res!(crate::ui::Theme),
    paint: paint!(),
) {
    let Some((s, presentation)) = rows.get(entity) else {
        return;
    };
    let state = paint.state();
    let rect = paint.padding_rect();
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return;
    }
    let on_color = s.on_color.resolve_in(&theme, state);
    let off_color = s.off_color.resolve_in(&theme, state);
    let thumb_color = s.thumb_color.resolve_in(&theme, state);
    let cap_radius = rect.h / Fixed::from_int(2);

    let end = endpoint(s.on);
    let (bg_t, thumb_t) = presentation
        .filter(|presentation| presentation.on == s.on)
        .map_or((end, end), |presentation| {
            (presentation.bg_t, presentation.thumb_t)
        });
    let track_color = Color::lerp(off_color, on_color, bg_t);
    paint.draw(&DrawCommand::Fill {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad_for(rect),
        color: track_color,
        radius: cap_radius,
        opa: 255,
    });

    let thumb_margin = switch_thumb_margin(rect.h);
    let thumb_size = (rect.h - thumb_margin * Fixed::from_int(2)).max(Fixed::ZERO);
    let off_x = thumb_margin;
    let on_x = rect.w - thumb_size - thumb_margin;
    let thumb_x = off_x + (on_x - off_x) * thumb_t.clamp(Fixed::ZERO, Fixed::ONE);
    let thumb_rect = Rect {
        x: rect.x + thumb_x,
        y: rect.y + thumb_margin,
        w: thumb_size,
        h: thumb_size,
    };
    paint.draw(&DrawCommand::Fill {
        area: thumb_rect,
        transform: paint.transform(),
        quad: paint.quad_for(thumb_rect),
        color: thumb_color,
        radius: thumb_size / Fixed::from_int(2),
        opa: 255,
    });
}

#[crate::event]
fn switch_tap(
    node: entity!(),
    _tap: event!(Tap),
    switches: query!(Switch),
    commands: commands!(),
) -> bool {
    let Some(switch) = switches.get(node) else {
        return false;
    };
    let now = !switch.on;
    commands.set::<crate::ui::property::prop::SwitchOn>(node, now);
    commands.emit(node, Toggled { now });
    true
}

#[crate::event]
fn switch_key(
    node: entity!(),
    event: event!(crate::input::event::input::Key),
    switches: query!(Switch),
    commands: commands!(),
) -> bool {
    let Some(switch) = switches.get(node) else {
        return false;
    };
    let mods = event.modifiers.unwrap_or_default();
    if mods.control || mods.alt || mods.meta {
        return false;
    }
    let activate = event.code == crate::input::event::input::KEY_RETURN
        || event.code == u32::from(b' ')
        || matches!(
            event.physical,
            Some(
                crate::input::event::input::PhysicalKey::Enter
                    | crate::input::event::input::PhysicalKey::NumpadEnter
                    | crate::input::event::input::PhysicalKey::Space
            )
        );
    if !activate {
        return false;
    }
    if event.pressed {
        let now = !switch.on;
        commands.set::<crate::ui::property::prop::SwitchOn>(node, now);
        commands.emit(node, Toggled { now });
    }
    true
}

pub(crate) fn set_switch_on(
    world: &mut World,
    entity: Entity,
    on_now: bool,
) -> Option<PropertyChange> {
    let old_on = world.get::<Switch>(entity)?.on;
    if old_on == on_now {
        return Some(PropertyChange::Unchanged);
    }
    world
        .get_mut_with_change::<Switch>(entity, crate::ecs::world::ComponentChangeKind::Visual)?
        .on = on_now;
    let target = endpoint(on_now);
    let laid_out = world.has::<ComputedRect>(entity);
    if world
        .get::<SwitchPresentation>(entity)
        .is_none_or(|presentation| presentation.on != old_on)
    {
        let initial = endpoint(if laid_out { old_on } else { on_now });
        world.insert(
            entity,
            SwitchPresentation {
                on: on_now,
                bg_t: initial,
                thumb_t: initial,
            },
        );
    } else {
        world
            .get_mut_with_change::<SwitchPresentation>(
                entity,
                crate::ecs::world::ComponentChangeKind::Visual,
            )?
            .on = on_now;
    }
    let transition = |duration| {
        if laid_out {
            Transition::spring(duration, Fixed::ZERO)
        } else {
            Transition::immediate()
        }
    };
    PropertyAnimationPool::animate_field::<SwitchPresentation, Fixed>(
        world,
        entity,
        0,
        (|s| &s.bg_t, |s| &mut s.bg_t),
        target,
        transition(250),
        PropertyChange::Visual,
    );
    PropertyAnimationPool::animate_field::<SwitchPresentation, Fixed>(
        world,
        entity,
        1,
        (|s| &s.thumb_t, |s| &mut s.thumb_t),
        target,
        transition(200),
        PropertyChange::Visual,
    );
    Some(PropertyChange::Visual)
}

fn apply_leaf_intrinsic(
    world: &World,
    entity: Entity,
    style: &crate::ui::Style,
    _layout: &crate::ui::layout::LayoutStyle,
    node: &mut crate::ui::layout::SnapshotNode,
) {
    if node.intrinsic_width().is_some()
        || node.intrinsic_height().is_some()
        || !world.has::<Switch>(entity)
    {
        return;
    }
    let lh = crate::ui::render_system::resolve_inherited_line_height(world, entity, style);
    let aspect = crate::ui::render_system::display_pixel_aspect(world);
    let ih = (lh * Fixed::from_int(5) / Fixed::from_int(4))
        .round()
        .max(Fixed::ONE);
    let iw = (ih * Fixed::from_int(2) / aspect)
        .round()
        .max(Fixed::from_int(2));
    let bw2 = style.border_inset() * Fixed::from_int(2);
    node.set_intrinsic_size(iw + bw2, ih + bw2);
}

pub(crate) use switch_render::declaration as view_declaration;
pub fn view() -> crate::ui::View {
    switch_render::view()
        .with_setup(crate::anim::property::PropertyAnimationPool::install_field_driver)
        .with_leaf_intrinsic(apply_leaf_intrinsic, true)
        .with_cursor(|_, _, _, enabled, _| enabled.then_some(crate::surface::CursorIcon::Pointer))
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/switch.rs"]
mod tests;
