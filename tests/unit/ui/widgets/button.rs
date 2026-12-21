use super::*;

fn styled_button(world: &mut World, button: Button, style: Style) -> Entity {
    let entity = world.spawn_empty();
    world.insert(entity, button);
    world.insert(entity, style);
    world.insert(entity, crate::ui::Widget::default());
    crate::ui::defaults::initialize(
        world,
        entity,
        crate::ui::defaults::initial::<Button>(),
        0,
        0,
        false,
    );
    view().auto_attach().unwrap().invoke(world, entity);
    entity
}

#[test]
fn build_spawns_button_with_style() {
    let mut world = World::new();
    let builder_parent = world.spawn_empty();
    let e = crate::ui::UiScope::new(&mut world, builder_parent)
        .spawn(Button::build().style(crate::ui::Style::default()));
    assert!(world.has::<Button>(e));
    assert!(world.has::<crate::ui::Style>(e));
    assert!(world.has::<crate::ui::Widget>(e));
}

#[test]
fn build_without_style_initializes_default_style() {
    let mut world = World::new();
    let builder_parent = world.spawn_empty();
    let e = crate::ui::UiScope::new(&mut world, builder_parent).spawn(Button::build());
    assert!(world.has::<Button>(e));
    assert!(world.has::<crate::ui::Style>(e));
}

#[test]
fn typed_view_keeps_button_registration_metadata() {
    let view = view();
    assert_eq!(view.name(), "Button");
    assert_eq!(view.priority(), Some(40));
    assert!(view.auto_attach().is_some());
}

#[test]
fn attach_ignores_non_button_entities() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Style::default());

    view().auto_attach().unwrap().invoke(&mut world, entity);

    assert!(!world.has::<HitTarget>(entity));
    assert!(!world.has::<InteractionFeedback>(entity));
}

#[test]
fn button_construction_applies_regular_metrics_and_attach_supplies_hit_target() {
    let mut world = World::new();
    let entity = styled_button(&mut world, Button::new(), Style::default());
    let style = world.get::<Style>(entity).unwrap();
    assert_eq!(style.layout.min_height, Dimension::px(28));
    assert_eq!(
        style.layout.padding,
        Padding {
            top: Dimension::px(4),
            right: Dimension::px(8),
            bottom: Dimension::px(4),
            left: Dimension::px(8),
        }
    );
    assert_eq!(style.layout.justify, JustifyContent::Center);
    assert_eq!(style.layout.align, AlignItems::Center);
    assert!(world.has::<HitTarget>(entity));
    assert!(world.has::<InteractionFeedback>(entity));
}

#[test]
fn compact_metrics_preserve_explicit_layout_values() {
    let mut world = World::new();
    let explicit_padding = Padding::all(2);
    let entity = styled_button(
        &mut world,
        Button::new().with_size(ButtonSize::Compact),
        Style {
            layout: crate::ui::layout::LayoutStyle {
                min_height: Dimension::px(44),
                padding: explicit_padding,
                ..crate::ui::layout::LayoutStyle::default()
            },
            ..Style::default()
        },
    );
    let style = world.get::<Style>(entity).unwrap();
    assert_eq!(style.layout.min_height, Dimension::px(44));
    assert_eq!(style.layout.padding, explicit_padding);
}

#[test]
fn compact_metrics_fill_unspecified_layout_values() {
    let mut world = World::new();
    let entity = styled_button(
        &mut world,
        Button::new().with_size(ButtonSize::Compact),
        Style::default(),
    );
    let style = world.get::<Style>(entity).unwrap();
    assert_eq!(style.layout.min_height, Dimension::px(20));
    assert_eq!(style.layout.padding.top, Dimension::px(2));
    assert_eq!(style.layout.padding.right, Dimension::px(4));
}

#[test]
fn regular_metrics_center_text_content() {
    let mut app = crate::app::App::headless(100, 40);
    let button = app.world.spawn_empty();
    app.world.insert(button, crate::ui::Widget::default());
    app.world.insert(button, Button::new());
    app.world.insert(
        button,
        Style {
            layout: crate::ui::layout::LayoutStyle {
                width: Dimension::px(100),
                height: Dimension::px(40),
                ..crate::ui::layout::LayoutStyle::default()
            },
            ..Style::default()
        },
    );
    crate::ui::defaults::initialize(
        &mut app.world,
        button,
        crate::ui::defaults::initial::<Button>(),
        0,
        0,
        false,
    );
    view().auto_attach().unwrap().invoke(&mut app.world, button);

    let label = app.world.spawn_empty();
    app.world.insert(label, crate::ui::Widget::default());
    app.world.insert(label, crate::ui::Parent(button));
    app.world
        .insert(label, crate::ui::widgets::Text::label("OK"));
    app.world.insert(
        label,
        Style {
            layout: crate::ui::layout::LayoutStyle {
                width: Dimension::px(10),
                height: Dimension::px(10),
                ..crate::ui::layout::LayoutStyle::default()
            },
            ..Style::default()
        },
    );
    app.world
        .insert(button, crate::ui::Children(alloc::vec![label]));

    crate::ui::render_system::try_update_layout(
        &mut app.world,
        button,
        &crate::types::Viewport::new(100, 40, crate::types::Fixed::ONE),
    )
    .unwrap();
    let rect = app.world.get::<crate::ui::ComputedRect>(label).unwrap().0;
    assert_eq!(rect.x, crate::types::Fixed::from_int(45));
    assert_eq!(rect.y, crate::types::Fixed::from_int(15));
}

#[test]
fn explicit_twenty_pixel_height_keeps_label_inside_button() {
    let mut app = crate::app::App::headless(80, 20);
    let button = app.world.spawn_empty();
    app.world.insert(button, crate::ui::Widget::default());
    app.world.insert(button, Button::new());
    app.world.insert(
        button,
        Style {
            layout: crate::ui::layout::LayoutStyle {
                width: Dimension::px(80),
                height: Dimension::px(20),
                ..crate::ui::layout::LayoutStyle::default()
            },
            ..Style::default()
        },
    );
    crate::ui::defaults::initialize(
        &mut app.world,
        button,
        crate::ui::defaults::initial::<Button>(),
        0,
        0,
        false,
    );
    view().auto_attach().unwrap().invoke(&mut app.world, button);

    let label = app.world.spawn_empty();
    app.world.insert(label, crate::ui::Widget::default());
    app.world.insert(label, crate::ui::Parent(button));
    app.world
        .insert(label, crate::ui::widgets::Text::label("OK"));
    app.world.insert(
        label,
        Style {
            layout: crate::ui::layout::LayoutStyle {
                width: Dimension::px(10),
                height: Dimension::px(10),
                ..crate::ui::layout::LayoutStyle::default()
            },
            ..Style::default()
        },
    );
    app.world
        .insert(button, crate::ui::Children(alloc::vec![label]));

    crate::ui::render_system::try_update_layout(
        &mut app.world,
        button,
        &crate::types::Viewport::new(80, 20, crate::types::Fixed::ONE),
    )
    .unwrap();
    let rect = app.world.get::<crate::ui::ComputedRect>(label).unwrap().0;
    assert_eq!(rect.y, crate::types::Fixed::from_int(5));
    assert!(rect.y >= crate::types::Fixed::ZERO);
    assert!(rect.y + rect.h <= crate::types::Fixed::from_int(20));
}

#[test]
fn pressed_label_takes_the_pressed_text_color() {
    use crate::prelude::*;
    use crate::render::texture::ColorFormat;
    use crate::surface::FramebufferAccess;
    use crate::surface::framebuf::FramebufSurface;

    #[crate::compose]
    fn fixture() -> Entity {
        ui! {
            Button (
                "OK",
                id: "pressed_label",
                width: 60,
                height: 30,
                font_size: 16,
                normal_color: Color::rgb(0, 0, 0),
                pressed_color: Color::rgb(250, 250, 250),
                text_color: Color::rgb(250, 250, 250),
                pressed_text_color: Color::rgb(200, 0, 0)
            )
        }
    }

    let ink = |pressed: bool| {
        let flush: fn(&[u8], crate::types::PhysicalRect) = |_, _| {};
        let backend = FramebufSurface::builder(60, 30, flush)
            .format(ColorFormat::RGBA8888)
            .build();
        let mut app = App::new(backend);
        let root = app.spawn_root().id();
        app.compose(root, fixture());
        app.set_root(root);
        if pressed {
            let button = app.world.find_by_id("pressed_label").unwrap();
            app.world
                .insert(button, crate::ui::state::InteractionState::Pressed);
        }
        app.render().unwrap();
        app.backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .bytes()
            .chunks_exact(4)
            .filter(|p| p[0] > 120 && p[1] < 80 && p[2] < 80)
            .count()
    };
    assert_eq!(ink(false), 0, "the label keeps its own colour at rest");
    assert!(
        ink(true) > 10,
        "the pressed label is drawn in the pressed colour"
    );
}

#[test]
fn custom_size_leaves_default_layout_untouched() {
    let mut world = World::new();
    let entity = styled_button(
        &mut world,
        Button::new().with_size(ButtonSize::Custom),
        Style::default(),
    );
    let layout = world.get::<Style>(entity).unwrap().layout;
    assert_eq!(layout.padding, Padding::default());
    assert_eq!(layout.min_height, Dimension::Auto);
    assert_eq!(layout.justify, JustifyContent::FlexStart);
    assert_eq!(layout.align, AlignItems::FlexStart);
    assert!(world.has::<HitTarget>(entity));
    assert!(world.has::<InteractionFeedback>(entity));
}
