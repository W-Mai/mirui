use super::*;
use crate::ecs::DeltaTimeMs;
use crate::render::renderer::{RenderError, RenderFeature, Renderer};
use crate::types::Transform;
use crate::ui::WidgetRoot;
use crate::ui::view::PaintCtx;

fn make_world() -> World {
    crate::app::App::headless(64, 64).world
}

fn world_with_rotary_root() -> World {
    let mut world = make_world();
    world.insert_resource(InputFeedback::enabled());
    let root = world.spawn_empty();
    world.insert(root, Widget::default());
    world.insert(root, Style::default());
    world.insert_resource(WidgetRoot(root));
    spawn_overlay_rotary(&mut world, root);
    world.insert_resource(DeltaTimeMs(16));
    world
}

fn run_rotary_feedback(world: &mut World) {
    let mut scheduler = crate::ecs::SystemScheduler::new();
    scheduler.add(rotary_feedback_system::system());
    scheduler.run_all(world).unwrap();
}

#[test]
fn rotary_draw_failure_reaches_paint_context() {
    struct RejectRenderer;
    impl Renderer for RejectRenderer {
        type TargetState = ();

        fn route(
            &self,
            _: &::mirui::render::DrawRequest<'_, '_>,
        ) -> Result<::mirui::render::RenderRoute, ::mirui::render::RenderError> {
            Ok(::mirui::render::RenderRoute::Native)
        }

        fn submit(&mut self, _: &crate::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            Err(RenderError::Unsupported(RenderFeature::AffineGeometry))
        }

        fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
            Ok(())
        }
    }

    let mut world = world_with_rotary_root();
    let mut feedback = world.resource::<InputFeedback>().copied().unwrap();
    feedback.rotary.opacity = Fixed::ONE;
    let entity = feedback.rotary.entity.unwrap();
    world.insert_resource(feedback);
    let style = Style::default();
    let rect = Rect::new(0, 0, 64, 64);
    let mut renderer = RejectRenderer;
    let mut paint = PaintCtx::new(
        &mut renderer,
        &style,
        &rect,
        &rect,
        Transform::IDENTITY,
        None,
        crate::ui::theme::WidgetState::Enabled,
    );
    view().render().unwrap()(&world, entity, &mut paint);
    assert_eq!(
        paint.error(),
        Some(RenderError::Unsupported(RenderFeature::AffineGeometry))
    );
}

#[test]
fn consumes_rotary_and_wheel_impulses() {
    let mut world = world_with_rotary_root();
    world.insert_resource(InputFeedbackInput {
        rotary_delta: 2,
        wheel_delta_y: Fixed::from_int(20),
        click_pulse: true,
        event_seq: 1,
    });

    run_rotary_feedback(&mut world);

    let feedback = world.resource::<InputFeedback>().unwrap();
    assert!(feedback.rotary.progress != Fixed::ZERO || feedback.rotary.velocity != Fixed::ZERO);
    assert_eq!(feedback.rotary.direction, 1);
    assert!(feedback.rotary.opacity > Fixed::ZERO);
    assert!(feedback.rotary.pulse > Fixed::ZERO);
}

#[test]
fn consumes_each_input_batch_once() {
    let mut world = world_with_rotary_root();
    world.insert_resource(InputFeedbackInput {
        rotary_delta: 1,
        wheel_delta_y: Fixed::ZERO,
        click_pulse: false,
        event_seq: 1,
    });

    run_rotary_feedback(&mut world);
    let first_target = world.resource::<InputFeedback>().unwrap().rotary.target;
    run_rotary_feedback(&mut world);
    let second_target = world.resource::<InputFeedback>().unwrap().rotary.target;

    // target decays *7/8 per frame; double-consume would re-add the +10 impulse.
    let upper = first_target * Fixed::from_int(95) / Fixed::from_int(100);
    assert!(second_target < upper);
    let input = world.resource::<InputFeedbackInput>().unwrap();
    assert_eq!(input.rotary_delta, 0);
    assert_eq!(input.wheel_delta_y, Fixed::ZERO);
    assert!(!input.click_pulse);
}

#[test]
fn bounded_stretch_under_fast_input() {
    let mut world = world_with_rotary_root();
    world.insert_resource(InputFeedbackInput {
        rotary_delta: 0,
        wheel_delta_y: Fixed::from_int(2000),
        click_pulse: false,
        event_seq: 1,
    });

    run_rotary_feedback(&mut world);
    let feedback = world.resource::<InputFeedback>().unwrap();
    let max = MagneticMembrane::default().max_pull();
    assert!(feedback.rotary.target.abs() <= max);
    assert!(feedback.rotary.progress.abs() <= max);
    assert!(feedback.rotary.progress < Fixed::ZERO);

    for _ in 0..19 {
        run_rotary_feedback(&mut world);
    }
    let feedback = world.resource::<InputFeedback>().unwrap();
    assert!(feedback.rotary.progress.abs() <= max);
}

#[test]
fn membrane_state_preserves_progress_sign() {
    let membrane = MagneticMembrane::default();
    let up = super::super::RotaryFeedback {
        progress: Fixed::from_int(12),
        direction: 1,
        ..super::super::RotaryFeedback::default()
    };
    let down = super::super::RotaryFeedback {
        progress: Fixed::from_int(-12),
        direction: -1,
        ..super::super::RotaryFeedback::default()
    };

    assert!(rotary_membrane_state(&up, &membrane).ball_offset > Fixed::ZERO);
    assert!(rotary_membrane_state(&down, &membrane).ball_offset < Fixed::ZERO);
}

#[test]
fn click_pulse_creates_membrane_amplitude() {
    let membrane = MagneticMembrane::default();
    let click = super::super::RotaryFeedback {
        pulse: Fixed::ONE,
        ..super::super::RotaryFeedback::default()
    };
    assert!(rotary_membrane_state(&click, &membrane).amp > Fixed::ZERO);
}

#[test]
fn marks_overlay_dirty_when_state_changes() {
    let mut world = world_with_rotary_root();
    let entity = world
        .resource::<InputFeedback>()
        .unwrap()
        .rotary
        .entity
        .expect("spawned");
    world.insert_resource(InputFeedbackInput {
        rotary_delta: 1,
        wheel_delta_y: Fixed::ZERO,
        click_pulse: false,
        event_seq: 1,
    });

    run_rotary_feedback(&mut world);
    assert!(world.get::<Dirty>(entity).is_some());
}
