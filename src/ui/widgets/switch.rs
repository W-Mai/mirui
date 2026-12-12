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
            style: None,
            properties: (),
            bindings: (),
        }
    }
}

pub struct SwitchBuilder<P = (), B = ()> {
    switch: Switch,
    style: Option<crate::ui::Style>,
    properties: P,
    bindings: B,
}

impl<P, B> SwitchBuilder<P, B> {
    pub fn style(mut self, style: crate::ui::Style) -> Self {
        self.style = Some(style);
        self
    }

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

crate::ui::recipe::widget_builder_bindings!(SwitchBuilder, Switch, switch, style);

impl<P: crate::__macro_support::PropertyBindings, B: crate::__macro_support::EntityEventBindings>
    crate::ui::recipe::WidgetRecipe for SwitchBuilder<P, B>
{
    type Properties = P;
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> (P, B) {
        crate::ui::view::insert_component(world, entity, self.switch);
        if let Some(style) = self.style {
            world.insert(entity, style);
        }
        (self.properties, self.bindings)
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

const SWITCH_THUMB_MARGIN: Fixed = Fixed::from_int(3);

#[crate::view(
    component = Switch,
    name = "Switch",
    priority = 60,
    input = switch_tap::callback()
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
    let rect = paint.rect();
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
        quad: paint.quad(),
        color: track_color,
        radius: cap_radius,
        opa: 255,
    });

    let thumb_size = (rect.h - SWITCH_THUMB_MARGIN * Fixed::from_int(2)).max(Fixed::ZERO);
    let off_x = SWITCH_THUMB_MARGIN;
    let on_x = rect.w - thumb_size - SWITCH_THUMB_MARGIN;
    let thumb_x = off_x + (on_x - off_x) * thumb_t.clamp(Fixed::ZERO, Fixed::ONE);
    paint.draw(&DrawCommand::Fill {
        area: Rect {
            x: rect.x + thumb_x,
            y: rect.y + SWITCH_THUMB_MARGIN,
            w: thumb_size,
            h: thumb_size,
        },
        transform: paint.transform(),
        quad: paint.quad(),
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

pub(crate) use switch_render::declaration as view_declaration;
pub use switch_render::view;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::event::gesture::GestureEvent;
    use crate::render::renderer::{RenderError, Renderer};
    use crate::test_support::tracked_allocations;
    use crate::types::{Point, Transform};
    use crate::ui::dirty::VisualDirty;
    use crate::ui::theme::WidgetState;
    use crate::ui::view::PaintCtx;
    use crate::ui::{Style, Theme};

    #[derive(Clone, Copy, Debug, PartialEq)]
    struct FillTrace {
        area: Rect,
        clip: Rect,
        transform: Transform,
        quad: Option<[Point; 4]>,
        color: Color,
        radius: Fixed,
        opa: u8,
    }

    #[derive(Default)]
    struct Trace {
        fills: [Option<FillTrace>; 2],
        draws: usize,
        failure: Option<(usize, RenderError)>,
    }

    impl Renderer for Trace {
        type TargetState = ();

        fn route(
            &self,
            _: &::mirui::render::DrawRequest<'_, '_>,
        ) -> Result<::mirui::render::RenderRoute, ::mirui::render::RenderError> {
            Ok(::mirui::render::RenderRoute::Native)
        }

        fn submit(&mut self, draw: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            let request = &draw.request();
            let DrawCommand::Fill {
                area,
                transform,
                quad,
                color,
                radius,
                opa,
            } = *request.command
            else {
                panic!("unexpected Switch request");
            };
            let index = self.draws;
            self.fills[index] = Some(FillTrace {
                area,
                clip: request.clip,
                transform,
                quad,
                color,
                radius,
                opa,
            });
            self.draws += 1;
            match self.failure {
                Some((at, error)) if at == index => Err(error),
                _ => Ok(()),
            }
        }

        fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
            Ok(())
        }
    }

    #[test]
    fn render_refetches_optional_animation_data_and_live_geometry_without_allocating() {
        let mut world = World::new();
        let entity = world.spawn_empty();
        let render = view().render().unwrap();
        let style = Style::default();
        let clip = Rect::new(9, 13, 10, 8);
        let transform = Transform::translate(Fixed::from_int(5), Fixed::from_int(9));
        let quad = Some([
            Point::new(7, 11),
            Point::new(61, 11),
            Point::new(61, 35),
            Point::new(7, 35),
        ]);
        let half = Fixed::from_f32(0.5);

        for theme in [Theme::dark(), Theme::light()] {
            world.insert_resource(theme);
            for state in [
                WidgetState::Enabled,
                WidgetState::Hovered,
                WidgetState::Disabled,
            ] {
                for (on, width, presentation, expected_x, expected_t) in [
                    (false, 54, None, 3, Fixed::ZERO),
                    (true, 54, None, 33, Fixed::ONE),
                    (true, 96, None, 75, Fixed::ONE),
                    (true, 54, Some(half), 18, half),
                    (true, 96, Some(half), 39, half),
                ] {
                    let mut switch = Switch::new();
                    switch.on = on;
                    world.insert(entity, switch);
                    if let Some(t) = presentation {
                        world.insert(
                            entity,
                            SwitchPresentation {
                                on,
                                bg_t: t,
                                thumb_t: t,
                            },
                        );
                    } else {
                        world.remove::<SwitchPresentation>(entity);
                    }
                    assert!(!world.has::<ComputedRect>(entity));
                    let theme = world.resource::<Theme>().unwrap();
                    let track_color = Color::lerp(
                        theme.resolve_in(ColorToken::SurfaceVariant, state),
                        theme.resolve_in(ColorToken::Success, state),
                        expected_t,
                    );
                    let thumb_color = theme.resolve_in(ColorToken::OnPrimary, state);
                    let rect = Rect::new(7, 11, width, 24);
                    for _ in 0..2 {
                        let mut trace = Trace::default();
                        {
                            let mut paint = PaintCtx::new(
                                &mut trace, &style, &rect, &clip, transform, quad, state,
                            );
                            assert_eq!(
                                tracked_allocations(|| render(&world, entity, &mut paint)),
                                0
                            );
                            assert_eq!(paint.error(), None);
                        }
                        assert_eq!(trace.draws, 2);
                        assert_eq!(
                            trace.fills,
                            [
                                Some(FillTrace {
                                    area: rect,
                                    clip,
                                    transform,
                                    quad,
                                    color: track_color,
                                    radius: Fixed::from_int(12),
                                    opa: 255,
                                }),
                                Some(FillTrace {
                                    area: Rect::new(7 + expected_x, 14, 18, 18),
                                    clip,
                                    transform,
                                    quad,
                                    color: thumb_color,
                                    radius: Fixed::from_int(9),
                                    opa: 255,
                                }),
                            ]
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn render_skips_missing_switch_and_retains_first_error_without_allocating() {
        let mut world = World::new();
        world.insert_resource(Theme::dark());
        let entity = world.spawn_empty();
        let render = view().render().unwrap();
        let style = Style::default();
        let rect = Rect::new(7, 11, 54, 24);
        let mut trace = Trace::default();
        {
            let mut paint = PaintCtx::new(
                &mut trace,
                &style,
                &rect,
                &rect,
                Transform::IDENTITY,
                None,
                WidgetState::Enabled,
            );
            for _ in 0..2 {
                assert_eq!(
                    tracked_allocations(|| render(&world, entity, &mut paint)),
                    0
                );
                assert_eq!(paint.error(), None);
            }
        }
        assert_eq!(trace.draws, 0);
        assert_eq!(trace.fills, [None, None]);

        world.insert(entity, Switch::new());
        for failure_at in [0, 1] {
            for _ in 0..2 {
                let mut trace = Trace {
                    failure: Some((failure_at, RenderError::BackendFailure)),
                    ..Trace::default()
                };
                {
                    let mut paint = PaintCtx::new(
                        &mut trace,
                        &style,
                        &rect,
                        &rect,
                        Transform::IDENTITY,
                        None,
                        WidgetState::Enabled,
                    );
                    for _ in 0..2 {
                        assert_eq!(
                            tracked_allocations(|| render(&world, entity, &mut paint)),
                            0
                        );
                        assert_eq!(paint.error(), Some(RenderError::BackendFailure));
                    }
                }
                assert_eq!(trace.draws, failure_at + 1);
                assert!(trace.fills[0].is_some());
                assert_eq!(trace.fills[1].is_some(), failure_at == 1);
            }
        }
    }

    #[derive(Default)]
    struct ToggleTrace {
        calls: usize,
        on: bool,
    }

    #[crate::event]
    fn record_toggle(input: event!(Toggled), trace: res!(mut ToggleTrace)) {
        trace.calls += 1;
        trace.on = input.now;
    }

    #[crate::event]
    fn remove_switch(node: entity!(), values: query!(Switch, VisualDirty), commands: commands!()) {
        assert!(values.get(node).is_some());
        commands.despawn(node);
    }

    #[test]
    fn build_spawns_switch_with_style_and_typed_event_binding() {
        let mut world = World::new();
        world.insert_resource(ToggleTrace::default());
        crate::input::event::runtime::configure(
            &mut world,
            crate::input::event::EventCapacity::new()
                .commands(crate::input::event::view_input::fixture_capacity())
                .notifications::<Toggled>(1)
                .flush_limit(1),
        )
        .unwrap();
        let builder_parent = world.spawn_empty();
        let entity = crate::ui::UiScope::new(&mut world, builder_parent).spawn(
            Switch::build()
                .on_event(Switch::Toggled, record_toggle::callback())
                .style(crate::ui::Style::default()),
        );
        assert!(world.has::<Switch>(entity));
        assert!(world.has::<crate::ui::Style>(entity));
        assert!(world.has::<crate::ui::Widget>(entity));
        assert!(
            crate::input::event::view_input::invoke_gesture(
                view(),
                &mut world,
                entity,
                &GestureEvent::Tap {
                    x: Fixed::ZERO,
                    y: Fixed::ZERO,
                    target: entity,
                }
            )
            .unwrap()
        );
        assert_eq!(world.resource::<ToggleTrace>().unwrap().calls, 0);
        assert_eq!(crate::ui::delivery::flush(&mut world).unwrap(), 1);
        let trace = world.resource::<ToggleTrace>().unwrap();
        assert_eq!(trace.calls, 1);
        assert!(trace.on);
    }

    #[test]
    fn bare_builder_does_not_require_notification_storage() {
        let mut world = World::new();
        let builder_parent = world.spawn_empty();
        let entity = crate::ui::UiScope::new(&mut world, builder_parent).spawn(Switch::build());
        assert!(world.has::<crate::ui::Style>(entity));
        assert!(
            crate::input::event::view_input::invoke_gesture(
                view(),
                &mut world,
                entity,
                &GestureEvent::Tap {
                    x: Fixed::ZERO,
                    y: Fixed::ZERO,
                    target: entity,
                }
            )
            .unwrap()
        );
        assert!(world.get::<Switch>(entity).unwrap().on);
        assert_eq!(crate::ui::delivery::flush(&mut world).unwrap(), 0);
    }

    #[test]
    fn external_value_change_updates_state_and_does_not_restart() {
        let mut world = World::new();
        let entity = world.spawn_empty();
        world.insert(entity, Switch::new());
        world.insert(entity, ComputedRect(Rect::new(0, 0, 54, 24)));

        let first = set_switch_on(&mut world, entity, true).unwrap();
        assert!(world.get::<Switch>(entity).unwrap().on);
        assert_eq!(first, PropertyChange::Visual);
        let mut scheduler = crate::ecs::SystemScheduler::new();
        scheduler.add(PropertyAnimationPool::system());
        scheduler.run_all(&mut world).unwrap();
        let progressed = world.get::<SwitchPresentation>(entity).unwrap().bg_t;
        assert!(progressed > Fixed::ZERO && progressed < Fixed::ONE);
        let repeated = set_switch_on(&mut world, entity, true).unwrap();
        assert_eq!(repeated, PropertyChange::Unchanged);
        assert_eq!(
            world.get::<SwitchPresentation>(entity).unwrap().bg_t,
            progressed
        );
        crate::anim::without_animation(|| set_switch_on(&mut world, entity, false));
        let presented = world.get::<SwitchPresentation>(entity).unwrap();
        assert_eq!(presented.bg_t, Fixed::ZERO);
        assert_eq!(presented.thumb_t, Fixed::ZERO);
        world.insert_resource(crate::anim::MotionPolicy::Reduced);
        set_switch_on(&mut world, entity, true);
        let presented = world.get::<SwitchPresentation>(entity).unwrap();
        assert_eq!(presented.bg_t, Fixed::ONE);
        assert_eq!(presented.thumb_t, Fixed::ONE);
    }

    #[test]
    fn tap_callback_can_remove_switch_after_invalidation_and_input() {
        let mut world = World::new();
        crate::input::event::runtime::configure(
            &mut world,
            crate::input::event::EventCapacity::new()
                .notifications::<Toggled>(1)
                .commands(crate::input::event::view_input::fixture_capacity())
                .flush_limit(1),
        )
        .unwrap();
        let builder_parent = world.spawn_empty();
        let entity = crate::ui::UiScope::new(&mut world, builder_parent)
            .spawn(Switch::build().on_event(Switch::Toggled, remove_switch::callback()));
        assert!(
            crate::input::event::view_input::invoke_gesture(
                view(),
                &mut world,
                entity,
                &GestureEvent::Tap {
                    x: Fixed::ZERO,
                    y: Fixed::ZERO,
                    target: entity,
                }
            )
            .unwrap()
        );
        assert!(world.is_alive(entity));
        assert_eq!(crate::ui::delivery::flush(&mut world).unwrap(), 1);
        assert!(!world.is_alive(entity));
    }

    #[test]
    fn programmatic_value_does_not_publish_user_toggled_notification() {
        let mut world = World::new();
        world.insert_resource(ToggleTrace::default());
        crate::input::event::runtime::configure(
            &mut world,
            crate::input::event::EventCapacity::new()
                .commands(crate::input::event::view_input::fixture_capacity())
                .notifications::<Toggled>(1)
                .flush_limit(1),
        )
        .unwrap();
        let builder_parent = world.spawn_empty();
        let entity = crate::ui::UiScope::new(&mut world, builder_parent)
            .spawn(Switch::build().on_event(Switch::Toggled, record_toggle::callback()));
        set_switch_on(&mut world, entity, true).unwrap();
        assert_eq!(crate::ui::delivery::flush(&mut world).unwrap(), 0);
        assert_eq!(world.resource::<ToggleTrace>().unwrap().calls, 0);
    }
}
