use super::*;
use crate::ecs::World;
use crate::input::event::input::{InputEvent, PointerKind, TextCommitted};
use crate::input::event::sim::{SimCommand, SimulatedInput, sim_input_system};
use crate::ui::widgets::{Button, Checkbox};
use crate::ui::{Children, ComputedRect};

type TestApp = App<crate::surface::framebuf::FramebufSurface<fn(&[u8], PhysicalRect)>>;

fn input(app: &mut TestApp, events: impl IntoIterator<Item = InputEvent>) {
    app.add_resource(SimulatedInput::new(
        events
            .into_iter()
            .map(|event| SimCommand::at(0, event))
            .collect(),
    ));
    assert!(!app.tick());
}

fn click(app: &mut TestApp, entity: Entity) {
    let rect = app.world.get::<ComputedRect>(entity).unwrap().0;
    let x = rect.x + rect.w / Fixed::from_int(2);
    let y = rect.y + rect.h / Fixed::from_int(2);
    input(
        app,
        [
            InputEvent::PointerDown {
                button: crate::surface::PointerButton::Primary,
                kind: PointerKind::Mouse,
                id: 0,
                x,
                y,
            },
            InputEvent::PointerUp {
                button: crate::surface::PointerButton::Primary,
                kind: PointerKind::Mouse,
                id: 0,
                x,
                y,
            },
        ],
    );
}

#[test]
fn submit_lights_up_only_when_both_set() {
    let mut app = App::headless(360, 280);
    app.add_system(sim_input_system::system());
    let parent = app.spawn_root().id();
    app.compose(parent, build_widgets());
    app.render().unwrap();
    let world = &app.world;

    let col = world.get::<Children>(parent).unwrap().0[0];
    let name = world.find_by_id("state_form_name").unwrap();
    let agreement_row = world.get::<Children>(col).unwrap().0[2];
    let agree = world.get::<Children>(agreement_row).unwrap().0[0];

    let ready = world.find_by_id("state_form_submit_ready").unwrap();
    let pending = world.find_by_id("state_form_submit_pending").unwrap();
    let normal = |world: &World, expected_ready: bool| {
        let ready_hidden = crate::ui::branch::is_effectively_hidden(world, ready);
        let pending_hidden = crate::ui::branch::is_effectively_hidden(world, pending);
        assert_eq!(ready_hidden, !expected_ready);
        assert_eq!(pending_hidden, expected_ready);
        let submit = if expected_ready { ready } else { pending };
        world.get::<Button>(submit).unwrap().normal_color
    };
    let off = crate::ui::theme::ThemedColor::Token(ColorToken::Outline);
    let on = crate::ui::theme::ThemedColor::Token(ColorToken::Primary);

    assert_eq!(normal(world, false), off, "starts disabled");
    click(&mut app, name);
    input(&mut app, [TextCommitted::new("Ada").into()]);
    app.world
        .get::<TextEditing>(name)
        .unwrap()
        .read(|text| assert_eq!(text, "Ada"));
    assert_eq!(normal(&app.world, false), off, "name alone is not enough");
    click(&mut app, agree);
    assert!(app.world.get::<Checkbox>(agree).unwrap().checked);
    assert_eq!(normal(&app.world, true), on, "both set -> submit enabled");

    click(&mut app, agree);
    assert!(!app.world.get::<Checkbox>(agree).unwrap().checked);
    assert_eq!(normal(&app.world, false), off, "unchecking disables submit");
}
