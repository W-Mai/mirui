use super::*;
use crate::types::Viewport;
use crate::ui::ComputedRect;
use crate::ui::render_system::try_update_layout;
use crate::ui::widgets::Image;

#[test]
fn every_composite_mode_has_one_image_sample() {
    let mut app = App::headless(720, 360);
    let root = app.spawn_root().id();
    app.compose(root, build_widgets());

    assert_eq!(app.world.query::<Image>().iter().count(), MODES.len());
}

#[test]
fn samples_wrap_without_leaving_supported_viewports() {
    for (width, height) in [(320, 568), (480, 320), (1024, 640)] {
        let mut app = App::headless(width, height);
        let root = app.spawn_root().id();
        app.compose(root, build_widgets());
        app.set_root(root);
        try_update_layout(
            &mut app.world,
            root,
            &Viewport::new(width, height, Fixed::ONE),
        )
        .unwrap();

        let samples: alloc::vec::Vec<Entity> = app
            .world
            .query::<Image>()
            .iter()
            .map(|(entity, _)| entity)
            .collect();
        assert_eq!(samples.len(), MODES.len());
        for entity in samples {
            let rect = app.world.get::<ComputedRect>(entity).unwrap().0;
            assert!(rect.x >= Fixed::ZERO);
            assert!(rect.y >= Fixed::ZERO);
            assert!(rect.x + rect.w <= Fixed::from_int(width as i32));
            assert!(rect.y + rect.h <= Fixed::from_int(height as i32));
        }
    }
}

#[test]
fn samples_reflow_between_landscape_and_portrait() {
    fn sample_rows(width: u16, height: u16) -> usize {
        let mut app = App::headless(width, height);
        let root = app.spawn_root().id();
        app.compose(root, build_widgets());
        app.set_root(root);
        try_update_layout(
            &mut app.world,
            root,
            &Viewport::new(width, height, Fixed::ONE),
        )
        .unwrap();

        let mut rows: alloc::vec::Vec<i32> = app
            .world
            .query::<Image>()
            .iter()
            .filter_map(|(entity, _)| app.world.get::<ComputedRect>(entity))
            .map(|rect| rect.0.y.round().to_int())
            .collect();
        rows.sort_unstable();
        rows.dedup();
        rows.len()
    }

    assert_eq!(sample_rows(720, 360), 1);
    assert!(sample_rows(360, 720) > 1);
}
