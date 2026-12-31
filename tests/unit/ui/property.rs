use core::any::TypeId;

use super::*;
use crate::core::reactive::{Signal, flush_signal_dirty};
use crate::test_support::tracked_allocations;
use crate::types::{Dimension, Fixed, Rect, Transform};
use crate::ui::dirty::{Dirty, VisualDirty};
use crate::ui::widgets::{Button, Checkbox, ParagraphStyle, ProgressBar, Slider, Switch, Text};
use crate::ui::{Children, Parent, Widget};

#[test]
fn every_bindable_schema_property_has_a_native_property() {
    macro_rules! native {
        ($($name:ident),+ $(,)?) => {{
            fn assert_property<P: Property>() {}
            $(assert_property::<prop::$name>();)+
            [$(stringify!($name)),+]
        }};
    }
    let native = native![
        TextContent,
        ImageSource,
        Visible,
        RenderKey,
        Transform,
        ScrollOffset,
        TextPath,
        ProgressValue,
        ProgressTrackColor,
        ProgressFillColor,
        SliderValue,
        LazyListItems,
        LazyListExtent,
        SwitchOn,
        CheckboxChecked,
        BackgroundColor,
        BorderColor,
        BorderWidth,
        OutlineColor,
        OutlineWidth,
        TextColor,
        FontSize,
        Direction,
        FlexWrap,
        JustifyContent,
        AlignItems,
        Padding,
        Grow,
        Shrink,
        Position,
        ClipChildren,
        Gap,
        Frame,
        RowGap,
        ColumnGap,
        Width,
        MinWidth,
        MaxWidth,
        Height,
        MinHeight,
        MaxHeight,
        Left,
        Right,
        Top,
        Bottom,
        AlignSelf,
        Inset,
        AspectRatio,
        GridColumns,
        GridRowHeight,
        ColSpan,
        Paragraph,
        ButtonNormalColor,
        Class,
        BorderRadius,
        TranslateX,
        TranslateY,
        ScaleX,
        ScaleY,
        RotateDeg,
        Opacity,
        Origin,
        TabBarCount,
        TabBarSelected,
        TabBarIndicatorColor,
        TabBarIndicatorHeight,
        SliderMin,
        SliderMax,
        SliderTrackColor,
        SliderFillColor,
        SliderThumbColor,
        CheckboxUncheckedColor,
        CheckboxCheckedColor,
        SwitchOffColor,
        SwitchOnColor,
        IconColor,
        IconPath,
        ImageCompositeMode,
        ImageMode,
        ImageNineSlice,
        ImageSrcRect,
        TextSpans,
        ScrollbarVisibility,
    ];
    // `ui!` writes these fields directly because their widgets are generic over the route.
    let typed_field = ["Page", "PageTransition"];
    for desc in mirui_schema::prop::BUILTIN_PROPS {
        if desc.supports_reactive || desc.supports_responsive {
            assert!(
                native.contains(&desc.rust_name) || typed_field.contains(&desc.rust_name),
                "`ui!` binds `{}` through `prop::{}`, which is not declared",
                desc.attr_name,
                desc.rust_name
            );
        }
    }
}

#[test]
fn scroll_offset_property_preserves_fractional_axes_and_visual_only_invalidation() {
    use crate::input::event::scroll::ScrollOffset;

    let mut world = World::new();
    let node = world.spawn_empty();
    world.insert(node, Widget::default());
    let position = ScrollOffset {
        x: -Fixed::ONE / 4,
        y: Fixed::from_int(80) + Fixed::ONE / 2,
    };
    assert_eq!(
        apply_to_world::<prop::ScrollOffset>(&mut world, node, position),
        PropertyChange::Unchanged
    );
    assert!(!world.has::<ScrollOffset>(node));
    assert!(!world.has::<VisualDirty>(node));

    world.insert(node, ScrollOffset::default());
    world.watch_component_revision::<ScrollOffset>();
    let mut queue = crate::ecs::commands::CommandQueue::default();
    let mut batch = queue.begin();
    batch.commands().set::<prop::ScrollOffset>(node, position);
    batch.finish(&mut world).unwrap();
    assert_eq!(world.get::<ScrollOffset>(node), Some(&position));
    assert!(world.has::<VisualDirty>(node));
    assert!(!world.has::<Dirty>(node));

    world.remove::<VisualDirty>(node);
    let revision = world.component_revision::<ScrollOffset>();
    assert_eq!(
        apply_to_world::<prop::ScrollOffset>(&mut world, node, position),
        PropertyChange::Unchanged
    );
    assert_eq!(world.component_revision::<ScrollOffset>(), revision);
    assert!(!world.has::<VisualDirty>(node));
    assert_eq!(
        apply_to_world::<prop::ScrollOffset>(&mut world, node, ScrollOffset::default()),
        PropertyChange::Visual
    );
    assert!(!world.has::<Dirty>(node));
}

#[test]
fn transform_property_records_subtree_motion_without_invalidating_local_content() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Widget::default());
    let child = world.spawn_empty();
    world.insert(entity, Children(alloc::vec![child]));
    world.insert(child, Parent(entity));
    let transform = Transform::scale(Fixed::from_int(2), Fixed::from_int(2));

    assert_eq!(
        apply_to_world::<prop::Transform>(&mut world, entity, transform),
        PropertyChange::Transform
    );
    assert_eq!(
        world
            .get::<crate::ui::widgets::WidgetTransform>(entity)
            .map(|value| value.0),
        Some(transform)
    );
    assert!(
        world
            .get::<VisualDirty>(entity)
            .is_some_and(|dirty| dirty.transforms_subtree())
    );
    assert!(!world.has::<VisualDirty>(child));
    assert!(!world.has::<Dirty>(entity));
    assert!(!world.has::<Dirty>(child));
    world.remove::<VisualDirty>(entity);
    world.remove::<VisualDirty>(child);

    assert_eq!(
        apply_to_world::<prop::Transform>(&mut world, entity, transform),
        PropertyChange::Unchanged
    );
    assert!(!world.has::<VisualDirty>(entity));
    assert!(!world.has::<VisualDirty>(child));
    assert_eq!(
        tracked_allocations(|| {
            apply_to_world::<prop::Transform>(&mut world, entity, Transform::IDENTITY);
        }),
        0
    );
    assert!(!world.has::<VisualDirty>(child));
    assert!(!world.has::<Dirty>(child));
}

#[test]
fn render_key_invalidates_visuals_only_when_it_changes() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Widget::default());

    assert_eq!(
        apply_to_world::<prop::RenderKey>(&mut world, entity, 7),
        PropertyChange::Visual
    );
    assert!(world.has::<crate::ui::dirty::VisualDirty>(entity));
    assert!(!world.has::<Dirty>(entity));

    world.remove::<crate::ui::dirty::VisualDirty>(entity);
    assert_eq!(
        apply_to_world::<prop::RenderKey>(&mut world, entity, 7),
        PropertyChange::Unchanged
    );
    assert!(!world.has::<crate::ui::dirty::VisualDirty>(entity));
}

#[test]
fn deferred_property_uses_the_same_change_classification() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Widget::default());
    let mut queue = crate::ecs::commands::CommandQueue::default();

    let mut batch = queue.begin();
    batch.commands().set::<prop::RenderKey>(entity, 9);
    batch.finish(&mut world).unwrap();

    assert_eq!(world.get::<crate::ui::RenderKey>(entity).unwrap().0, 9);
    assert!(world.has::<VisualDirty>(entity));
    assert!(!world.has::<Dirty>(entity));

    world.remove::<VisualDirty>(entity);
    let allocations = tracked_allocations(|| {
        let mut batch = queue.begin();
        batch.commands().set::<prop::RenderKey>(entity, 10);
        batch.finish(&mut world).unwrap();
    });
    assert_eq!(allocations, 0);
    assert_eq!(world.get::<crate::ui::RenderKey>(entity).unwrap().0, 10);
    assert!(world.has::<VisualDirty>(entity));
}

#[test]
fn reactive_property_preserves_visual_only_invalidation() {
    use crate::render::path::{Path, PathStore};
    use crate::text::TextPath;

    let mut world = World::new();
    world.insert_resource(PathStore::new(1).unwrap());
    let entity = world.spawn_empty();
    world.insert(entity, Widget::default());
    let path = world
        .resource_mut::<PathStore>()
        .unwrap()
        .insert(Path::new())
        .unwrap();
    world.widget_mut(entity).unwrap().text_path(
        TextPath::new(path)
            .with_range(crate::types::Fixed::ZERO..crate::types::Fixed::from_int(80)),
    );
    world.remove::<Dirty>(entity);

    crate::core::reactive::with_world_scope(&mut world, || {
        super::apply::<prop::TextPath>(
            entity,
            TextPath::new(path)
                .with_range(crate::types::Fixed::from_int(12)..crate::types::Fixed::from_int(92)),
        );
    });

    assert!(!world.has::<Dirty>(entity));
    assert!(world.has::<crate::ui::dirty::VisualDirty>(entity));
}

#[test]
fn typed_property_updates_share_widget_mut() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Widget::default());
    world.insert(entity, crate::ui::Style::default());

    world
        .widget_mut(entity)
        .unwrap()
        .set::<prop::Width>(Dimension::from(240))
        .set::<prop::Height>(Dimension::from(120))
        .set::<prop::MinHeight>(Dimension::from(80));

    let layout = &world.get::<crate::ui::Style>(entity).unwrap().layout;
    assert_eq!(layout.width, Dimension::from(240));
    assert_eq!(layout.height, Dimension::from(120));
    assert_eq!(layout.min_height, Dimension::from(80));
}

#[test]
fn reactive_projection_properties_update_semantic_widgets() {
    let mut world = World::new();
    let parent = world.spawn_empty();
    world.insert(parent, Widget::default());
    let visible = world.spawn_empty();
    world.insert(visible, Widget::default());
    world.insert(visible, Parent(parent));
    let child = world.spawn_empty();
    world.insert(child, Widget::default());
    world.insert(child, Dirty);
    world.insert(child, VisualDirty::New);
    world.insert(visible, Children(alloc::vec![child]));
    assert_eq!(
        apply_to_world::<prop::Visible>(&mut world, visible, false),
        PropertyChange::Layout
    );
    assert!(world.has::<crate::ui::Hidden>(visible));
    assert!(!world.has::<Dirty>(visible));
    assert!(!world.has::<Dirty>(child));
    assert!(!world.has::<VisualDirty>(child));
    assert!(world.has::<Dirty>(parent));
    assert_eq!(
        apply_to_world::<prop::Visible>(&mut world, visible, true),
        PropertyChange::Layout
    );
    assert!(!world.has::<crate::ui::Hidden>(visible));
    assert!(world.has::<Dirty>(visible));
    assert!(world.has::<Dirty>(child));

    let progress = world.spawn_empty();
    world.insert(progress, Widget::default());
    world.insert(progress, ProgressBar::new());
    assert_eq!(
        apply_to_world::<prop::ProgressValue>(&mut world, progress, Fixed::from_ratio(1, 2)),
        PropertyChange::Visual
    );
    assert_eq!(
        world.get::<ProgressBar>(progress).unwrap().value,
        Fixed::from_ratio(1, 2)
    );
    let track = crate::ui::theme::ThemedColor::from(crate::types::Color::rgb(20, 30, 40));
    let fill = crate::ui::theme::ThemedColor::from(crate::types::Color::rgb(80, 200, 120));
    assert_eq!(
        apply_to_world::<prop::ProgressTrackColor>(&mut world, progress, track),
        PropertyChange::Visual
    );
    assert_eq!(
        apply_to_world::<prop::ProgressFillColor>(&mut world, progress, fill),
        PropertyChange::Visual
    );
    assert_eq!(
        world.get::<ProgressBar>(progress).unwrap().track_color,
        track
    );
    assert_eq!(world.get::<ProgressBar>(progress).unwrap().fill_color, fill);
    assert_eq!(
        apply_to_world::<prop::ProgressTrackColor>(&mut world, progress, track),
        PropertyChange::Unchanged
    );
    assert_eq!(
        apply_to_world::<prop::ProgressFillColor>(&mut world, progress, fill),
        PropertyChange::Unchanged
    );
}

#[test]
fn slider_projection_clamps_and_skips_unchanged_values() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Widget::default());
    world.insert(entity, Slider::new(Fixed::ZERO, Fixed::from_int(10)));

    assert_eq!(
        apply_to_world::<prop::SliderValue>(&mut world, entity, Fixed::from_int(20)),
        PropertyChange::Visual
    );
    assert_eq!(
        world.get::<Slider>(entity).unwrap().value,
        Fixed::from_int(10)
    );
    world.remove::<VisualDirty>(entity);
    assert_eq!(
        apply_to_world::<prop::SliderValue>(&mut world, entity, Fixed::from_int(11)),
        PropertyChange::Unchanged
    );
    assert!(!world.has::<VisualDirty>(entity));
}

#[test]
fn unchanged_plain_text_does_not_invalidate_layout() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Widget::default());
    world.insert(entity, Text::from("ready"));

    assert_eq!(
        apply_to_world::<prop::TextContent>(&mut world, entity, "ready".into()),
        PropertyChange::Unchanged
    );
    assert!(!world.has::<Dirty>(entity));

    assert_eq!(
        apply_to_world::<prop::TextContent>(&mut world, entity, "running".into()),
        PropertyChange::Layout
    );
    assert!(world.has::<Dirty>(entity));
}

#[test]
fn switch_projection_animates_external_changes_without_restarting() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Widget::default());
    world.insert(entity, Switch::new());
    world.insert(entity, crate::ui::ComputedRect(Rect::new(0, 0, 54, 24)));

    assert_eq!(
        apply_to_world::<prop::SwitchOn>(&mut world, entity, true),
        PropertyChange::Visual
    );
    assert!(world.get::<Switch>(entity).unwrap().on);
    assert!(
        world
            .resource::<crate::anim::PropertyAnimationPool>()
            .unwrap()
            .has_tracks_for(entity)
    );
    assert_eq!(
        apply_to_world::<prop::SwitchOn>(&mut world, entity, true),
        PropertyChange::Unchanged
    );
}

#[test]
fn checkbox_projection_updates_without_user_event() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Widget::default());
    world.insert(entity, Checkbox::new());
    assert_eq!(
        apply_to_world::<prop::CheckboxChecked>(&mut world, entity, true),
        PropertyChange::Visual
    );
    assert!(world.get::<Checkbox>(entity).unwrap().checked);
    world.remove::<VisualDirty>(entity);
    assert_eq!(
        apply_to_world::<prop::CheckboxChecked>(&mut world, entity, true),
        PropertyChange::Unchanged
    );
    assert!(!world.has::<VisualDirty>(entity));
}

#[test]
fn value_control_dsl_bindings_follow_signals() {
    let mut world = World::new();
    world.insert_resource(crate::ui::IdMap::new());
    let root = crate::ui::builder::WidgetBuilder::new(&mut world).id();
    let level = Signal::new(Fixed::from_int(3));
    let enabled = Signal::new(false);
    let checked = Signal::new(false);
    let bound_level = level.clone();
    let bound_enabled = enabled.clone();
    let bound_checked = checked.clone();

    {
        let mut cx = ::mirui::ui::UiScope::new(&mut world, root);
        crate::ui! {
            Column () {
                Slider (
                    min: Fixed::ZERO,
                    max: Fixed::from_int(10),
                    value: ${ bound_level.get() }
                )
                Switch (on: ${ bound_enabled.get() })
                Checkbox (checked: ${ bound_checked.get() })
            }
        }
    };

    let column = world.get::<Children>(root).unwrap().0[0];
    let controls = &world.get::<Children>(column).unwrap().0;
    let slider = controls[0];
    let switch = controls[1];
    let checkbox = controls[2];
    assert_eq!(
        world.get::<Slider>(slider).unwrap().value,
        Fixed::from_int(3)
    );
    assert!(!world.get::<Switch>(switch).unwrap().on);
    assert!(!world.get::<Checkbox>(checkbox).unwrap().checked);

    level.set(Fixed::from_int(7));
    enabled.set(true);
    checked.set(true);
    flush_signal_dirty(&mut world);
    assert_eq!(
        world.get::<Slider>(slider).unwrap().value,
        Fixed::from_int(7)
    );
    assert!(world.get::<Switch>(switch).unwrap().on);
    assert!(world.get::<Checkbox>(checkbox).unwrap().checked);
}

#[test]
fn reactive_position_bindings_convert_values_and_invalidate_layout() {
    let mut world = World::new();
    let root = crate::ui::builder::WidgetBuilder::new(&mut world).id();
    let left = Signal::new(12_i32);
    let top = Signal::new(Dimension::percent(25));
    let bound_left = left.clone();
    let bound_top = top.clone();

    {
        let mut cx = ::mirui::ui::UiScope::new(&mut world, root);
        crate::ui! {
            View (
                left: ${ bound_left.get() },
                top: ${ bound_top.get() }
            )
        }
    };

    let view = world.get::<Children>(root).unwrap().0[0];
    let layout = &world.get::<crate::ui::Style>(view).unwrap().layout;
    assert_eq!(layout.left, Dimension::px(12));
    assert_eq!(layout.top, Dimension::percent(25));

    world.remove::<Dirty>(view);
    left.set(-8);
    top.set(Dimension::px(44));
    flush_signal_dirty(&mut world);

    let layout = &world.get::<crate::ui::Style>(view).unwrap().layout;
    assert_eq!(layout.left, Dimension::px(-8));
    assert_eq!(layout.top, Dimension::px(44));
    assert!(world.has::<Dirty>(view));
}

#[test]
fn reactive_border_bindings_convert_values_and_invalidate_visuals() {
    let mut world = World::new();
    let root = crate::ui::builder::WidgetBuilder::new(&mut world).id();
    let color = Signal::new(crate::types::Color::rgb(20, 40, 60));
    let width = Signal::new(2_i32);
    let bound_color = color.clone();
    let bound_width = width.clone();

    {
        let mut cx = ::mirui::ui::UiScope::new(&mut world, root);
        crate::ui! {
            View (
                border_color: ${ bound_color.get() },
                border_width: ${ bound_width.get() }
            )
        }
    };

    let view = world.get::<Children>(root).unwrap().0[0];
    let style = world.get::<crate::ui::Style>(view).unwrap();
    assert_eq!(
        style.border_color,
        Some(crate::types::Color::rgb(20, 40, 60).into())
    );
    assert_eq!(style.border_width, Fixed::from_int(2));

    world.remove::<VisualDirty>(view);
    world.remove::<Dirty>(view);
    color.set(crate::types::Color::rgb(80, 100, 120));
    flush_signal_dirty(&mut world);

    let style = world.get::<crate::ui::Style>(view).unwrap();
    assert_eq!(
        style.border_color,
        Some(crate::types::Color::rgb(80, 100, 120).into())
    );
    assert_eq!(style.border_width, Fixed::from_int(2));
    assert!(world.has::<VisualDirty>(view));
    assert!(!world.has::<Dirty>(view));

    world.remove::<VisualDirty>(view);
    world.remove::<Dirty>(view);
    width.set(4);
    flush_signal_dirty(&mut world);

    let style = world.get::<crate::ui::Style>(view).unwrap();
    assert_eq!(style.border_width, Fixed::from_int(4));
    assert!(world.has::<Dirty>(view));
}

#[test]
fn reactive_outline_bindings_clamp_auto_remove_and_stay_visual_only() {
    let mut world = World::new();
    let root = crate::ui::builder::WidgetBuilder::new(&mut world).id();
    let color = Signal::new(crate::types::Color::rgb(20, 40, 60));
    let width = Signal::new(2_i32);
    let bound_color = color.clone();
    let bound_width = width.clone();

    {
        let mut cx = ::mirui::ui::UiScope::new(&mut world, root);
        crate::ui! {
            View (
                outline_color: ${ bound_color.get() },
                outline_width: ${ bound_width.get() }
            )
        }
    };

    let view = world.get::<Children>(root).unwrap().0[0];
    assert_eq!(
        world.get::<crate::ui::Outline>(view),
        Some(&crate::ui::Outline {
            color: Some(crate::types::Color::rgb(20, 40, 60).into()),
            width: Fixed::from_int(2),
        })
    );

    world.remove::<VisualDirty>(view);
    world.remove::<Dirty>(view);
    color.set(crate::types::Color::rgb(80, 100, 120));
    flush_signal_dirty(&mut world);

    assert_eq!(
        world.get::<crate::ui::Outline>(view),
        Some(&crate::ui::Outline {
            color: Some(crate::types::Color::rgb(80, 100, 120).into()),
            width: Fixed::from_int(2),
        })
    );
    assert!(world.has::<VisualDirty>(view));
    assert!(!world.has::<Dirty>(view));

    world.remove::<VisualDirty>(view);
    world.remove::<Dirty>(view);
    width.set(-5);
    flush_signal_dirty(&mut world);

    let outline = world.get::<crate::ui::Outline>(view).unwrap();
    assert_eq!(outline.width, Fixed::ZERO);
    assert!(!outline.is_visible());
    assert!(world.has::<VisualDirty>(view));
    assert!(!world.has::<Dirty>(view));
}

#[test]
fn outline_presets_tuples_stylesheet_and_origin_do_not_latch() {
    use crate::ui::style::{StylePreset, StyleSheet};
    use crate::ui::theme::{ColorToken, ThemedColor};
    use crate::ui::widgets::TransformOrigin;

    const BASE: StylePreset = crate::style! {
        bg_color: ColorToken::Surface,
        outline_color: ColorToken::Outline,
    };
    const ACTIVE: StylePreset = crate::style! {
        outline_width: 2,
    };

    let mut world = World::new();
    let mut sheet = StyleSheet::new();
    sheet.set(
        "focused",
        crate::style! {
            outline: (ColorToken::Primary, 3),
            origin: TransformOrigin::TOP_LEFT,
        },
    );
    world.insert_resource(sheet);

    let root = crate::ui::builder::WidgetBuilder::new(&mut world).id();
    let class = Signal::new("focused");
    let bound_class = class.clone();
    {
        let mut cx = ::mirui::ui::UiScope::new(&mut world, root);
        crate::ui! {
            Column () {
                View (style: (BASE, ACTIVE))
                View (class: ${ bound_class.get() })
            }
        };
    }
    crate::ui::style::classes::reconcile_classes(&mut world);

    let column = world.get::<Children>(root).unwrap().0[0];
    let children = world.get::<Children>(column).unwrap().0.clone();
    assert_eq!(
        world.get::<crate::ui::Outline>(children[0]),
        Some(&crate::ui::Outline {
            color: Some(ThemedColor::Token(ColorToken::Outline)),
            width: Fixed::from_int(2),
        })
    );

    let classed = children[1];
    assert_eq!(
        world.get::<crate::ui::Outline>(classed),
        Some(&crate::ui::Outline::new(ColorToken::Primary, 3))
    );
    assert_eq!(
        world.get::<TransformOrigin>(classed),
        Some(&TransformOrigin::TOP_LEFT)
    );

    class.set("");
    flush_signal_dirty(&mut world);
    crate::ui::style::classes::reconcile_classes(&mut world);
    assert_eq!(world.get::<crate::ui::Outline>(classed), None);
    assert_eq!(
        world.get::<TransformOrigin>(classed),
        Some(&TransformOrigin::CENTER)
    );

    class.set("focused");
    flush_signal_dirty(&mut world);
    crate::ui::style::classes::reconcile_classes(&mut world);
    assert_eq!(
        world.get::<crate::ui::Outline>(classed),
        Some(&crate::ui::Outline::new(ColorToken::Primary, 3))
    );
    assert_eq!(
        world.get::<TransformOrigin>(classed),
        Some(&TransformOrigin::TOP_LEFT)
    );
}

#[test]
fn dead_entities_do_not_produce_widget_handles() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.despawn(entity);
    assert!(world.widget_mut(entity).is_none());
}

#[test]
fn non_widget_entities_do_not_produce_widget_handles() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    assert!(world.widget_mut(entity).is_none());
}

#[test]
fn unchanged_layout_property_does_not_invalidate_widget() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Widget::default());
    world.insert(entity, crate::ui::Style::default());

    apply_to_world::<prop::Width>(&mut world, entity, Dimension::Auto);
    assert!(!world.has::<Dirty>(entity));

    apply_to_world::<prop::Width>(&mut world, entity, Dimension::px(120));
    assert!(world.has::<Dirty>(entity));
}

#[test]
fn transform_property_preserves_instance_and_publishes_only_changed_values() {
    use crate::types::Transform;
    use crate::ui::widgets::WidgetTransform;

    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Widget::default());
    let kind = TypeId::of::<WidgetTransform>();
    world.watch_component_lifetime(kind);
    world.watch_component_type(kind);

    let first = Transform::translate(Fixed::from_int(3), Fixed::from_int(5));
    assert!(matches!(
        apply_to_world::<prop::Transform>(&mut world, entity, first),
        PropertyChange::Transform
    ));
    let generation = world.component_generation(entity, kind);
    assert!(generation.is_some());
    world.drain_component_changes(|_, _| {});
    world.remove::<VisualDirty>(entity);

    assert!(matches!(
        apply_to_world::<prop::Transform>(&mut world, entity, first),
        PropertyChange::Unchanged
    ));
    world.drain_component_changes(|_, _| panic!("unchanged transform was published"));
    assert!(!world.has::<VisualDirty>(entity));

    let second = Transform::translate(Fixed::from_int(7), Fixed::from_int(11));
    assert!(matches!(
        apply_to_world::<prop::Transform>(&mut world, entity, second),
        PropertyChange::Transform
    ));
    assert_eq!(world.component_generation(entity, kind), generation);
    assert_eq!(world.get::<WidgetTransform>(entity).unwrap().0, second);
    assert!(
        world
            .get::<VisualDirty>(entity)
            .unwrap()
            .transforms_subtree()
    );
    let mut changes = 0;
    world.drain_component_changes(|_, change| {
        assert_eq!(change.key, kind.into());
        changes += 1;
    });
    assert_eq!(changes, 1);
}

#[test]
fn style_properties_publish_precise_change_kind() {
    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Widget::default());
    world.insert(entity, crate::ui::Style::default());
    world.watch_component_type(TypeId::of::<crate::ui::Style>());
    world.drain_component_changes(|_, _| {});

    apply_to_world::<prop::BackgroundColor>(
        &mut world,
        entity,
        crate::ui::ColorToken::Primary.into(),
    );
    let mut changes = alloc::vec::Vec::new();
    world.drain_component_changes(|_, change| changes.push(change));
    assert_eq!(changes.len(), 1);
    assert_eq!(
        changes[0].kind,
        crate::ecs::world::ComponentChangeKind::Visual
    );

    apply_to_world::<prop::FontSize>(&mut world, entity, 18.into());
    changes.clear();
    world.drain_component_changes(|_, change| changes.push(change));
    assert_eq!(changes.len(), 1);
    assert_eq!(
        changes[0].kind,
        crate::ecs::world::ComponentChangeKind::InheritedStyle(crate::ui::style::FONT_SIZE)
    );

    let _ = world.get_mut::<crate::ui::Style>(entity);
    changes.clear();
    world.drain_component_changes(|_, change| changes.push(change));
    assert_eq!(changes.len(), 1);
    assert_eq!(
        changes[0].kind,
        crate::ecs::world::ComponentChangeKind::Component
    );
}

#[test]
fn button_text_shorthand_and_reactive_text_use_label_paragraphs() {
    let mut world = World::new();
    world.insert_resource(crate::ui::IdMap::new());
    let root = crate::ui::builder::WidgetBuilder::new(&mut world).id();
    let label = Signal::new(alloc::string::String::from("Idle"));
    let bound_label = label.clone();

    {
        let mut cx = ::mirui::ui::UiScope::new(&mut world, root);
        crate::ui! {
            Column () {
                Button ("Save")
                Button (text: ${ bound_label.get() })
                Text ("Body")
            }
        }
    };

    let column = world.get::<Children>(root).unwrap().0[0];
    let children = &world.get::<Children>(column).unwrap().0;
    let static_button = children[0];
    let reactive_button = children[1];
    let body_text = children[2];
    for (entity, expected) in [(static_button, "Save"), (reactive_button, "Idle")] {
        assert!(world.has::<Button>(entity));
        let text = world.get::<Text>(entity).expect("Button owns Text");
        assert_eq!(text.resolve(world.resource()).as_ref(), expected);
        assert_eq!(text.paragraph(), &ParagraphStyle::label());
    }
    assert_eq!(
        world.get::<Text>(body_text).unwrap().paragraph(),
        &ParagraphStyle::default()
    );

    label.set(alloc::string::String::from("Saved"));
    flush_signal_dirty(&mut world);
    let text = world
        .get::<Text>(reactive_button)
        .expect("reactive Button keeps Text");
    assert_eq!(text.resolve(world.resource()).as_ref(), "Saved");
    assert_eq!(text.paragraph(), &ParagraphStyle::label());
}

#[test]
fn button_paragraph_replaces_the_centred_label_style() {
    use crate::ui::widgets::TextAlign;

    let mut world = World::new();
    world.insert_resource(crate::ui::IdMap::new());
    let root = crate::ui::builder::WidgetBuilder::new(&mut world).id();
    let label = Signal::new(alloc::string::String::from("Idle"));
    let bound_label = label.clone();
    let bounded_label = label.clone();
    let start = ParagraphStyle::label().with_align(TextAlign::Start);

    {
        let mut cx = ::mirui::ui::UiScope::new(&mut world, root);
        crate::ui! {
            Column () {
                Button ("Save", paragraph: start.clone())
                Button (text: ${ bound_label.get() }, paragraph: start.clone())
                Button (text: ${ bounded_label.get() }, capacity: 8, paragraph: start.clone())
            }
        }
    };

    let column = world.get::<Children>(root).unwrap().0[0];
    let buttons = world.get::<Children>(column).unwrap().0.clone();
    label.set(alloc::string::String::from("Saved"));
    flush_signal_dirty(&mut world);
    for (entity, expected) in buttons.into_iter().zip(["Save", "Saved", "Saved"]) {
        let text = world.get::<Text>(entity).expect("Button owns Text");
        assert_eq!(text.resolve(world.resource()).as_ref(), expected);
        assert_eq!(text.paragraph(), &start);
    }
}

#[test]
fn line_height_reaches_the_paragraph_of_text_and_button_labels() {
    let mut world = World::new();
    world.insert_resource(crate::ui::IdMap::new());
    let root = crate::ui::builder::WidgetBuilder::new(&mut world).id();
    {
        let mut cx = ::mirui::ui::UiScope::new(&mut world, root);
        crate::ui! {
            Column () {
                Text ("Body", line_height: 15)
                Text ("Label", line_height: 12, paragraph: ParagraphStyle::label())
                Button ("Save", line_height: 9)
            }
        }
    };
    let column = world.get::<Children>(root).unwrap().0[0];
    let children = world.get::<Children>(column).unwrap().0.clone();
    let expected = [
        ParagraphStyle::default().with_line_height(15),
        ParagraphStyle::label().with_line_height(12),
        ParagraphStyle::label().with_line_height(9),
    ];
    for (entity, paragraph) in children.into_iter().zip(expected) {
        assert_eq!(world.get::<Text>(entity).unwrap().paragraph(), &paragraph);
    }
}

#[test]
fn dynamic_bounded_text_writes_in_place_without_allocations() {
    let mut world = World::new();
    let entity = crate::ui::builder::WidgetBuilder::new(&mut world).id();
    world.insert(entity, Text::new_bounded(12).unwrap());

    let mut scratch = [0u8; 32];
    // Prime lazy dirty storage and reactive world scope before measuring steady-state allocations.
    assert_eq!(
        apply_text_str(&mut world, entity, "Count: 0"),
        PropertyChange::Layout
    );
    crate::core::reactive::with_world_scope(&mut world, || {
        apply_bounded_text_into(entity, &mut scratch, format_args!("IMG_{:04}", 0));
    });

    let allocs = crate::test_support::tracked_allocations(|| {
        assert_eq!(
            apply_text_str(&mut world, entity, "Count: 1"),
            PropertyChange::Layout
        );
        assert_eq!(
            apply_text_str(&mut world, entity, "Count: 1"),
            PropertyChange::Unchanged
        );
        crate::core::reactive::with_world_scope(&mut world, || {
            apply_bounded_text_into(entity, &mut scratch, format_args!("IMG_{:04}", 42));
        });
    });
    assert_eq!(allocs, 0);
    assert_eq!(
        world.get::<Text>(entity).unwrap().resolve(None).as_ref(),
        "IMG_0042"
    );

    // Overflow keeps previous text and records capacity error.
    crate::core::reactive::with_world_scope(&mut world, || {
        apply_bounded_text_into(entity, &mut scratch, format_args!("too_long_for_12_bytes"));
    });
    assert_eq!(
        world.get::<Text>(entity).unwrap().resolve(None).as_ref(),
        "IMG_0042"
    );
    assert_eq!(
        world.get::<Text>(entity).unwrap().last_content_error(),
        Some(crate::ui::widgets::text::TextContentError::Capacity {
            required: 21,
            capacity: 12,
        })
    );
}

#[test]
fn schema_dispatch_applies_properties_via_const_table_without_allocs() {
    use mirui_schema::prop::PropId;
    use schema_dispatch::{DynamicPropValue, PropDispatchError, apply_prop};

    let mut world = World::new();
    let entity = crate::ui::builder::WidgetBuilder::new(&mut world).id();
    world.insert(entity, Text::new_bounded(16).unwrap());

    // Prime lazy storages before asserting 0 allocs on steady-state dispatch.
    apply_prop(
        &mut world,
        entity,
        PropId::TextContent,
        DynamicPropValue::Str("init"),
    )
    .unwrap();
    apply_prop(
        &mut world,
        entity,
        PropId::Visible,
        DynamicPropValue::Bool(true),
    )
    .unwrap();
    apply_prop(
        &mut world,
        entity,
        PropId::BackgroundColor,
        DynamicPropValue::ThemedColor(crate::types::Color::rgb(10, 20, 30).into()),
    )
    .unwrap();
    apply_prop(
        &mut world,
        entity,
        PropId::Width,
        DynamicPropValue::Dimension(crate::types::Dimension::px(40)),
    )
    .unwrap();

    let allocs = crate::test_support::tracked_allocations(|| {
        apply_prop(
            &mut world,
            entity,
            PropId::TextContent,
            DynamicPropValue::Str("updated"),
        )
        .unwrap();
        apply_prop(
            &mut world,
            entity,
            PropId::Width,
            DynamicPropValue::Dimension(crate::types::Dimension::px(80)),
        )
        .unwrap();
    });
    assert_eq!(allocs, 0);
    assert_eq!(
        world.get::<Text>(entity).unwrap().resolve(None).as_ref(),
        "updated"
    );
    assert_eq!(
        world.get::<crate::ui::Style>(entity).unwrap().layout.width,
        crate::types::Dimension::px(80)
    );
    assert_eq!(
        apply_prop(
            &mut world,
            entity,
            PropId::Visible,
            DynamicPropValue::U32(1)
        ),
        Err(PropDispatchError::TypeMismatch {
            prop: PropId::Visible,
        })
    );
}

#[test]
fn property_effect_roles_match_schema_table() {
    use crate::core::reactive::BindingRole;
    use mirui_schema::prop::{PropertyEffectRole, effect_role_for_marker};

    fn expect_role<P: Property>(name: &str) {
        let expected = match effect_role_for_marker(name) {
            PropertyEffectRole::Ordinary => BindingRole::Ordinary,
            PropertyEffectRole::Display => BindingRole::Display,
            PropertyEffectRole::Maintenance => BindingRole::Maintenance,
        };
        assert_eq!(
            P::EFFECT_ROLE,
            expected,
            "Property::EFFECT_ROLE drifted from mirui-schema for {name}"
        );
    }

    macro_rules! check_all {
        ($($prop:ident),+ $(,)?) => {
            $(expect_role::<prop::$prop>(stringify!($prop));)+
        };
    }

    check_all!(
        Class,
        TabBarCount,
        TabBarSelected,
        TabBarIndicatorColor,
        TabBarIndicatorHeight,
        ProgressTrackColor,
        ProgressFillColor,
        SliderTrackColor,
        SliderFillColor,
        SliderThumbColor,
        CheckboxUncheckedColor,
        CheckboxCheckedColor,
        SwitchOffColor,
        SwitchOnColor,
        IconColor,
        ImageCompositeMode,
        ImageMode,
        ImageNineSlice,
        ImageSrcRect,
        SliderMin,
        SliderMax,
        IconPath,
        LazyListItems,
        LazyListExtent,
        ImageSource,
        TextContent,
        Visible,
        BackgroundColor,
        TextColor,
        BorderColor,
        OutlineColor,
        OutlineWidth,
        ButtonNormalColor,
        BorderWidth,
        BorderRadius,
        TranslateX,
        TranslateY,
        ScaleX,
        ScaleY,
        RotateDeg,
        Width,
        Height,
        MinWidth,
        MaxWidth,
        MinHeight,
        MaxHeight,
        Left,
        Top,
        RowGap,
        ColumnGap,
        FontSize,
        Opacity,
        Origin,
        Translate,
        Scale,
        ProgressValue,
        SliderValue,
        SwitchOn,
        CheckboxChecked,
        RenderKey,
        Transform,
        ScrollOffset,
        Paragraph,
        Direction,
        Padding,
        TextPath,
    );
}

#[test]
fn image_mode_nine_slice_and_src_rect_properties_update_and_classify_visual_only() {
    use crate::render::command::{ImageMode, NineSlice};
    use crate::ui::widgets::Image;

    let mut world = World::new();
    let plain = world.spawn_empty();
    world.insert(plain, Widget::default());
    let nine = NineSlice::new_px(4, 5, 6, 7);
    let crop = Some(Rect::new(2, 3, 12, 14));

    // Entities without an Image component stay Unchanged and do not mark dirty.
    assert_eq!(
        apply_to_world::<prop::ImageMode>(&mut world, plain, ImageMode::repeat()),
        PropertyChange::Unchanged
    );
    assert_eq!(
        apply_to_world::<prop::ImageNineSlice>(&mut world, plain, nine),
        PropertyChange::Unchanged
    );
    assert_eq!(
        apply_to_world::<prop::ImageSrcRect>(&mut world, plain, crop),
        PropertyChange::Unchanged
    );
    assert!(!world.has::<VisualDirty>(plain));

    let entity = world.spawn_empty();
    world.insert(entity, Widget::default());
    world.insert(entity, Image::new("key"));

    // prop::ImageMode
    assert_eq!(
        apply_to_world::<prop::ImageMode>(&mut world, entity, ImageMode::repeat()),
        PropertyChange::Visual
    );
    assert_eq!(
        world.get::<Image>(entity).unwrap().mode,
        ImageMode::repeat()
    );
    assert!(world.has::<VisualDirty>(entity));
    assert!(!world.has::<Dirty>(entity));
    world.remove::<VisualDirty>(entity);
    assert_eq!(
        apply_to_world::<prop::ImageMode>(&mut world, entity, ImageMode::repeat()),
        PropertyChange::Unchanged
    );
    assert!(!world.has::<VisualDirty>(entity));

    // prop::ImageNineSlice sets ImageMode::NineSlice and deduplicates identical slices.
    assert_eq!(
        apply_to_world::<prop::ImageNineSlice>(&mut world, entity, nine),
        PropertyChange::Visual
    );
    assert_eq!(
        world.get::<Image>(entity).unwrap().mode,
        ImageMode::NineSlice(nine)
    );
    assert!(world.has::<VisualDirty>(entity));
    assert!(!world.has::<Dirty>(entity));
    world.remove::<VisualDirty>(entity);
    assert_eq!(
        apply_to_world::<prop::ImageNineSlice>(&mut world, entity, nine),
        PropertyChange::Unchanged
    );
    assert!(!world.has::<VisualDirty>(entity));

    // prop::ImageSrcRect mutates src_rect and stays visual-only.
    assert_eq!(
        apply_to_world::<prop::ImageSrcRect>(&mut world, entity, crop),
        PropertyChange::Visual
    );
    assert_eq!(world.get::<Image>(entity).unwrap().src_rect, crop);
    assert!(world.has::<VisualDirty>(entity));
    assert!(!world.has::<Dirty>(entity));
    world.remove::<VisualDirty>(entity);
    assert_eq!(
        apply_to_world::<prop::ImageSrcRect>(&mut world, entity, crop),
        PropertyChange::Unchanged
    );
    assert!(!world.has::<VisualDirty>(entity));
}

#[test]
fn responsive_style_and_new_layout_properties_allocate_nothing_at_steady_state() {
    use crate::ui::layout::{
        AlignItems, FlexDirection, FlexWrap, JustifyContent, Padding, Position,
    };
    use crate::ui::{Style, StylePreset};

    const WIDE: StylePreset = crate::style! {
        direction: FlexDirection::Row,
        border_radius: 8,
        padding: (10, 4),
    };
    const COMPACT: StylePreset = crate::style! {
        direction: FlexDirection::Column,
    };

    let mut world = World::new();
    let entity = world.spawn_empty();
    world.insert(entity, Widget::default());
    world.insert(entity, Style::default());

    // Warm up component storages and dirty flags once.
    assert!(crate::ui::style::apply_responsive_style::<(), _>(
        &mut world, entity, WIDE, 0
    ));
    assert_eq!(
        apply_to_world::<prop::Frame>(&mut world, entity, (120, 40).into()),
        PropertyChange::Layout
    );
    assert_eq!(
        apply_to_world::<prop::Gap>(&mut world, entity, (6, 8).into()),
        PropertyChange::Layout
    );
    assert_eq!(
        apply_to_world::<prop::FlexWrap>(&mut world, entity, FlexWrap::Wrap),
        PropertyChange::Layout
    );
    assert_eq!(
        apply_to_world::<prop::JustifyContent>(&mut world, entity, JustifyContent::Center),
        PropertyChange::Layout
    );
    assert_eq!(
        apply_to_world::<prop::AlignItems>(&mut world, entity, AlignItems::Center),
        PropertyChange::Layout
    );
    assert_eq!(
        apply_to_world::<prop::Grow>(&mut world, entity, Fixed::from_int(2)),
        PropertyChange::Layout
    );
    assert_eq!(
        apply_to_world::<prop::Shrink>(&mut world, entity, Fixed::ONE),
        PropertyChange::Layout
    );
    assert_eq!(
        apply_to_world::<prop::Position>(&mut world, entity, Position::Absolute),
        PropertyChange::Layout
    );
    assert_eq!(
        apply_to_world::<prop::ClipChildren>(&mut world, entity, true),
        PropertyChange::Layout
    );
    assert_eq!(
        apply_to_world::<prop::Padding>(&mut world, entity, (8, 4).into()),
        PropertyChange::Layout
    );

    let styled = world.spawn_empty();
    world.insert(styled, Widget::default());
    world.insert(styled, Style::default());
    assert!(crate::ui::style::apply_responsive_style::<(), _>(
        &mut world, styled, WIDE, 0
    ));

    // Steady-state toggles must incur zero heap allocations.
    let allocs = tracked_allocations(|| {
        assert!(crate::ui::style::apply_responsive_style::<(), _>(
            &mut world, styled, COMPACT, 0
        ));
        assert!(!crate::ui::style::apply_responsive_style::<(), _>(
            &mut world, styled, COMPACT, 0
        ));
        assert!(crate::ui::style::apply_responsive_style::<(), _>(
            &mut world, styled, WIDE, 0
        ));
        assert_eq!(
            apply_to_world::<prop::Frame>(&mut world, entity, Dimension::px(80).into()),
            PropertyChange::Layout
        );
        assert_eq!(
            apply_to_world::<prop::Gap>(&mut world, entity, 4.into()),
            PropertyChange::Layout
        );
    });
    assert_eq!(
        allocs, 0,
        "steady-state responsive style and layout prop writes must not allocate"
    );
    let style = world.get::<Style>(entity).unwrap();
    assert_eq!(style.layout.width, Dimension::px(80));
    assert_eq!(style.layout.height, Dimension::px(80));
    assert_eq!(style.layout.row_gap, Dimension::px(4));
    assert_eq!(style.layout.column_gap, Dimension::px(4));
    assert_eq!(style.layout.padding, Padding::hv_px(8, 4));
    let styled_style = world.get::<Style>(styled).unwrap();
    assert_eq!(styled_style.layout.padding, Padding::hv_px(10, 4));
    assert_eq!(styled_style.border_radius, Fixed::from_int(8));
}
