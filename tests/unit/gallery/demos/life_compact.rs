use super::*;
use crate::surface::FramebufferAccess;
use crate::types::Viewport;
use crate::ui::ComputedRect;

fn compact_layout(width: u16, height: u16) -> (Rect, Rect) {
    let mut app = App::headless(width, height);
    app.with_widget(life::life_view());
    let root = app.spawn_root().id();
    install(&mut app, root);
    app.set_root(root);
    app.render().unwrap();

    let header = app.world.find_by_id("compact_life_header").unwrap();
    let stage = app.world.find_by_id("compact_life_stage").unwrap();
    (
        app.world.get::<ComputedRect>(header).unwrap().0,
        app.world.get::<ComputedRect>(stage).unwrap().0,
    )
}

#[test]
fn compact_life_reflows_between_portrait_square_and_landscape() {
    let (portrait_header, portrait_stage) = compact_layout(96, 160);
    let (square_header, square_stage) = compact_layout(128, 128);
    let (landscape_header, landscape_stage) = compact_layout(160, 96);

    assert!(portrait_stage.y >= portrait_header.y + portrait_header.h);
    assert!(square_stage.y >= square_header.y + square_header.h);
    assert!(landscape_stage.x >= landscape_header.x + landscape_header.w);
    assert!(landscape_stage.y <= landscape_header.y + Fixed::from_int(1));
    assert!(portrait_stage.h > landscape_stage.h);
    assert!(landscape_stage.w > portrait_stage.w);
}

#[test]
fn compact_life_reflows_after_live_viewport_changes() {
    let mut app = App::headless(128, 128);
    app.with_widget(life::life_view());
    let root = app.spawn_root().id();
    install(&mut app, root);
    app.set_root(root);
    app.render().unwrap();

    crate::ui::render_system::try_update_layout(
        &mut app.world,
        root,
        &Viewport::new(160, 96, Fixed::ONE),
    )
    .unwrap();
    let shell = app.world.find_by_id("compact_life_shell").unwrap();
    assert_eq!(
        app.world.get::<Style>(shell).unwrap().layout.direction,
        FlexDirection::Row,
    );

    crate::ui::render_system::try_update_layout(
        &mut app.world,
        root,
        &Viewport::new(96, 160, Fixed::ONE),
    )
    .unwrap();
    assert_eq!(
        app.world.get::<Style>(shell).unwrap().layout.direction,
        FlexDirection::Column,
    );
}

#[test]
fn compact_life_renders_at_native_size() {
    let mut app = App::headless(VIEWPORT.0, VIEWPORT.1);
    app.with_widget(life::life_view());
    let root = app.spawn_root().id();
    install(&mut app, root);
    app.set_root(root);
    app.render().unwrap();

    let board = app.world.find_by_id("compact_life_board").unwrap();
    let rect = app.world.get::<ComputedRect>(board).unwrap().0;
    assert!(rect.w > 80);
    assert!(rect.h > 80);
    assert!(
        app.backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .iter()
            .any(|byte| *byte != 0),
    );
}
