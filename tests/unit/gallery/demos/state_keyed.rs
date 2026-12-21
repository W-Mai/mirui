use super::*;
use crate::input::event::input::{InputEvent, PointerKind};
use crate::input::event::sim::{SimCommand, SimulatedInput, sim_input_system};
use crate::ui::{Children, ComputedRect};

type TestApp = App<crate::surface::framebuf::FramebufSurface<fn(&[u8], PhysicalRect)>>;

fn tap(app: &mut TestApp, entity: Entity) {
    let rect = app.world.get::<ComputedRect>(entity).unwrap().0;
    let x = rect.x + rect.w / Fixed::from_int(2);
    let y = rect.y + rect.h / Fixed::from_int(2);
    app.add_resource(SimulatedInput::new(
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
        ]
        .into_iter()
        .map(|event| SimCommand::at(0, event))
        .collect(),
    ));
    assert!(!app.tick());
}

#[test]
fn rotate_keeps_widget_identity_per_key() {
    let mut app = App::headless(320, 320);
    app.add_system(sim_input_system::system());
    let parent = app.spawn_root().id();
    app.compose(parent, build_widgets());
    app.render().unwrap();
    let world = &app.world;

    let col = world.get::<Children>(parent).unwrap().0[0];
    let rotate_btn = world.get::<Children>(col).unwrap().0[0];
    let list = world.get::<Children>(col).unwrap().0[1];

    let before = world.get::<Children>(list).unwrap().0.clone();
    assert_eq!(before.len(), 4, "four cards");
    let row_red = before[0];
    let row_green = before[1];

    // rotate: [Red,Green,Blue,Gold] -> [Green,Blue,Gold,Red]
    tap(&mut app, rotate_btn);

    let after = app.world.get::<Children>(list).unwrap().0.clone();
    assert_eq!(after.len(), 4, "still four cards");
    // Green moved to front but is the SAME entity (keyed identity)
    assert_eq!(
        after[0], row_green,
        "Green row keeps its entity after rotate"
    );
    // Red moved to the tail, also the same entity
    assert_eq!(after[3], row_red, "Red row keeps its entity, now at tail");
    assert!(
        before.iter().all(|e| after.contains(e)),
        "rotate reuses all rows, builds none"
    );
}

#[test]
fn rotate_relayouts_reused_rows_before_dirty_render() {
    use crate::surface::FramebufferAccess;

    let mut app = App::headless(320, 320);
    app.add_system(sim_input_system::system());
    let root = app.spawn_root().id();
    app.compose(root, build_widgets());
    app.render_dirty().unwrap();

    let column = app.world.get::<Children>(root).unwrap().0[0];
    let button = app.world.get::<Children>(column).unwrap().0[0];
    let list = app.world.get::<Children>(column).unwrap().0[1];
    let original = app.world.get::<Children>(list).unwrap().0.clone();
    let slots: [Rect; 4] =
        core::array::from_fn(|index| app.world.get::<ComputedRect>(original[index]).unwrap().0);
    assert!(slots.windows(2).all(|pair| pair[0].y < pair[1].y));

    for rotation in 1..=original.len() {
        tap(&mut app, button);

        let current = &app.world.get::<Children>(list).unwrap().0;
        for (slot, &entity) in current.iter().enumerate() {
            assert_eq!(entity, original[(slot + rotation) % original.len()]);
            assert_eq!(
                app.world.get::<ComputedRect>(entity).unwrap().0,
                slots[slot],
                "rotation {rotation}: reused row must move to its new layout slot"
            );
        }

        let incremental = app
            .backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .to_vec();
        app.render().unwrap();
        assert_eq!(
            incremental.as_slice(),
            app.backend.framebuffer().read_pixels().unwrap().bytes(),
            "rotation {rotation}: dirty rendering must match full rendering"
        );
    }
}
