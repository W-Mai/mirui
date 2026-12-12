//! The built-in widgets as dynamic modules see them.
//!
//! Each unit type describes one built-in widget: the spawn function builds
//! the same entity the native widget constructor does, and every prop is
//! applied through its `Property` marker, so dynamic writes and bindings
//! invalidate, snap and transition exactly as native ones. [`CommonProps`]
//! lists the props every widget accepts.

use mirui_schema::widget::{WidgetId, widget_by_id};

use crate::ecs::{Entity, World};
use crate::ui::HitTarget;
use crate::ui::property::prop;

/// Builds a built-in widget entity under `parent` from its schema entry:
/// default direction, viewport greed, clipping and scroll container, then
/// the widget's own components.
fn spawn(
    world: &mut World,
    parent: Entity,
    id: WidgetId,
    init: impl FnOnce(&mut World, Entity),
) -> Entity {
    use crate::types::{Dimension, Fixed};
    use crate::ui::layout::FlexDirection;
    use crate::ui::{Children, Parent, Style, Widget};
    use mirui_schema::widget::DefaultDirection;

    let desc = widget_by_id(id);
    let entity = world.spawn_empty();
    world.insert(entity, Widget);
    world.insert(entity, Children(alloc::vec::Vec::new()));
    let mut style = Style::default();
    if let Some(desc) = desc {
        style.layout.direction = match desc.default_direction {
            DefaultDirection::Row => FlexDirection::Row,
            DefaultDirection::Column => FlexDirection::Column,
            DefaultDirection::Stack => FlexDirection::Stack,
        };
        if desc.greedy_viewport {
            style.layout.grow = Fixed::ONE;
            style.layout.min_width = Dimension::ZERO;
            style.layout.min_height = Dimension::ZERO;
        }
        style.clip_children = desc.clips_children;
    }
    world.insert(entity, style);
    if desc.is_some_and(|d| d.scroll_container) {
        crate::ui::construction::init_scroll_container(world, entity);
    }
    init(world, entity);
    world.insert(entity, Parent(parent));
    if let Some(children) = world.get_mut::<Children>(parent) {
        children.0.push(entity);
    } else {
        world.insert(parent, Children(alloc::vec![entity]));
    }
    crate::ui::sibling_order::rank_attached_child(world, parent, entity);
    crate::ui::attach_handlers_for(world, entity);
    entity
}

/// The built-in `View` widget.
#[mirui::native(widget(spawn = spawn_view, direction = "row", children = "many"))]
#[derive(Clone, Copy, Debug)]
pub struct View;

/// Spawns a `View` under `parent`.
pub fn spawn_view(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::View, |_, _| {})
}

/// The built-in `Row` widget.
#[mirui::native(widget(spawn = spawn_row, direction = "row", children = "many"))]
#[derive(Clone, Copy, Debug)]
pub struct Row;

/// Spawns a `Row` under `parent`.
pub fn spawn_row(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Row, |_, _| {})
}

/// The built-in `Column` widget.
#[mirui::native(widget(spawn = spawn_column, direction = "column", children = "many"))]
#[derive(Clone, Copy, Debug)]
pub struct Column;

/// Spawns a `Column` under `parent`.
pub fn spawn_column(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Column, |_, _| {})
}

/// The built-in `Scroll` widget.
#[mirui::native(widget(spawn = spawn_scroll, direction = "column", children = "many", greedy))]
#[derive(Clone, Copy, Debug)]
pub struct Scroll;

/// Spawns a `Scroll` under `parent`.
pub fn spawn_scroll(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Scroll, |_, _| {})
}

/// The built-in `Stack` widget.
#[mirui::native(widget(spawn = spawn_stack, direction = "stack", children = "many"))]
#[derive(Clone, Copy, Debug)]
pub struct Stack;

/// Spawns a `Stack` under `parent`.
pub fn spawn_stack(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Stack, |_, _| {})
}

/// The built-in `Spacer` widget.
#[mirui::native(widget(spawn = spawn_spacer, direction = "row", children = "many", greedy))]
#[derive(Clone, Copy, Debug)]
pub struct Spacer;

/// Spawns a `Spacer` under `parent`.
pub fn spawn_spacer(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Spacer, |_, _| {})
}

/// The built-in `Text` widget.
#[mirui::native(widget(spawn = spawn_text, direction = "row", children = "many", primary = "text", props(path = prop::TextPath, paragraph = prop::Paragraph), responsive(paragraph)))]
#[derive(Clone, Copy, Debug)]
pub struct Text;

/// Spawns a `Text` under `parent`.
pub fn spawn_text(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Text, |world, e| {
        crate::ui::view::insert_component(world, e, crate::ui::widgets::Text::new(""));
    })
}

/// The built-in `Button` widget.
#[mirui::native(widget(spawn = spawn_button, direction = "row", children = "many", primary = "text", props(paragraph = prop::Paragraph, normal_color = prop::ButtonNormalColor), responsive(paragraph, normal_color)))]
#[derive(Clone, Copy, Debug)]
pub struct Button;

/// Spawns a `Button` under `parent`.
pub fn spawn_button(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Button, |world, e| {
        world.insert(e, HitTarget);
        crate::ui::view::insert_component(world, e, crate::ui::widgets::Button::default());
    })
}

/// The built-in `Image` widget.
#[mirui::native(widget(spawn = spawn_image, direction = "row", children = "many", primary = "src", props(src = prop::ImageSource, composite = prop::ImageCompositeMode)))]
#[derive(Clone, Copy, Debug)]
pub struct Image;

/// Spawns a `Image` under `parent`.
pub fn spawn_image(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Image, |world, e| {
        crate::ui::view::insert_component(world, e, crate::ui::widgets::Image::default());
    })
}

/// The built-in `Icon` widget.
#[mirui::native(widget(spawn = spawn_icon, direction = "row", children = "many", props(path = prop::IconPath)))]
#[derive(Clone, Copy, Debug)]
pub struct Icon;

/// Spawns a `Icon` under `parent`.
pub fn spawn_icon(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Icon, |world, e| {
        crate::ui::view::insert_component(world, e, crate::ui::widgets::Icon::default());
    })
}

/// The built-in `ProgressBar` widget.
#[mirui::native(widget(spawn = spawn_progress_bar, direction = "row", children = "many", props(value = prop::ProgressValue, track_color = prop::ProgressTrackColor, fill_color = prop::ProgressFillColor), events(ProgressBarValueChanged)))]
#[derive(Clone, Copy, Debug)]
pub struct ProgressBar;

/// Spawns a `ProgressBar` under `parent`.
pub fn spawn_progress_bar(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::ProgressBar, |world, e| {
        crate::ui::view::insert_component(world, e, crate::ui::widgets::ProgressBar::default());
    })
}

/// The built-in `Slider` widget.
#[mirui::native(widget(spawn = spawn_slider, direction = "row", children = "many", props(value = prop::SliderValue, min = prop::SliderMin, max = prop::SliderMax, track_color = prop::SliderTrackColor, fill_color = prop::SliderFillColor, thumb_color = prop::SliderThumbColor), apply_first(min, max), events(SliderValueChanged, SliderDragStarted, SliderDragEnded, SliderDragCancelled)))]
#[derive(Clone, Copy, Debug)]
pub struct Slider;

/// Spawns a `Slider` under `parent`.
pub fn spawn_slider(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Slider, |world, e| {
        world.insert(e, HitTarget);
        crate::ui::view::insert_component(world, e, crate::ui::widgets::Slider::default());
    })
}

/// The built-in `Switch` widget.
#[mirui::native(widget(spawn = spawn_switch, direction = "row", children = "many", props(on = prop::SwitchOn, off_color = prop::SwitchOffColor, on_color = prop::SwitchOnColor), events(SwitchToggled)))]
#[derive(Clone, Copy, Debug)]
pub struct Switch;

/// Spawns a `Switch` under `parent`.
pub fn spawn_switch(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Switch, |world, e| {
        world.insert(e, HitTarget);
        crate::ui::view::insert_component(world, e, crate::ui::widgets::Switch::default());
    })
}

/// The built-in `Checkbox` widget.
#[mirui::native(widget(spawn = spawn_checkbox, direction = "row", children = "many", props(checked = prop::CheckboxChecked, unchecked_color = prop::CheckboxUncheckedColor, checked_color = prop::CheckboxCheckedColor), events(CheckboxToggled)))]
#[derive(Clone, Copy, Debug)]
pub struct Checkbox;

/// Spawns a `Checkbox` under `parent`.
pub fn spawn_checkbox(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Checkbox, |world, e| {
        world.insert(e, HitTarget);
        crate::ui::view::insert_component(world, e, crate::ui::widgets::Checkbox::default());
    })
}

/// The built-in `TextInput` widget.
#[mirui::native(widget(spawn = spawn_text_input, direction = "row", children = "many", events(TextEditingChanged, TextEditingSelectionChanged, TextEditingSubmitted)))]
#[derive(Clone, Copy, Debug)]
pub struct TextInput;

/// Spawns a `TextInput` under `parent`.
pub fn spawn_text_input(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::TextInput, |world, e| {
        world.insert(e, HitTarget);
        crate::ui::view::insert_component(world, e, crate::ui::widgets::TextInput::new());
        crate::ui::view::insert_component(world, e, crate::ui::widgets::TextEditing::default());
    })
}

/// The built-in `LazyList` widget.
#[mirui::native(widget(spawn = spawn_lazy_list, direction = "row", children = "many", greedy, props(items = prop::LazyListItems, item_extent = prop::LazyListExtent), events(CreateCell)))]
#[derive(Clone, Copy, Debug)]
pub struct LazyList;

/// Spawns a `LazyList` under `parent`.
pub fn spawn_lazy_list(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::LazyList, |world, e| {
        crate::ui::view::insert_component(world, e, crate::ui::widgets::LazyList::default());
    })
}

/// The built-in `PageView` widget.
#[mirui::native(widget(spawn = spawn_page_view, direction = "row", children = "many", greedy))]
#[derive(Clone, Copy, Debug)]
pub struct PageView;

/// Spawns a `PageView` under `parent`.
pub fn spawn_page_view(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::PageView, |world, e| {
        crate::ui::widgets::insert_page_view::<crate::api::DynValue<0>>(world, e);
    })
}

/// The built-in `NavigationStack` widget.
#[mirui::native(widget(spawn = spawn_navigation_stack, direction = "row", children = "many", greedy))]
#[derive(Clone, Copy, Debug)]
pub struct NavigationStack;

/// Spawns a `NavigationStack` under `parent`.
pub fn spawn_navigation_stack(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::NavigationStack, |world, e| {
        crate::ui::widgets::insert_navigation_stack::<crate::api::DynValue<0>>(world, e);
    })
}

/// The built-in `MirrorOf` widget.
#[mirui::native(widget(spawn = spawn_mirror_of, direction = "row", children = "many", primary = "source"))]
#[derive(Clone, Copy, Debug)]
pub struct MirrorOf;

/// Spawns a `MirrorOf` under `parent`.
pub fn spawn_mirror_of(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::MirrorOf, |world, e| {
        crate::ui::view::insert_component(
            world,
            e,
            crate::ui::widgets::MirrorOf::new(Entity {
                id: 0,
                generation: 0,
            }),
        );
    })
}

/// The built-in `TabBar` widget.
#[mirui::native(widget(spawn = spawn_tab_bar, direction = "row", children = "many", props(count = prop::TabBarCount, selected = prop::TabBarSelected, indicator_color = prop::TabBarIndicatorColor, indicator_height = prop::TabBarIndicatorHeight), apply_first(count), events(TabBarSelectionChanged)))]
#[derive(Clone, Copy, Debug)]
pub struct TabBar;

/// Spawns a `TabBar` under `parent`.
pub fn spawn_tab_bar(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::TabBar, |world, e| {
        crate::ui::view::insert_component(world, e, crate::ui::widgets::TabBar::default());
    })
}

/// The built-in `Canvas` widget.
#[mirui::native(widget(spawn = spawn_canvas, direction = "row", children = "many"))]
#[derive(Clone, Copy, Debug)]
pub struct Canvas;

/// Spawns a `Canvas` under `parent`.
pub fn spawn_canvas(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Canvas, |world, e| {
        crate::ui::view::insert_component(world, e, crate::ui::widgets::Canvas::new());
    })
}

/// Props every widget accepts. `padding` is a style field set once, so
/// it takes no reactive binding.
#[mirui::native(common_props(props(text = prop::TextContent, visible = prop::Visible, render_key = prop::RenderKey, transform = prop::Transform, scroll_offset = prop::ScrollOffset, bg_color = prop::BackgroundColor, border_color = prop::BorderColor, border_width = prop::BorderWidth, text_color = prop::TextColor, font_size = prop::FontSize, direction = prop::Direction, padding = prop::Padding, row_gap = prop::RowGap, column_gap = prop::ColumnGap, width = prop::Width, min_width = prop::MinWidth, max_width = prop::MaxWidth, height = prop::Height, min_height = prop::MinHeight, max_height = prop::MaxHeight, left = prop::Left, top = prop::Top, border_radius = prop::BorderRadius, translate_x = prop::TranslateX, translate_y = prop::TranslateY, scale_x = prop::ScaleX, scale_y = prop::ScaleY, rotate_deg = prop::RotateDeg, opacity = prop::Opacity, origin = prop::Origin, translate = prop::Translate, scale = prop::Scale, class = prop::Class), responsive(visible, bg_color, text_color, font_size, direction, padding, row_gap, column_gap, width, min_width, max_width, height, min_height, max_height, left, top, border_radius), static_props(padding)))]
#[derive(Clone, Copy, Debug)]
pub struct CommonProps;
