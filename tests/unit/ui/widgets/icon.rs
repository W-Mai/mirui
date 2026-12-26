use super::*;
use crate::anim::Spring;
use crate::ecs::DeltaTimeMs;
use crate::ecs::World;
use crate::render::path::PathCmd;
use crate::types::{Color, Point};
use alloc::borrow::Cow;

static CLOSED_PATH: &[PathCmd] = &[PathCmd::Close];

#[test]
fn icon_new_defaults_match_design() {
    let icon = Icon::new(Path::from_static(CLOSED_PATH));
    assert_eq!(icon.size, Dimension::Auto);
    assert_eq!(icon.viewbox, Fixed::from_int(24));
    assert_eq!(icon.scale, Fixed::ONE);
    assert!(matches!(
        icon.color,
        ThemedColor::Token(ColorToken::OnSurface)
    ));
}

#[test]
fn icon_builders_chain() {
    let icon = Icon::new(Path::from_static(CLOSED_PATH))
        .with_color(ThemedColor::Raw(Color::rgb(255, 0, 0)))
        .with_size(Dimension::Px(Fixed::from_int(32)))
        .with_viewbox(Fixed::from_int(16))
        .with_scale(Fixed::from_int(2));
    assert_eq!(icon.size, Dimension::Px(Fixed::from_int(32)));
    assert_eq!(icon.viewbox, Fixed::from_int(16));
    assert_eq!(icon.scale, Fixed::from_int(2));
    assert!(matches!(icon.color, ThemedColor::Raw(_)));
}

// Cloning an Icon whose Path borrows a 'static slice must stay
// Borrowed — the whole point of the Path Cow is heap-constrained
// MCUs. If a refactor ever promotes to Owned here, this test
// catches it.
#[test]
fn icon_clone_keeps_path_borrowed() {
    static CMDS: &[PathCmd] = &[
        PathCmd::MoveTo(Point {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
        }),
        PathCmd::Close,
    ];
    let icon = Icon::new(Path::from_static(CMDS));
    let cloned = icon.clone();
    assert!(matches!(cloned.path.cmds, Cow::Borrowed(_)));
}

#[test]
fn explicit_icon_size_is_centered_inside_its_layout_rect() {
    let icon =
        Icon::new(Path::from_static(CLOSED_PATH)).with_size(Dimension::Px(Fixed::from_int(24)));
    let rect = Rect {
        x: Fixed::from_int(10),
        y: Fixed::from_int(20),
        w: Fixed::from_int(44),
        h: Fixed::from_int(60),
    };
    let transform = icon_transform(
        &icon,
        &rect,
        Fixed::ONE,
        Fixed::from_int(16),
        Transform::IDENTITY,
    )
    .unwrap();
    assert_eq!(transform.tx, Fixed::from_int(20));
    assert_eq!(transform.ty, Fixed::from_int(38));
    assert_eq!(transform.m00, Fixed::ONE);
    assert_eq!(transform.m11, Fixed::ONE);
}

#[test]
fn animated_icon_scale_remains_centered() {
    let icon = Icon::new(Path::from_static(CLOSED_PATH))
        .with_size(Dimension::Px(Fixed::from_int(24)))
        .with_scale(Fixed::from_ratio(3, 2));
    let rect = Rect {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
        w: Fixed::from_int(60),
        h: Fixed::from_int(60),
    };
    let transform = icon_transform(
        &icon,
        &rect,
        Fixed::ONE,
        Fixed::from_int(16),
        Transform::IDENTITY,
    )
    .unwrap();
    assert_eq!(transform.tx, Fixed::from_int(12));
    assert_eq!(transform.ty, Fixed::from_int(12));
    assert_eq!(transform.m00, Fixed::from_ratio(3, 2));
    assert_eq!(transform.m11, Fixed::from_ratio(3, 2));
}

#[test]
fn icon_intrinsic_and_transform_respect_non_square_pixel_aspect() {
    let icon = Icon::new(Path::from_static(CLOSED_PATH))
        .with_size(Dimension::Px(Fixed::from_int(4)))
        .with_viewbox(Fixed::from_int(24));
    let style = crate::ui::Style::default();
    let mut node = SnapshotNode::new(
        crate::ecs::Entity {
            id: 1,
            generation: 0,
        },
        &style.layout,
    );
    apply_intrinsic(
        &icon,
        &style,
        &style.layout,
        &mut node,
        Fixed::HALF,
        Fixed::ONE,
    );
    assert_eq!(node.intrinsic_width(), Some(Fixed::from_int(8)));
    assert_eq!(node.intrinsic_height(), Some(Fixed::from_int(4)));

    let rect = Rect::new(0, 0, 8, 4);
    let tf = icon_transform(&icon, &rect, Fixed::HALF, Fixed::ONE, Transform::IDENTITY).unwrap();
    assert_eq!(tf.tx, Fixed::ZERO);
    assert_eq!(tf.ty, Fixed::ZERO);
    // 8 logical cols / 24 viewbox = 1/3, 4 logical rows / 24 viewbox = 1/6 (exact 2:1 logical ratio).
    assert_eq!(tf.m00, Fixed::from_int(8) / Fixed::from_int(24));
    assert_eq!(tf.m11, Fixed::from_int(4) / Fixed::from_int(24));

    // Dimension::Em resolves cleanly against inherited line_height!
    let em_icon = Icon::new(Path::from_static(CLOSED_PATH))
        .with_size(Dimension::Em(Fixed::from_int(2)))
        .with_viewbox(Fixed::from_int(24));
    let mut em_node = SnapshotNode::new(
        crate::ecs::Entity {
            id: 2,
            generation: 0,
        },
        &style.layout,
    );
    apply_intrinsic(
        &em_icon,
        &style,
        &style.layout,
        &mut em_node,
        Fixed::ONE,
        Fixed::from_int(16),
    );
    assert_eq!(em_node.intrinsic_width(), Some(Fixed::from_int(32)));
    assert_eq!(em_node.intrinsic_height(), Some(Fixed::from_int(32)));
}

#[crate::animate(component = IconScale)]
fn apply_icon_scale(value: motion!(), icon: component!(mut Icon)) {
    icon.scale = value;
}

#[test]
fn animating_scale_leaves_size_dimension_untouched() {
    let mut world = World::new();
    world.insert_resource(DeltaTimeMs(16));

    let icon = Icon::new(Path::from_static(CLOSED_PATH))
        .with_size(Dimension::Percent(Fixed::from_int(50)))
        .with_scale(Fixed::ONE);
    let entity = world.spawn_empty();
    world.insert(entity, icon);
    world.insert(
        entity,
        IconScale(Spring::new(Fixed::ONE, Fixed::from_int(2), 100, Fixed::ZERO).into()),
    );

    let system = IconScale::system();
    for _ in 0..20 {
        system.run_once(&mut world).unwrap();
    }

    let after = world.get::<Icon>(entity).expect("icon survives");
    assert!(
        matches!(after.size, Dimension::Percent(_)),
        "size variant must stay Percent after animation, got {:?}",
        after.size,
    );
    assert!(
        after.scale > Fixed::ONE,
        "scale should have advanced toward 2.0, got {:?}",
        after.scale,
    );
}
