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
mirui_macros::builtin_widgets!();

/// Create from the same schema entry and mount steps as a composed node.
fn spawn(
    world: &mut World,
    parent: Entity,
    id: WidgetId,
    init: impl FnOnce(&mut World, Entity),
) -> Entity {
    let desc = widget_by_id(id).expect("built-in widget declaration");
    let entity = crate::ui::construction::spawn_widget(world);
    if desc.scroll_container {
        crate::ui::construction::init_scroll_container(world, entity);
    }
    if desc.is_grid_container() {
        crate::ui::construction::init_grid_container(world, entity);
    }
    init(world, entity);
    crate::ui::defaults::initialize(world, entity, desc.default_style, 0, 0, false);
    crate::ui::construction::finish_widget_static(world, parent, entity);
    entity
}

/// Spawns a `View` under `parent`.
pub fn spawn_view(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::View, |_, _| {})
}

/// Spawns a `Row` under `parent`.
pub fn spawn_row(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Row, |_, _| {})
}

/// Spawns a `Column` under `parent`.
pub fn spawn_column(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Column, |_, _| {})
}

/// Spawns a `Scroll` under `parent`.
pub fn spawn_scroll(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Scroll, |_, _| {})
}

/// Spawns a `Stack` under `parent`.
pub fn spawn_stack(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Stack, |_, _| {})
}

/// Spawns a `Spacer` under `parent`.
pub fn spawn_spacer(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Spacer, |_, _| {})
}

/// Spawns a `Grid` under `parent`.
pub fn spawn_grid(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Grid, |_, _| {})
}

/// Spawns a `Text` under `parent`.
pub fn spawn_text(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Text, |world, e| {
        crate::ui::view::attach_component(world, e, crate::ui::widgets::Text::new(""));
    })
}

/// Spawns a `Button` under `parent`.
pub fn spawn_button(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Button, |world, e| {
        world.insert(e, HitTarget);
        crate::ui::view::attach_component(world, e, crate::ui::widgets::Button::default());
    })
}

/// Spawns a `Image` under `parent`.
pub fn spawn_image(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Image, |world, e| {
        crate::ui::view::attach_component(world, e, crate::ui::widgets::Image::default());
    })
}

/// Spawns a `Icon` under `parent`.
pub fn spawn_icon(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Icon, |world, e| {
        crate::ui::view::attach_component(world, e, crate::ui::widgets::Icon::default());
    })
}

/// Spawns a `ProgressBar` under `parent`.
pub fn spawn_progress_bar(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::ProgressBar, |world, e| {
        crate::ui::view::attach_component(world, e, crate::ui::widgets::ProgressBar::default());
    })
}

/// Spawns a `Slider` under `parent`.
pub fn spawn_slider(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Slider, |world, e| {
        world.insert(e, HitTarget);
        crate::ui::view::attach_component(world, e, crate::ui::widgets::Slider::default());
    })
}

/// Spawns a `Switch` under `parent`.
pub fn spawn_switch(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Switch, |world, e| {
        world.insert(e, HitTarget);
        crate::ui::view::attach_component(world, e, crate::ui::widgets::Switch::default());
    })
}

/// Spawns a `Checkbox` under `parent`.
pub fn spawn_checkbox(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Checkbox, |world, e| {
        world.insert(e, HitTarget);
        crate::ui::view::attach_component(world, e, crate::ui::widgets::Checkbox::default());
    })
}

/// Spawns a `TextInput` under `parent`.
pub fn spawn_text_input(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::TextInput, |world, e| {
        world.insert(e, HitTarget);
        crate::ui::view::attach_component(world, e, crate::ui::widgets::TextInput::new());
    })
}

/// Spawns a `LazyList` under `parent`.
pub fn spawn_lazy_list(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::LazyList, |world, e| {
        crate::ui::view::attach_component(world, e, crate::ui::widgets::LazyList::default());
    })
}

/// Spawns a `PageView` under `parent`.
pub fn spawn_page_view(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::PageView, |world, e| {
        crate::ui::widgets::insert_page_view::<crate::api::DynValue<0>>(world, e);
    })
}

/// Spawns a `NavigationStack` under `parent`.
pub fn spawn_navigation_stack(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::NavigationStack, |world, e| {
        crate::ui::widgets::insert_navigation_stack::<crate::api::DynValue<0>>(world, e);
    })
}

/// Spawns a `TabBar` under `parent`.
pub fn spawn_tab_bar(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::TabBar, |world, e| {
        crate::ui::view::attach_component(world, e, crate::ui::widgets::TabBar::default());
    })
}

/// Spawns a `Canvas` under `parent`.
pub fn spawn_canvas(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Canvas, |world, e| {
        crate::ui::view::attach_component(world, e, crate::ui::widgets::Canvas::new());
    })
}

/// Spawns a `Divider` under `parent`.
pub fn spawn_divider(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Divider, |world, e| {
        crate::ui::view::attach_component(world, e, crate::ui::widgets::Divider::default());
    })
}

/// Spawns a `Spinner` under `parent`.
pub fn spawn_spinner(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Spinner, |world, e| {
        crate::ui::view::attach_component(world, e, crate::ui::widgets::Spinner::default());
    })
}

/// Spawns a `SplitPane` under `parent`.
pub fn spawn_split_pane(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::SplitPane, |world, e| {
        crate::ui::view::attach_component(world, e, crate::ui::widgets::SplitPane::default());
    })
}

/// Spawns a `Table` under `parent`.
pub fn spawn_table(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::Table, |world, e| {
        crate::ui::view::attach_component(world, e, crate::ui::widgets::Table::default());
    })
}

/// Spawns a `HelpBar` under `parent`.
pub fn spawn_help_bar(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::HelpBar, |world, e| {
        crate::ui::view::attach_component(world, e, crate::ui::widgets::HelpBar::default());
    })
}

/// Spawns a `TreeGuides` under `parent`.
pub fn spawn_tree_guides(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::TreeGuides, |world, e| {
        crate::ui::view::attach_component(world, e, crate::ui::widgets::TreeGuides::default());
    })
}

/// Spawns a `CodeEditor` under `parent`.
pub fn spawn_code_editor(world: &mut World, parent: Entity) -> Entity {
    spawn(world, parent, WidgetId::CodeEditor, |world, e| {
        crate::ui::view::attach_component(world, e, crate::ui::widgets::CodeEditor::default());
    })
}
