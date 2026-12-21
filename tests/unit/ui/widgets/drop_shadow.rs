use super::*;
use crate::prelude::*;
use crate::types::Transform;
use crate::ui::widgets::WidgetTransform;
use crate::ui::{OffscreenRender, ViewRegistry};

#[test]
fn effect_measurement_keeps_source_placement_and_workspace_in_sync() {
    let mut world = World::new();
    let source = world.spawn_empty();
    let owner = world.spawn_empty();
    world.insert(
        owner,
        DropShadow::new(source)
            .with_blur_radius(2)
            .with_offset(2, -1),
    );
    world.insert(owner, DropGlow::new(source).with_blur_radius(2));
    let owner_rect = Rect::new(600, 700, 1, 1);
    for pixels in [4, 8, 16] {
        let geometry = SourceGeometry {
            plane: PlaneLayout::packed(pixels, pixels, ColorFormat::RGBA8888).unwrap(),
            layout_rect: Rect::new(100, 50, 8, 8),
            local_bounds: Rect::new(-3, -2, 8, 8),
        };
        for (view, offset, expected) in [
            (
                view(),
                (Fixed::from_int(2), Fixed::from_int(-1)),
                Rect::new(95, 43, 16, 16),
            ),
            (
                glow_view(),
                (Fixed::ZERO, Fixed::ZERO),
                Rect::new(93, 44, 16, 16),
            ),
        ] {
            let measure = view.measurement().unwrap();
            let measured = measure(&world, owner, owner_rect, Fixed::ONE, &|entity| {
                (entity == source).then_some(geometry)
            })
            .unwrap();
            let (plane, bounds) = effect_geometry(geometry, Fixed::from_int(2), offset).unwrap();
            assert_eq!(bounds, expected);
            assert_eq!(measured.coverage.outer, bounds);
            assert_eq!(measured.workspace, Some(plane.layout));
            assert!(measure(&world, owner, owner_rect, Fixed::ONE, &|_| None).is_none());
        }
        for radius in [Fixed::ZERO, Fixed::MAX] {
            assert!(effect_geometry(geometry, radius, (Fixed::ZERO, Fixed::ZERO)).is_none());
        }
        for local_x in [0, 8] {
            assert!(
                effect_geometry(
                    SourceGeometry {
                        layout_rect: Rect::new(Fixed::MAX, 50, 8, 8),
                        local_bounds: Rect::new(local_x, -2, 8, 8),
                        ..geometry
                    },
                    Fixed::from_int(2),
                    (Fixed::ZERO, Fixed::ZERO),
                )
                .is_none()
            );
        }
    }
}

#[test]
fn effect_planes_preserve_logical_extents_at_each_pixel_density() {
    for pixels in [4, 8, 16] {
        let source = PlaneLayout::packed(pixels, pixels, ColorFormat::RGBA8888).unwrap();
        let plane = effect_plane(
            source,
            Rect::new(0, 0, 8, 8),
            Fixed::from_int(2),
            (Fixed::from_int(-2), Fixed::from_int(1)),
        )
        .unwrap();
        assert_eq!(plane.layout.width(), pixels * 2);
        assert_eq!(plane.layout.height(), pixels * 2);
        assert_eq!(plane.bounds, Rect::new(-4, -4, 16, 16));
        assert_eq!(plane.padding, (pixels / 2, pixels / 2));
        assert_eq!(
            plane.alpha.0,
            gaussian_alpha_for_radius(Fixed::from_ratio(pixels.into(), 4))
        );
        assert_eq!(plane.alpha.0, plane.alpha.1);
    }

    let source = PlaneLayout::packed(4, 2, ColorFormat::RGBA8888).unwrap();
    let plane = effect_plane(
        source,
        Rect::new(0, 0, 8, 8),
        Fixed::from_int(2),
        (Fixed::from_int(-1), Fixed::ONE),
    )
    .unwrap();
    assert_eq!(plane.padding, (2, 1));
    assert_eq!(plane.bounds, Rect::new(-4, -4, 16, 16));
    assert_eq!(
        plane.alpha,
        (
            gaussian_alpha_for_radius(Fixed::ONE),
            gaussian_alpha_for_radius(Fixed::HALF)
        )
    );
}

#[test]
fn effect_planes_reject_unrepresentable_padding_and_empty_sources() {
    let source = PlaneLayout::packed(8, 8, ColorFormat::RGBA8888).unwrap();
    for (bounds, radius, offset) in [
        (
            Rect::new(0, 0, 8, 8),
            Fixed::MAX,
            (Fixed::ZERO, Fixed::ZERO),
        ),
        (Rect::new(0, 0, 8, 8), Fixed::ONE, (Fixed::MIN, Fixed::ZERO)),
        (
            Rect::new(0, 0, Fixed::MAX, 8),
            Fixed::ONE,
            (Fixed::ZERO, Fixed::ZERO),
        ),
        (
            Rect::new(0, 0, 0, 8),
            Fixed::ONE,
            (Fixed::ZERO, Fixed::ZERO),
        ),
    ] {
        assert!(effect_plane(source, bounds, radius, offset).is_none());
    }
    assert_eq!(
        PlaneLayout::packed(0, 8, ColorFormat::RGBA8888),
        Err(crate::render::scratch::PlaneError::EmptyDimensions)
    );
}

#[test]
fn effect_planes_accept_valid_shapes_with_wide_intermediate_values() {
    let source = PlaneLayout::packed(8192, 8192, ColorFormat::RGBA8888).unwrap();
    let plane = effect_plane(
        source,
        Rect::new(0, 0, 1_048_576, 1_048_576),
        Fixed::from_int(1_048_576),
        (Fixed::ZERO, Fixed::ZERO),
    )
    .unwrap();
    assert_eq!(plane.padding, (16384, 16384));
    assert_eq!(plane.layout.width(), 40960);
    assert_eq!(plane.layout.height(), 40960);
    assert_eq!(
        plane.bounds,
        Rect::new(-2_097_152, -2_097_152, 5_242_880, 5_242_880)
    );
}

#[crate::compose]
fn effect_sources() {
    ui! {
        Row (width: 24, height: 8) {
            View (id: "shadow_source", width: 8, height: 8)
            View (id: "glow_source", width: 8, height: 8)
            View (id: "effects", width: 8, height: 8) [
                DropShadow::new(id("shadow_source")),
                DropGlow::new(id("glow_source")),
                WidgetTransform(Transform::translate(Fixed::from_int(7), Fixed::from_int(11))),
            ]
        }
    };
}

#[test]
fn effect_dependencies_keep_independent_sources_and_consumer_transform() {
    let mut app = App::headless(24, 8);
    let root = app.spawn_root().id();
    app.compose(root, effect_sources());
    let shadow_source = app.world.find_by_id("shadow_source").unwrap();
    let glow_source = app.world.find_by_id("glow_source").unwrap();
    let effects = app.world.find_by_id("effects").unwrap();
    let transform = app.world.get::<WidgetTransform>(effects).unwrap().0;

    ViewRegistry::reconcile_observations(&mut app.world);
    assert!(crate::ui::offscreen::texture_requested(
        &app.world,
        shadow_source
    ));
    assert!(crate::ui::offscreen::texture_requested(
        &app.world,
        glow_source
    ));
    assert_eq!(
        app.world.get::<WidgetTransform>(effects).unwrap().0,
        transform
    );
    assert!(app.world.get::<OffscreenRender>(shadow_source).is_none());
    assert!(app.world.get::<OffscreenRender>(glow_source).is_none());

    app.world
        .insert(shadow_source, OffscreenRender::with_scale(Fixed::HALF));
    app.world.get_mut::<DropShadow>(effects).unwrap().source = glow_source;
    ViewRegistry::reconcile_observations(&mut app.world);
    assert!(!crate::ui::offscreen::texture_requested(
        &app.world,
        shadow_source
    ));
    assert!(crate::ui::offscreen::texture_requested(
        &app.world,
        glow_source
    ));
    assert_eq!(
        crate::ui::offscreen::config(&app.world, shadow_source)
            .unwrap()
            .scale,
        Fixed::HALF
    );

    app.world.remove::<DropShadow>(effects);
    ViewRegistry::reconcile_observations(&mut app.world);
    assert!(crate::ui::offscreen::texture_requested(
        &app.world,
        glow_source
    ));
    app.world.remove::<DropGlow>(effects);
    ViewRegistry::reconcile_observations(&mut app.world);
    assert!(!crate::ui::offscreen::texture_requested(
        &app.world,
        glow_source
    ));
    assert!(crate::ui::offscreen::config(&app.world, glow_source).is_none());
    assert_eq!(
        app.world.get::<WidgetTransform>(effects).unwrap().0,
        transform
    );
}
