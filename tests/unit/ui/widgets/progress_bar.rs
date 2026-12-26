use super::*;
use crate::input::event::gesture::GestureEvent;
use crate::input::event::{EventCapacity, runtime};
use crate::ui::dirty::VisualDirty;

#[derive(Default)]
struct ValueTrace(Option<ValueChanged>);

#[crate::event]
fn record_value(input: event!(ValueChanged), values: res!(mut ValueTrace)) {
    values.0 = Some(*input);
}

#[test]
fn build_spawns_progress_bar_with_style_and_typed_event_binding() {
    let mut world = World::new();
    world.insert_resource(ValueTrace::default());
    runtime::configure(
        &mut world,
        EventCapacity::new()
            .commands(crate::input::event::view_input::fixture_capacity())
            .notifications::<ValueChanged>(1)
            .flush_limit(1),
    )
    .unwrap();
    let builder_parent = world.spawn_empty();
    let entity = crate::ui::UiScope::new(&mut world, builder_parent).spawn(
        ProgressBar::build()
            .on_event(ProgressBar::ValueChanged, record_value::callback())
            .style(crate::ui::Style::default()),
    );
    world.insert(entity, crate::ui::ComputedRect(Rect::new(0, 0, 100, 20)));
    assert!(world.has::<crate::ui::Style>(entity));
    assert!(world.has::<crate::ui::Widget>(entity));
    assert!(
        crate::input::event::view_input::invoke_gesture(
            view(),
            &mut world,
            entity,
            &GestureEvent::Tap {
                x: 75.into(),
                y: Fixed::ZERO,
                target: entity,
            }
        )
        .unwrap()
    );
    assert!(world.has::<VisualDirty>(entity));
    assert_eq!(world.resource::<ValueTrace>().unwrap().0, None);
    assert_eq!(crate::ui::delivery::flush(&mut world).unwrap(), 1);
    assert_eq!(
        world.resource::<ValueTrace>().unwrap().0,
        Some(ValueChanged {
            old: Fixed::ZERO,
            new: Fixed::from_ratio(3, 4)
        })
    );
    world.resource_mut::<ValueTrace>().unwrap().0 = None;
    assert!(
        crate::input::event::view_input::invoke_gesture(
            view(),
            &mut world,
            entity,
            &GestureEvent::Tap {
                x: 75.into(),
                y: Fixed::ZERO,
                target: entity,
            }
        )
        .unwrap()
    );
    assert_eq!(crate::ui::delivery::flush(&mut world).unwrap(), 0);
    assert_eq!(world.resource::<ValueTrace>().unwrap().0, None);
}

#[test]
fn bare_builder_does_not_require_notification_storage() {
    let mut world = World::new();
    let builder_parent = world.spawn_empty();
    let entity = crate::ui::UiScope::new(&mut world, builder_parent).spawn(ProgressBar::build());
    world.insert(entity, crate::ui::ComputedRect(Rect::new(0, 0, 100, 20)));
    assert!(world.has::<crate::ui::Style>(entity));
    assert!(
        crate::input::event::view_input::invoke_gesture(
            view(),
            &mut world,
            entity,
            &GestureEvent::Tap {
                x: 150.into(),
                y: Fixed::ZERO,
                target: entity,
            }
        )
        .unwrap()
    );
    assert_eq!(world.get::<ProgressBar>(entity).unwrap().value, Fixed::ONE);
    assert_eq!(crate::ui::delivery::flush(&mut world).unwrap(), 0);

    // Dragging further past clamped max (`1.0`) must not mark VisualDirty again.
    world.remove::<VisualDirty>(entity);
    assert!(
        crate::input::event::view_input::invoke_gesture(
            view(),
            &mut world,
            entity,
            &GestureEvent::DragMove {
                x: 180.into(),
                y: Fixed::ZERO,
                dx: 30.into(),
                dy: Fixed::ZERO,
                target: entity,
            }
        )
        .unwrap()
    );
    assert!(
        !world.has::<VisualDirty>(entity),
        "clamped no-op ProgressBar drag must not spuriously invalidate visual state"
    );
}

#[test]
fn resolve_registered_honors_loaders_and_font_size_native_stops_inheritance() {
    use crate::core::cache::MaxSize;
    use crate::core::resource::{LoadError, ResourceManager};
    use crate::render::font::{Font, FontManager, FontToken};
    use crate::ui::{FontSize, Parent, Style};

    let mut fallback = (*crate::render::font::default_font_manager().fallback_value()).clone();
    fallback.size = 8;
    let mut loaded = fallback.clone();
    loaded.size = 24;
    let fonts: FontManager = ResourceManager::new(MaxSize::Count(8), fallback);
    let loaded_clone = loaded.clone();
    fonts.add_loader(move |token: &str| -> Result<Font, LoadError> {
        if token == FontToken::Default.cache_key() {
            Ok(loaded_clone.clone())
        } else {
            Err(LoadError::NotMine)
        }
    });
    let resolved = fonts
        .resolve_registered(FontToken::Default.cache_key())
        .expect("resolve_registered must resolve tokens served by add_loader");
    assert_eq!(resolved.size, 24);

    // Parent has FontSize::Pixels(16), child sets FontSize::Native -> child must resolve
    // native font metrics (24px), NOT inherit ancestor's 16px!
    let mut world = World::new();
    let parent = world.spawn_empty();
    let child = world.spawn_empty();
    world.insert(
        parent,
        Style {
            font_size: FontSize::Pixels(16),
            ..Style::default()
        },
    );
    world.insert(
        child,
        Style {
            font_size: FontSize::Native,
            ..Style::default()
        },
    );
    world.insert(child, Parent(parent));
    let lh = super::super::cell_helpers::resolve_inherited_event_line_height(
        child,
        &|e| world.get::<Parent>(e).map(|p| p.0),
        &|e| world.get::<Style>(e),
        Some(&fonts),
    );
    assert_eq!(
        lh,
        loaded.metrics(24).line_height.max(Fixed::ONE),
        "FontSize::Native must stop FontSize::Pixels inheritance"
    );
}
