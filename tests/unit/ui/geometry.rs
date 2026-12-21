#[test]
fn two_dimensional_transform_uses_explicit_origin() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(
        entity,
        WidgetTransform(Transform::scale(2.into(), 2.into())),
    );
    let rect = Rect::new(10, 20, 30, 40);
    let centered = effective_transform(&Transform::IDENTITY, &world, entity, rect);
    assert_eq!((centered.tx, centered.ty), ((-25).into(), (-40).into()));
    world.insert(
        entity,
        TransformOrigin {
            x: Fixed::ZERO,
            y: Fixed::ONE,
        },
    );
    let explicit = effective_transform(&Transform::IDENTITY, &world, entity, rect);
    assert_eq!((explicit.tx, explicit.ty), ((-10).into(), (-60).into()));
}

use super::*;

#[test]
fn translations_preserve_centered_composition_for_every_parent_kind() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    let rect = Rect::new(-17, 23, 31, 19);
    let center = Transform::translate(
        rect.x + rect.w / Fixed::from_int(2),
        rect.y + rect.h / Fixed::from_int(2),
    );
    let inverse = Transform::translate(-center.tx, -center.ty);
    for parent in [
        Transform::IDENTITY,
        Transform::translate(Fixed::from_int(11), Fixed::from_int(-7)),
        Transform::scale(Fixed::from_f32(0.75), Fixed::from_f32(1.25)),
        Transform::rotate_deg(Fixed::from_int(37)),
    ] {
        for offset in [-7.5, -0.5, 0.0, 0.5, 9.25] {
            let local = Transform::translate(Fixed::from_f32(offset), Fixed::from_f32(-offset));
            world.insert(entity, WidgetTransform(local));
            let centered = center.compose(&local).compose(&inverse);
            assert_eq!(
                render_transforms(parent, Transform3D::IDENTITY, &world, entity, rect),
                (parent.compose(&centered), Transform3D::IDENTITY),
            );
        }
    }
}

#[test]
fn affine_and_projective_order_is_preserved() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    let rect = Rect::new(13, -9, 37, 21);
    for local in [
        Transform::IDENTITY,
        Transform::translate(Fixed::from_f32(0.5), Fixed::from_int(3)),
        Transform::rotate_deg(Fixed::from_int(23)),
    ] {
        world.insert(entity, WidgetTransform(local));
        let parent = Transform3D::from_affine(Transform::rotate_deg(Fixed::from_int(19)));
        let local = effective_transform(&Transform::IDENTITY, &world, entity, rect);
        assert_eq!(
            render_transforms(Transform::IDENTITY, parent, &world, entity, rect),
            (
                Transform::IDENTITY,
                parent.compose(&Transform3D::from_affine(local))
            ),
        );
    }
}
