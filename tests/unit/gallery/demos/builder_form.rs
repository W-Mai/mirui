use super::*;
use crate::ui::Children;

#[test]
fn build_widgets_smoke() {
    let mut app = App::headless(320, 320);
    let parent = app.spawn_root().id();
    setup_app(&mut app, parent);
    let world = &app.world;
    let column = world
        .get::<Children>(parent)
        .and_then(|c| c.0.first().copied());
    let column = column.expect("column parented");
    let children = &world.get::<Children>(column).unwrap().0;
    assert_eq!(children.len(), 6);
    assert!(world.has::<Text>(children[0]));
    assert!(world.has::<Slider>(children[2]));
    let control_row = children[3];
    assert!(world.has::<Switch>(world.get::<Children>(control_row).unwrap().0[1]));
    assert!(world.has::<ProgressBar>(children[4]));
    assert!(world.has::<Button>(children[5]));
}

#[test]
fn input_updates_model_bindings_and_reset_restores_controls() {
    use crate::input::event::input::{InputEvent, PointerKind};
    use crate::input::event::sim::{SimCommand, SimulatedInput, sim_input_system};
    use crate::surface::framebuf::FramebufSurface;
    use crate::types::PhysicalRect;
    use crate::ui::ComputedRect;

    type TestApp = App<FramebufSurface<fn(&[u8], PhysicalRect)>>;

    let mut app = App::headless(420, 360);
    app.add_system(sim_input_system::system());
    let root = app.spawn_root().id();
    setup_app(&mut app, root);
    app.render().unwrap();
    let column = app.world.get::<Children>(root).unwrap().0[0];
    let children = &app.world.get::<Children>(column).unwrap().0;
    let (slider, row, progress, reset) = (children[2], children[3], children[4], children[5]);
    let switch = app.world.get::<Children>(row).unwrap().0[1];
    let click = |app: &mut TestApp, target, ratio: Fixed| {
        let rect = app.world.get::<ComputedRect>(target).unwrap().0;
        let x = rect.x + rect.w * ratio;
        let y = rect.y + rect.h / Fixed::from_int(2);
        app.add_resource(SimulatedInput::new(alloc::vec![
            SimCommand::at(
                0,
                InputEvent::PointerDown {
                    button: crate::surface::PointerButton::Primary,
                    kind: PointerKind::Mouse,
                    id: 0,
                    x,
                    y,
                }
            ),
            SimCommand::at(
                0,
                InputEvent::PointerUp {
                    button: crate::surface::PointerButton::Primary,
                    kind: PointerKind::Mouse,
                    id: 0,
                    x,
                    y,
                }
            ),
        ]));
        assert!(!app.tick());
    };

    click(&mut app, slider, Fixed::from_f32(0.75));
    click(&mut app, switch, Fixed::from_f32(0.5));
    assert_eq!(
        app.world.get::<Slider>(slider).unwrap().value,
        Fixed::from_int(75)
    );
    assert_eq!(
        app.world.get::<ProgressBar>(progress).unwrap().value,
        Fixed::from_ratio(3, 4)
    );
    assert!(app.world.get::<Switch>(switch).unwrap().on);

    click(&mut app, reset, Fixed::from_f32(0.5));
    assert_eq!(app.world.get::<Slider>(slider).unwrap().value, Fixed::ZERO);
    assert_eq!(
        app.world.get::<ProgressBar>(progress).unwrap().value,
        Fixed::ZERO
    );
    assert!(!app.world.get::<Switch>(switch).unwrap().on);
}
