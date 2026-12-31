pub(crate) mod constraints;

use crate::ecs::{Entity, World};

extern crate alloc;

pub trait IntoText {
    fn into_text(self) -> alloc::string::String;
}

impl<T: alloc::string::ToString> IntoText for T {
    fn into_text(self) -> alloc::string::String {
        self.to_string()
    }
}

pub trait Property: Sized + 'static {
    type Value;

    /// Scheduling role for reactive bindings targeting this property.
    #[doc(hidden)]
    const EFFECT_ROLE: crate::core::reactive::BindingRole =
        crate::core::reactive::BindingRole::Display;

    /// Applies the value and classifies the invalidation it requires.
    fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange;

    #[doc(hidden)]
    fn apply_once(world: &mut World, entity: Entity, value: Self::Value) {
        Self::apply_binding(world, entity, value, true);
    }

    #[doc(hidden)]
    fn apply_binding(world: &mut World, entity: Entity, value: Self::Value, _initial: bool) {
        apply_to_world::<Self>(world, entity, value);
    }
}

#[mirui::native]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PropertyChange {
    Unchanged,
    Visual,
    /// Moves the subtree's painted output without changing its local content.
    Transform,
    Layout,
}

impl PropertyChange {
    #[doc(hidden)]
    pub const fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Layout, _) | (_, Self::Layout) => Self::Layout,
            (Self::Transform, _) | (_, Self::Transform) => Self::Transform,
            (Self::Visual, _) | (_, Self::Visual) => Self::Visual,
            _ => Self::Unchanged,
        }
    }

    pub const fn changed(self) -> bool {
        !matches!(self, Self::Unchanged)
    }
}

pub struct WidgetMut<'w> {
    world: &'w mut World,
    entity: Entity,
}

impl<'w> WidgetMut<'w> {
    pub(crate) const fn new(world: &'w mut World, entity: Entity) -> Self {
        Self { world, entity }
    }

    pub const fn id(&self) -> Entity {
        self.entity
    }

    pub fn set<P: Property>(&mut self, value: P::Value) -> &mut Self {
        apply_to_world::<P>(self.world, self.entity, value);
        self
    }

    pub fn text_path(&mut self, value: impl Into<crate::text::TextPath>) -> &mut Self {
        self.set::<prop::TextPath>(value.into())
    }
}

impl World {
    pub fn widget_mut(&mut self, entity: Entity) -> Option<WidgetMut<'_>> {
        (self.is_alive(entity) && self.has::<crate::ui::Widget>(entity))
            .then(|| WidgetMut::new(self, entity))
    }
}

impl crate::ecs::commands::DeferredCommands<'_> {
    #[doc(hidden)]
    pub fn set<P>(&mut self, entity: Entity, value: P::Value)
    where
        P: Property,
        P::Value: 'static,
    {
        self.apply_mutating(entity, value, apply_deferred::<P>);
    }
}

impl crate::ecs::CommandCapacity {
    /// Reserve typed property updates, including their deferred apply function.
    pub const fn set<P>(self, count: usize) -> Self
    where
        P: Property,
        P::Value: 'static,
    {
        self.entity_value::<P::Value>(count)
    }
}

fn apply_deferred<P: Property>(
    world: &mut World,
    entity: Entity,
    value: P::Value,
) -> Result<(), crate::ecs::commands::CommandError> {
    apply_to_world::<P>(world, entity, value);
    Ok(())
}

#[doc(hidden)]
pub fn apply<P: Property>(entity: Entity, value: P::Value) {
    crate::core::reactive::with_world(|world| {
        if world.is_alive(entity) && world.has::<crate::ui::Widget>(entity) {
            apply_to_world::<P>(world, entity, value);
        }
    });
}

#[doc(hidden)]
pub fn apply_binding<P: Property>(
    entity: Entity,
    value: P::Value,
    mounted: &core::cell::Cell<bool>,
    once: bool,
) {
    crate::core::reactive::with_world(|world| {
        if world.is_alive(entity) && world.has::<crate::ui::Widget>(entity) {
            if once {
                P::apply_once(world, entity, value);
            } else {
                P::apply_binding(world, entity, value, !mounted.replace(true));
            }
        }
    });
}

#[doc(hidden)]
pub fn apply_bounded_text<const N: usize>(entity: Entity, value: core::fmt::Arguments<'_>) {
    // Format first: a `Display` impl may itself reach the World (`tr!`, `t!`).
    let formatted = crate::ui::widgets::text::BoundedTextBuffer::<N>::format(value);
    let formatted = formatted
        .as_ref()
        .map(|buffer| (buffer.as_str(), buffer.required))
        .map_err(|error| *error);
    crate::core::reactive::with_world(|world| commit_bounded_text(world, entity, N, formatted));
}

/// The bounded text update of `ui!`: [`apply_bounded_text`] for text the
/// module formatted itself. `value` is committed into the preallocated
/// storage of the `Text` of `entity`, declared with `capacity` bytes; text
/// over the capacity keeps the previous text, with a warning.
#[doc(hidden)]
#[mirui::native(path = "ui::property")]
pub fn set_bounded_text(world: &mut World, entity: Entity, capacity: u32, value: &str) {
    commit_bounded_text(world, entity, capacity as usize, Ok((value, value.len())));
}

fn commit_bounded_text(
    world: &mut World,
    entity: Entity,
    capacity: usize,
    formatted: Result<(&str, usize), core::fmt::Error>,
) {
    if !world.is_alive(entity) || !world.has::<crate::ui::Widget>(entity) {
        return;
    }
    let Some(text) = world.get_mut::<crate::ui::widgets::Text>(entity) else {
        return;
    };
    match text.try_set_bounded_str(capacity, formatted) {
        Ok(true) => invalidate_for_change(world, entity, PropertyChange::Layout),
        Ok(false) => {}
        Err(_) => crate::warn!(
            "text of {:?} exceeds its capacity of {} bytes; the previous text stays",
            entity,
            capacity
        ),
    }
}

/// Apply a borrowed text slice directly to an entity's `Text` component without
/// allocating when writing into bounded storage: the text update of a `ui!`
/// text binding. A text editor's text is set instead; an entity with
/// neither gets a `Text` (a button's label).
#[mirui::native(
    path = "ui::property",
    no_panic = "World::insert skips a dead entity, and the entity was checked alive"
)]
pub fn apply_text_str(world: &mut World, entity: Entity, value: &str) -> PropertyChange {
    if !world.is_alive(entity) || !world.has::<crate::ui::Widget>(entity) {
        return PropertyChange::Unchanged;
    }
    if let Some(text) = world.get_mut::<crate::ui::widgets::Text>(entity) {
        let change = match text.try_set_str(value) {
            Ok(true) => PropertyChange::Layout,
            Ok(false) => PropertyChange::Unchanged,
            Err(error) => {
                crate::warn!("text update of {:?} rejected: {}", entity, error);
                PropertyChange::Unchanged
            }
        };
        invalidate_for_change(world, entity, change);
        return change;
    }
    if let Some(editing) = world.get_mut::<crate::ui::widgets::text_editing::TextEditing>(entity) {
        let unchanged = editing.read(|cur| cur == value);
        if unchanged {
            return PropertyChange::Unchanged;
        }
        let change = match editing.set_text(value) {
            Ok(()) => PropertyChange::Layout,
            Err(error) => {
                crate::warn!("text editor update of {:?} rejected: {:?}", entity, error);
                PropertyChange::Unchanged
            }
        };
        invalidate_for_change(world, entity, change);
        return change;
    }
    let content = alloc::string::String::from(value);
    let text = if world.has::<crate::ui::widgets::Button>(entity) {
        crate::ui::widgets::Text::label(content)
    } else {
        crate::ui::widgets::Text::from(content)
    };
    crate::ui::view::insert_component(world, entity, text);
    invalidate_for_change(world, entity, PropertyChange::Layout);
    PropertyChange::Layout
}

/// Format into a caller-provided scratch buffer before borrowing the World, then
/// commit directly into a bounded `Text` component without heap allocation.
pub fn apply_bounded_text_into(
    entity: Entity,
    scratch: &mut [u8],
    value: core::fmt::Arguments<'_>,
) {
    let formatted = crate::ui::widgets::text::BoundedSliceWriter::format(scratch, value);
    crate::core::reactive::with_world(|world| {
        if !world.is_alive(entity) || !world.has::<crate::ui::Widget>(entity) {
            return;
        }
        let Some(text) = world.get_mut::<crate::ui::widgets::Text>(entity) else {
            return;
        };
        match text.try_set_bounded_slice(formatted) {
            Ok(true) => invalidate_for_change(world, entity, PropertyChange::Layout),
            Ok(false) => {}
            Err(error) => crate::warn!("bounded text update of {:?} rejected: {}", entity, error),
        }
    });
}

#[doc(hidden)]
pub fn apply_to_world<P: Property>(
    world: &mut World,
    entity: Entity,
    value: P::Value,
) -> PropertyChange {
    let fields = super::style::StyleField::property::<P>();
    super::defaults::claim_fields(world, entity, fields);
    let change = P::apply(world, entity, value);
    if fields & super::style::StyleField::height.bit() != 0 {
        super::style::binding::refresh_button(world, entity, false);
    }
    invalidate_for_change(world, entity, change);
    change
}

#[doc(hidden)]
pub fn invalidate_for_change(world: &mut World, entity: Entity, change: PropertyChange) {
    match change {
        PropertyChange::Unchanged => {}
        PropertyChange::Visual => world.invalidate_visual(entity),
        PropertyChange::Transform => world.invalidate_transform(entity),
        PropertyChange::Layout => {
            if world.has::<crate::ui::Hidden>(entity) {
                if let Some(parent) = world
                    .get::<crate::ui::Parent>(entity)
                    .map(|parent| parent.0)
                {
                    world.invalidate(parent);
                }
            } else {
                world.invalidate(entity);
            }
        }
    }
}

pub mod prop {
    use super::{Property, PropertyChange};
    use crate::ecs::{Entity, World};

    pub struct TextPath;
    pub struct TextContent;
    pub struct TextSpans;
    pub struct ImageSource;
    pub struct Visible;
    pub struct BackgroundColor;
    pub struct TextColor;
    pub struct BorderColor;
    pub struct BorderWidth;
    pub struct BorderRadius;
    pub struct OutlineColor;
    pub struct OutlineWidth;
    pub struct TranslateX;
    pub struct TranslateY;
    pub struct ScaleX;
    pub struct ScaleY;
    pub struct RotateDeg;
    pub struct Opacity;
    pub struct Origin;
    pub struct Translate;
    pub struct Scale;
    pub struct ButtonNormalColor;
    pub struct RenderKey;
    pub struct Transform;
    /// Assigns an existing scroll offset without changing layout or clamping elastic positions.
    pub struct ScrollOffset;
    pub struct FontSize;
    /// Replace the ordered names on a widget with a declared class list.
    pub struct Class;

    impl Property for Class {
        type Value = crate::ui::ClassList;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            crate::ui::style::set_or_replace_classes(world, entity, value);
            // Reconciliation publishes the actual layout and paint changes.
            PropertyChange::Unchanged
        }
    }

    pub struct Paragraph;
    pub struct Direction;
    pub struct FlexWrap;
    pub struct JustifyContent;
    pub struct AlignItems;
    pub struct Grow;
    pub struct Shrink;
    pub struct Position;
    pub struct ClipChildren;
    pub struct Gap;
    pub struct Frame;
    pub struct Width;
    pub struct MinWidth;
    pub struct MaxWidth;
    pub struct Height;
    pub struct MinHeight;
    pub struct MaxHeight;
    pub struct Padding;
    pub struct ProgressValue;
    pub struct ProgressTrackColor;
    pub struct ProgressFillColor;
    pub struct SliderValue;
    pub struct LazyListItems;
    pub struct LazyListExtent;

    pub struct TabBarCount;
    pub struct TabBarSelected;
    pub struct TabBarIndicatorColor;
    pub struct TabBarIndicatorHeight;
    pub struct SliderMin;
    pub struct SliderMax;
    pub struct SliderTrackColor;
    pub struct SliderFillColor;
    pub struct SliderThumbColor;
    pub struct CheckboxUncheckedColor;
    pub struct CheckboxCheckedColor;
    pub struct SwitchOffColor;
    pub struct SwitchOnColor;
    pub struct IconColor;
    pub struct IconPath;
    pub struct ImageCompositeMode;
    pub struct ImageMode;
    pub struct ImageNineSlice;
    pub struct ImageSrcRect;
    pub struct ScrollbarVisibility;

    macro_rules! component_field_property {
        ($name:ident, $comp:ident, $field:ident, $ty:ty) => {
            impl Property for $name {
                type Value = $ty;

                fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
                    use crate::ui::widgets::$comp;
                    if world
                        .get::<$comp>(entity)
                        .is_none_or(|component| component.$field == value)
                    {
                        return PropertyChange::Unchanged;
                    }
                    let Some(component) = world.get_mut::<$comp>(entity) else {
                        return PropertyChange::Unchanged;
                    };
                    component.$field = value;
                    PropertyChange::Visual
                }
            }
        };
    }

    component_field_property!(TabBarIndicatorColor, TabBar, indicator_color, ThemedColor);
    component_field_property!(TabBarIndicatorHeight, TabBar, indicator_height, Fixed);
    component_field_property!(ProgressTrackColor, ProgressBar, track_color, ThemedColor);
    component_field_property!(ProgressFillColor, ProgressBar, fill_color, ThemedColor);
    component_field_property!(SliderTrackColor, Slider, track_color, ThemedColor);
    component_field_property!(SliderFillColor, Slider, fill_color, ThemedColor);
    component_field_property!(SliderThumbColor, Slider, thumb_color, ThemedColor);
    component_field_property!(
        CheckboxUncheckedColor,
        Checkbox,
        unchecked_color,
        ThemedColor
    );
    component_field_property!(CheckboxCheckedColor, Checkbox, checked_color, ThemedColor);
    component_field_property!(SwitchOffColor, Switch, off_color, ThemedColor);
    component_field_property!(SwitchOnColor, Switch, on_color, ThemedColor);
    component_field_property!(IconColor, Icon, color, ThemedColor);
    component_field_property!(
        ImageCompositeMode,
        Image,
        composite,
        crate::render::command::CompositeMode
    );
    component_field_property!(ImageMode, Image, mode, crate::render::command::ImageMode);

    impl Property for ImageNineSlice {
        type Value = crate::render::command::NineSlice;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            use crate::render::command::ImageMode as RenderImageMode;
            use crate::ui::widgets::Image;

            let next = RenderImageMode::NineSlice(value);
            if world
                .get::<Image>(entity)
                .is_none_or(|component| component.mode == next)
            {
                return PropertyChange::Unchanged;
            }
            let Some(component) = world.get_mut::<Image>(entity) else {
                return PropertyChange::Unchanged;
            };
            component.mode = next;
            PropertyChange::Visual
        }
    }

    component_field_property!(ImageSrcRect, Image, src_rect, Option<crate::types::Rect>);

    impl Property for ScrollbarVisibility {
        type Value = crate::ui::widgets::ScrollbarVisibility;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            use crate::ui::widgets::Scrollbar;
            if world
                .get::<Scrollbar>(entity)
                .is_none_or(|bar| bar.visibility == value)
            {
                return PropertyChange::Unchanged;
            }
            let Some(bar) = world.get_mut::<Scrollbar>(entity) else {
                return PropertyChange::Unchanged;
            };
            bar.visibility = value;
            PropertyChange::Layout
        }
    }

    // Use the component's generated field for every entry point, including
    // typed commands and VM calls through the built-in property markers.
    macro_rules! constrained_property {
        ($name:ident, $ty:ty, $component:ident, $field:ident $(, role = $role:ident)? $(, after = $after:path)?) => {
            impl Property for $name {
                type Value = $ty;
                $(const EFFECT_ROLE: crate::core::reactive::BindingRole = crate::core::reactive::BindingRole::$role;)?
                fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
                    let Some(component) = world.get::<crate::ui::widgets::$component>(entity)
                    else {
                        return PropertyChange::Unchanged;
                    };
                    let change = component.$field().set(world, entity, value);
                    $(if change.changed() { $after(world, entity, false); })?
                    change
                }
                fn apply_once(world: &mut World, entity: Entity, value: Self::Value) {
                    Self::stage(world,entity,value,false);
                }
                fn apply_binding(
                    world: &mut World,
                    entity: Entity,
                    value: Self::Value,
                    _initial: bool,
                ) {
                    Self::stage(world,entity,value,true);
                }
            }
            impl $name {
                fn stage(world: &mut World, entity: Entity, value: $ty, bound: bool) {
                    if let Some(component) = world.get::<crate::ui::widgets::$component>(entity) {
                        component.$field().stage_with(world, entity, value, bound, |world,entity| {
                            let _change = super::constraints::commit::<crate::ui::widgets::$component>(world,entity);
                            $(if _change.changed() { $after(world, entity, true); })?
                        });
                    }
                }
            }
        };
    }
    constrained_property!(
        TabBarCount,
        u8,
        TabBar,
        __mirui_property_count,
        role = Maintenance,
        after = crate::ui::widgets::tab_pages::selection_committed
    );
    constrained_property!(
        TabBarSelected,
        u8,
        TabBar,
        __mirui_property_selected,
        role = Maintenance,
        after = crate::ui::widgets::tab_pages::selection_committed
    );
    constrained_property!(SliderMin, Fixed, Slider, __mirui_property_min);
    constrained_property!(SliderMax, Fixed, Slider, __mirui_property_max);
    constrained_property!(SliderValue, Fixed, Slider, __mirui_property_value);

    impl Property for IconPath {
        type Value = crate::render::path::Path;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            if world
                .get::<crate::ui::widgets::Icon>(entity)
                .is_none_or(|icon| icon.path == value)
            {
                return PropertyChange::Unchanged;
            }
            let Some(icon) = world.get_mut::<crate::ui::widgets::Icon>(entity) else {
                return PropertyChange::Unchanged;
            };
            icon.path = value;
            PropertyChange::Visual
        }
    }

    impl Property for LazyListItems {
        type Value = crate::ui::widgets::ListItems;
        const EFFECT_ROLE: crate::core::reactive::BindingRole =
            crate::core::reactive::BindingRole::Maintenance;
        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            let Some(list) = world.get_mut::<crate::ui::widgets::LazyList>(entity) else {
                return PropertyChange::Unchanged;
            };
            if list.items == value {
                return PropertyChange::Unchanged;
            }
            list.items = value;
            PropertyChange::Layout
        }
    }

    impl Property for LazyListExtent {
        type Value = crate::types::Fixed;
        const EFFECT_ROLE: crate::core::reactive::BindingRole =
            crate::core::reactive::BindingRole::Maintenance;
        fn apply(world: &mut World, entity: Entity, value: crate::types::Fixed) -> PropertyChange {
            let Some(list) = world.get_mut::<crate::ui::widgets::LazyList>(entity) else {
                return PropertyChange::Unchanged;
            };
            if list.item_extent == value {
                return PropertyChange::Unchanged;
            }
            list.item_extent = value;
            PropertyChange::Layout
        }
    }
    pub struct SwitchOn;
    pub struct CheckboxChecked;
    pub struct RowGap;
    pub struct ColumnGap;
    pub struct Left;
    pub struct Right;
    pub struct Top;
    pub struct Bottom;
    pub struct AlignSelf;
    pub struct Inset;
    pub struct AspectRatio;
    pub struct GridColumns;
    pub struct GridRowHeight;
    pub struct ColSpan;

    impl Property for ImageSource {
        type Value = crate::ui::widgets::image::ImageSource;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            crate::ui::widgets::image::set_source(world, entity, value)
        }
    }

    impl Property for TextContent {
        type Value = alloc::string::String;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            let is_button = world.has::<crate::ui::widgets::Button>(entity);
            if let Some(text) = world.get_mut::<crate::ui::widgets::Text>(entity) {
                return match text.try_set_content(value) {
                    Ok(true) => PropertyChange::Layout,
                    Ok(false) | Err(_) => PropertyChange::Unchanged,
                };
            }
            if is_button {
                crate::ui::view::insert_component(
                    world,
                    entity,
                    crate::ui::widgets::Text::label(value),
                );
            } else {
                crate::ui::view::insert_component(
                    world,
                    entity,
                    crate::ui::widgets::Text::from(value),
                );
            }
            PropertyChange::Layout
        }
    }

    impl Property for Visible {
        type Value = bool;
        const EFFECT_ROLE: crate::core::reactive::BindingRole =
            crate::core::reactive::BindingRole::Maintenance;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            set_visible(world, entity, value, true)
        }

        fn apply_binding(world: &mut World, entity: Entity, value: Self::Value, initial: bool) {
            let change = set_visible(world, entity, value, initial);
            super::invalidate_for_change(world, entity, change);
        }
    }

    fn set_visible(
        world: &mut World,
        entity: Entity,
        value: bool,
        initial: bool,
    ) -> PropertyChange {
        use crate::anim::{
            ExitCompletion, begin_enter, begin_exit, finalize_exit, is_exiting, is_exiting_for,
        };
        use crate::input::event::{
            hit_test::invalidate_hit_test_geometry, retire_subtree_interaction,
        };
        use crate::ui::{Hidden, branch, retained, state};

        let was_exiting = is_exiting(world, entity);
        let currently_visible = !world.has::<Hidden>(entity);
        let reentering =
            value && was_exiting && is_exiting_for(world, entity, ExitCompletion::HideVisible);
        if !world.is_alive(entity)
            || (currently_visible == value && !reentering && (value || !was_exiting))
        {
            return PropertyChange::Unchanged;
        }
        if reentering {
            retained::wake_display(world, entity);
            begin_enter(world, entity);
            return PropertyChange::Unchanged;
        }
        if !value
            && !initial
            && !was_exiting
            && (begin_exit(world, entity, ExitCompletion::HideVisible) || !world.is_alive(entity))
        {
            return PropertyChange::Unchanged;
        }
        if !value && was_exiting {
            finalize_exit(world, entity);
            if !world.is_alive(entity) || world.has::<Hidden>(entity) {
                return PropertyChange::Unchanged;
            }
        }
        if let Some(snapshot) = world.resource_mut::<crate::ui::render_system::LayoutSnapshot>() {
            snapshot.invalidate();
        }
        if value {
            world.remove::<Hidden>(entity);
            invalidate_hit_test_geometry(world);
            world.mark_subtree_dirty(entity);
            if !initial && !was_exiting && !branch::is_hidden_in_tree(world, entity) {
                begin_enter(world, entity);
            }
        } else {
            world.invalidate_subtree_paint(entity);
            world.insert(entity, Hidden);
            invalidate_hit_test_geometry(world);
            PropertyAnimationPool::snap_subtree(world, entity);
            retire_subtree_interaction(world, entity);
            world.clear_subtree_dirty(entity);
            state::clear_hidden_interaction_states(world);
        }
        PropertyChange::Layout
    }

    use crate::anim::{AnimSlot, AnimValue, PropertyAnimationPool};

    macro_rules! slot_binding {
        ($slot:ident, $target:expr) => {
            fn apply_binding(world: &mut World, entity: Entity, value: Self::Value, initial: bool) {
                let target = ($target)(value);
                PropertyAnimationPool::reconcile_slot(
                    world,
                    entity,
                    AnimSlot::$slot,
                    target,
                    initial,
                );
                if matches!(AnimSlot::$slot, AnimSlot::Height) {
                    crate::ui::style::binding::refresh_button(world, entity, initial);
                }
            }
        };
    }

    macro_rules! slot_property {
        ($name:ident, $slot:ident, $ty:ty, $target:expr $(, role = $role:ident)?) => {
            impl Property for $name {
                type Value = $ty;
                $(const EFFECT_ROLE: crate::core::reactive::BindingRole = crate::core::reactive::BindingRole::$role;)?

                fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
                    let target = ($target)(value);
                    PropertyAnimationPool::snap_style_slot(world, entity, AnimSlot::$slot, target)
                }

                slot_binding!($slot, $target);
            }
        };
    }

    use crate::types::{Dimension, Fixed};
    use crate::ui::theme::ThemedColor;

    slot_property!(BackgroundColor, BgColor, ThemedColor, |v| AnimValue::Color(
        Some(v)
    ));
    slot_property!(TextColor, TextColor, ThemedColor, |v| AnimValue::Color(
        Some(v)
    ));
    slot_property!(BorderColor, BorderColor, ThemedColor, |v| AnimValue::Color(
        Some(v)
    ));
    slot_property!(OutlineColor, OutlineColor, ThemedColor, |v| {
        AnimValue::Color(Some(v))
    });
    slot_property!(ButtonNormalColor, ButtonNormalColor, ThemedColor, |v| {
        AnimValue::Color(Some(v))
    });
    slot_property!(BorderWidth, BorderWidth, Fixed, AnimValue::Fixed);
    slot_property!(OutlineWidth, OutlineWidth, Fixed, AnimValue::Fixed);
    slot_property!(BorderRadius, BorderRadius, Fixed, AnimValue::Fixed);
    slot_property!(TranslateX, TranslateX, Fixed, AnimValue::Fixed);
    slot_property!(TranslateY, TranslateY, Fixed, AnimValue::Fixed);
    slot_property!(ScaleX, ScaleX, Fixed, AnimValue::Fixed);
    slot_property!(ScaleY, ScaleY, Fixed, AnimValue::Fixed);
    slot_property!(RotateDeg, RotateDeg, Fixed, AnimValue::Fixed);
    slot_property!(Width, Width, Dimension, AnimValue::Dimension);
    slot_property!(Height, Height, Dimension, AnimValue::Dimension);
    slot_property!(
        MinWidth,
        MinWidth,
        Dimension,
        AnimValue::Dimension,
        role = Ordinary
    );
    slot_property!(
        MaxWidth,
        MaxWidth,
        Dimension,
        AnimValue::Dimension,
        role = Ordinary
    );
    slot_property!(
        MinHeight,
        MinHeight,
        Dimension,
        AnimValue::Dimension,
        role = Ordinary
    );
    slot_property!(
        MaxHeight,
        MaxHeight,
        Dimension,
        AnimValue::Dimension,
        role = Ordinary
    );
    slot_property!(Left, Left, Dimension, AnimValue::Dimension);
    slot_property!(Right, Right, Dimension, AnimValue::Dimension);
    slot_property!(Top, Top, Dimension, AnimValue::Dimension);
    slot_property!(Bottom, Bottom, Dimension, AnimValue::Dimension);
    slot_property!(
        RowGap,
        RowGap,
        Dimension,
        AnimValue::Dimension,
        role = Ordinary
    );
    slot_property!(
        ColumnGap,
        ColumnGap,
        Dimension,
        AnimValue::Dimension,
        role = Ordinary
    );
    slot_property!(FontSize, FontSize, crate::ui::FontSize, AnimValue::FontSize);
    slot_property!(Opacity, Opacity, u8, AnimValue::Opacity);

    impl Property for Origin {
        type Value = crate::ui::widgets::TransformOrigin;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            if world
                .get::<Self::Value>(entity)
                .copied()
                .unwrap_or_default()
                == value
            {
                return PropertyChange::Unchanged;
            }
            world.insert(entity, value);
            PropertyChange::Transform
        }

        fn apply_binding(world: &mut World, entity: Entity, value: Self::Value, _initial: bool) {
            let change = Self::apply(world, entity, value);
            super::invalidate_for_change(world, entity, change);
        }
    }

    /// The value of [`Translate`] and [`Scale`]: the x and y channels.
    #[doc(hidden)]
    #[mirui::native]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct TransformPair {
        pub x: Fixed,
        pub y: Fixed,
    }

    #[mirui::native]
    impl TransformPair {
        /// `(x, y).into()`.
        pub fn new(x: impl Into<Fixed>, y: impl Into<Fixed>) -> Self {
            Self {
                x: x.into(),
                y: y.into(),
            }
        }
    }

    impl<X: Into<Fixed>, Y: Into<Fixed>> From<(X, Y)> for TransformPair {
        fn from((x, y): (X, Y)) -> Self {
            Self::new(x, y)
        }
    }

    macro_rules! uniform_scale {
        ($($ty:ty),*) => {$(
            #[mirui::native]
            impl From<$ty> for TransformPair {
                fn from(value: $ty) -> Self {
                    let value = Fixed::from(value);
                    Self { x: value, y: value }
                }
            }
        )*};
    }

    uniform_scale!(Fixed, f32, i32, u16, u32);

    macro_rules! transform_pair {
        ($name:ident, $x:ident, $y:ident) => {
            impl Property for $name {
                type Value = TransformPair;

                fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
                    $x::apply(world, entity, value.x).merge($y::apply(world, entity, value.y))
                }

                fn apply_binding(
                    world: &mut World,
                    entity: Entity,
                    value: Self::Value,
                    initial: bool,
                ) {
                    $x::apply_binding(world, entity, value.x, initial);
                    $y::apply_binding(world, entity, value.y, initial);
                }
            }
        };
    }

    transform_pair!(Translate, TranslateX, TranslateY);
    transform_pair!(Scale, ScaleX, ScaleY);

    /// The value of [`Frame`] and [`Gap`]: either a uniform dimension or a
    /// `(first, second)` pair (`(width, height)` for `frame`, `(row_gap, column_gap)` for `gap`).
    #[doc(hidden)]
    #[mirui::native]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DimensionPair {
        pub first: Dimension,
        pub second: Dimension,
    }

    #[mirui::native]
    impl DimensionPair {
        /// `(first, second).into()`.
        pub fn new(first: impl Into<Dimension>, second: impl Into<Dimension>) -> Self {
            Self {
                first: first.into(),
                second: second.into(),
            }
        }
    }

    impl<A: Into<Dimension>, B: Into<Dimension>> From<(A, B)> for DimensionPair {
        fn from((first, second): (A, B)) -> Self {
            Self::new(first, second)
        }
    }

    macro_rules! uniform_dimension_pair {
        ($($ty:ty),* $(,)?) => {$(
            #[mirui::native]
            impl From<$ty> for DimensionPair {
                fn from(value: $ty) -> Self {
                    let value = Dimension::from(value);
                    Self {
                        first: value,
                        second: value,
                    }
                }
            }
        )*};
    }

    uniform_dimension_pair!(Dimension, Fixed, i32, u16);

    macro_rules! dimension_pair_property {
        ($name:ident, $first:ident, $second:ident $(, role = $role:ident)?) => {
            impl Property for $name {
                type Value = DimensionPair;
                $(const EFFECT_ROLE: crate::core::reactive::BindingRole =
                    crate::core::reactive::BindingRole::$role;)?

                fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
                    $first::apply(world, entity, value.first)
                        .merge($second::apply(world, entity, value.second))
                }

                fn apply_binding(
                    world: &mut World,
                    entity: Entity,
                    value: Self::Value,
                    initial: bool,
                ) {
                    $first::apply_binding(world, entity, value.first, initial);
                    $second::apply_binding(world, entity, value.second, initial);
                }
            }
        };
    }

    dimension_pair_property!(Frame, Width, Height);
    dimension_pair_property!(Gap, RowGap, ColumnGap, role = Ordinary);

    impl Property for Inset {
        type Value = DimensionPair;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            Left::apply(world, entity, value.first)
                .merge(Right::apply(world, entity, value.first))
                .merge(Top::apply(world, entity, value.second))
                .merge(Bottom::apply(world, entity, value.second))
        }

        fn apply_binding(world: &mut World, entity: Entity, value: Self::Value, initial: bool) {
            Left::apply_binding(world, entity, value.first, initial);
            Right::apply_binding(world, entity, value.first, initial);
            Top::apply_binding(world, entity, value.second, initial);
            Bottom::apply_binding(world, entity, value.second, initial);
        }
    }

    impl Property for AspectRatio {
        type Value = Fixed;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            if crate::ui::layout::set_aspect_ratio(world, entity, value) {
                PropertyChange::Layout
            } else {
                PropertyChange::Unchanged
            }
        }
    }

    impl Property for GridColumns {
        type Value = crate::ui::layout::GridColumns;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            if crate::ui::layout::set_grid_columns(world, entity, value) {
                PropertyChange::Layout
            } else {
                PropertyChange::Unchanged
            }
        }
    }

    impl Property for GridRowHeight {
        type Value = crate::types::Dimension;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            if crate::ui::layout::set_grid_row_height(world, entity, value) {
                PropertyChange::Layout
            } else {
                PropertyChange::Unchanged
            }
        }
    }

    impl Property for ColSpan {
        type Value = u16;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            if crate::ui::layout::set_col_span(world, entity, value) {
                PropertyChange::Layout
            } else {
                PropertyChange::Unchanged
            }
        }
    }

    impl Property for ProgressValue {
        type Value = crate::types::Fixed;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            use crate::types::Fixed;
            let Some(progress) = world.get_mut::<crate::ui::widgets::ProgressBar>(entity) else {
                return PropertyChange::Unchanged;
            };
            let value = value.clamp(Fixed::ZERO, Fixed::ONE);
            if progress.value == value {
                return PropertyChange::Unchanged;
            }
            progress.value = value;
            PropertyChange::Visual
        }
    }

    impl Property for SwitchOn {
        type Value = bool;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            crate::ui::widgets::switch::set_switch_on(world, entity, value)
                .unwrap_or(PropertyChange::Unchanged)
        }
    }

    impl Property for CheckboxChecked {
        type Value = bool;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            world
                .get_mut::<crate::ui::widgets::Checkbox>(entity)
                .map_or(PropertyChange::Unchanged, |checkbox| {
                    checkbox.update_checked(value)
                })
        }
    }

    impl Property for RenderKey {
        type Value = u64;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            if world
                .get::<crate::ui::RenderKey>(entity)
                .is_some_and(|current| current.0 == value)
            {
                return PropertyChange::Unchanged;
            }
            world.insert(entity, crate::ui::RenderKey(value));
            PropertyChange::Visual
        }
    }

    impl Property for Transform {
        type Value = crate::types::Transform;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            if world
                .get::<crate::ui::widgets::WidgetTransform>(entity)
                .is_some_and(|current| current.0 == value)
            {
                return PropertyChange::Unchanged;
            }
            if let Some(current) = world.get_mut::<crate::ui::widgets::WidgetTransform>(entity) {
                current.0 = value;
            } else {
                world.insert(entity, crate::ui::widgets::WidgetTransform(value));
            }
            PropertyChange::Transform
        }
    }

    impl Property for ScrollOffset {
        type Value = crate::input::event::scroll::ScrollOffset;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            if crate::input::event::scroll::system::set_position(world, entity, value) {
                PropertyChange::Visual
            } else {
                PropertyChange::Unchanged
            }
        }
    }

    impl Property for Paragraph {
        type Value = crate::ui::widgets::ParagraphStyle;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            let Some(text) = world.get_mut::<crate::ui::widgets::Text>(entity) else {
                return PropertyChange::Unchanged;
            };
            if text.paragraph() == &value {
                return PropertyChange::Unchanged;
            }
            text.set_paragraph(value);
            PropertyChange::Layout
        }
    }

    impl Property for TextSpans {
        type Value = alloc::borrow::Cow<'static, [crate::ui::widgets::TextSpan]>;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            let Some(text) = world.get_mut::<crate::ui::widgets::Text>(entity) else {
                return PropertyChange::Unchanged;
            };
            if text.replace_spans(value) {
                PropertyChange::Visual
            } else {
                PropertyChange::Unchanged
            }
        }
    }

    macro_rules! layout_field_property {
        ($name:ident, $field:ident, $ty:ty $(, role = $role:ident)?) => {
            impl Property for $name {
                type Value = $ty;
                $(const EFFECT_ROLE: crate::core::reactive::BindingRole =
                    crate::core::reactive::BindingRole::$role;)?

                fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
                    if !world
                        .get::<crate::ui::Style>(entity)
                        .is_some_and(|style| style.layout.$field != value)
                    {
                        return PropertyChange::Unchanged;
                    }
                    let Some(style) = world.get_mut_with_change::<crate::ui::Style>(
                        entity,
                        crate::ecs::world::ComponentChangeKind::Layout,
                    ) else {
                        return PropertyChange::Unchanged;
                    };
                    style.layout.$field = value;
                    PropertyChange::Layout
                }
            }
        };
    }

    layout_field_property!(Direction, direction, crate::ui::layout::FlexDirection);
    layout_field_property!(FlexWrap, wrap, crate::ui::layout::FlexWrap);
    layout_field_property!(JustifyContent, justify, crate::ui::layout::JustifyContent);
    layout_field_property!(AlignItems, align, crate::ui::layout::AlignItems);
    layout_field_property!(AlignSelf, align_self, Option<crate::ui::layout::AlignItems>);
    layout_field_property!(
        Padding,
        padding,
        crate::ui::layout::Padding,
        role = Ordinary
    );
    layout_field_property!(Grow, grow, crate::types::Fixed);
    layout_field_property!(Shrink, shrink, crate::types::Fixed);
    layout_field_property!(Position, position, crate::ui::layout::Position);

    impl Property for ClipChildren {
        type Value = bool;

        fn apply(world: &mut World, entity: Entity, value: Self::Value) -> PropertyChange {
            if !world
                .get::<crate::ui::Style>(entity)
                .is_some_and(|style| style.clip_children != value)
            {
                return PropertyChange::Unchanged;
            }
            let Some(style) = world.get_mut_with_change::<crate::ui::Style>(
                entity,
                crate::ecs::world::ComponentChangeKind::Layout,
            ) else {
                return PropertyChange::Unchanged;
            };
            style.clip_children = value;
            PropertyChange::Layout
        }
    }

    impl Property for TextPath {
        type Value = crate::text::TextPath;

        fn apply(world: &mut World, entity: Entity, path: Self::Value) -> PropertyChange {
            if let Some(current) = world.get::<crate::text::TextPath>(entity).copied() {
                if current == path {
                    return PropertyChange::Unchanged;
                }
                if current.path() == path.path()
                    && current.subpath() == path.subpath()
                    && current.direction() == path.direction()
                    && current.seam() == path.seam()
                    && let (Some(current_end), Some(next_end)) = (current.end(), path.end())
                    && current_end - current.start() - current.offset()
                        == next_end - path.start() - path.offset()
                {
                    world.insert(entity, path);
                    return PropertyChange::Visual;
                }
            }

            world.insert(entity, path);
            crate::text::path::subscribe_text_path(world, entity, path);
            PropertyChange::Layout
        }
    }
}

/// Described staged `commands.set::<prop::P>(entity, value)` callables.
///
/// Each entry stages through [`crate::ecs::commands::DeferredCommands::set`],
/// which records the target entity for VM ownership verification and flushes
/// at the exact same command barrier as native Rust.
#[doc(hidden)]
#[allow(non_camel_case_types)]
pub struct __native_commands_prop_set;

macro_rules! prop_set_commands {
    ($($prop:ident),+ $(,)?) => {
        impl crate::api::NativeFragment for __native_commands_prop_set {
            type Desc = &'static [crate::api::FnDesc];

            const DESC: Self::Desc = &[
                $(
                    crate::api::FnDesc {
                        name: concat!("prop.", stringify!($prop)),
                        receiver: crate::api::Receiver::None,
                        params: &[
                            crate::api::ParamDesc {
                                name: "entity",
                                ty: <Entity as crate::api::ApiType>::TY,
                            },
                            crate::api::ParamDesc {
                                name: "value",
                                ty: <<prop::$prop as Property>::Value as crate::api::ApiType>::TY,
                            },
                        ],
                        ret: crate::api::TyRef::Unit,
                        caps: crate::api::Caps::COMMANDS,
                        is_const: false,
                        erased: &[],
                    },
                )+
            ];
        }

        impl<A: crate::api::NativeAbi> crate::api::__private::NativeThunks<A>
            for __native_commands_prop_set
        {
            const THUNKS: &'static [crate::api::Thunk<A>] = {
                fn set_thunk<P, A>(
                    cx: &mut A::Cx<'_>,
                    args: &[A::Slot],
                    _out: &mut [A::Slot],
                ) -> Result<(), A::Trap>
                where
                    P: Property,
                    P::Value: crate::api::ApiType + crate::api::ApiValue + 'static,
                    A: crate::api::NativeAbi,
                {
                    crate::api::__check_slots!(A, args => 1 + <P::Value as crate::api::ApiType>::SLOTS);
                    let entity = <Entity as crate::api::ApiValue>::read::<A>(cx, &args[..1], 0)?;
                    let value =
                        <P::Value as crate::api::ApiValue>::read::<A>(cx, &args[1..], 1)?;
                    let mut cmds = A::commands(cx)?;
                    cmds.set::<P>(entity, value);
                    Ok(())
                }

                &[$(set_thunk::<prop::$prop, A>),+]
            };
        }
    };
}

prop_set_commands!(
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
    ButtonNormalColor,
    BorderWidth,
    OutlineWidth,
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
    Right,
    Top,
    Bottom,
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
    FlexWrap,
    JustifyContent,
    AlignItems,
    AlignSelf,
    Padding,
    Grow,
    Shrink,
    Position,
    ClipChildren,
    Gap,
    Frame,
    Inset,
    AspectRatio,
    GridColumns,
    GridRowHeight,
    ColSpan,
    TextPath,
    TextSpans,
);

/// Static `const` property dispatch table indexed by [`mirui_schema::prop::PropId`].
///
/// Used by dynamic runtimes (`mirvm`) to apply property updates in O(1) without
/// string lookup or heap allocations.
pub mod schema_dispatch {
    use mirui_schema::font::BuiltinFontToken;
    use mirui_schema::prop::PropId;

    use super::{Property, PropertyChange, apply_text_str, apply_to_world, prop};
    use crate::ecs::{Entity, World};
    use crate::types::{Dimension, Fixed, Transform};
    use crate::ui::FontSize;
    use crate::ui::layout::{FlexDirection, Padding};
    use crate::ui::theme::ThemedColor;

    #[derive(Clone, Copy, Debug)]
    pub enum DynamicPropValue<'a> {
        Bool(bool),
        U32(u32),
        U64(u64),
        Fixed(Fixed),
        ScrollOffset(crate::input::event::scroll::ScrollOffset),
        ThemedColor(ThemedColor),
        Dimension(Dimension),
        Padding(Padding),
        FlexDirection(FlexDirection),
        FontSize(FontSize),
        Transform(Transform),
        Origin(crate::ui::widgets::TransformOrigin),
        Str(&'a str),
        /// A route of a module's `PageView`, held erased.
        Route(crate::api::DynValue<0>),
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum PropDispatchError {
        TypeMismatch { prop: PropId },
        UnsupportedDynamicProp { prop: PropId },
    }

    pub type ApplyPropFn =
        fn(&mut World, Entity, DynamicPropValue<'_>) -> Result<PropertyChange, PropDispatchError>;

    fn apply_typed<P: Property>(
        world: &mut World,
        entity: Entity,
        value: P::Value,
    ) -> PropertyChange {
        apply_to_world::<P>(world, entity, value)
    }

    fn apply_str_prop(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let DynamicPropValue::Str(text) = value else {
            return Err(PropDispatchError::TypeMismatch {
                prop: PropId::TextContent,
            });
        };
        Ok(apply_text_str(world, entity, text))
    }

    fn unsupported(prop: PropId) -> Result<PropertyChange, PropDispatchError> {
        Err(PropDispatchError::UnsupportedDynamicProp { prop })
    }

    macro_rules! prop_fn {
        ($fn_name:ident, $prop_id:ident, $prop_ty:ty, $variant:ident) => {
            fn $fn_name(
                world: &mut World,
                entity: Entity,
                value: DynamicPropValue<'_>,
            ) -> Result<PropertyChange, PropDispatchError> {
                let DynamicPropValue::$variant(v) = value else {
                    return Err(PropDispatchError::TypeMismatch {
                        prop: PropId::$prop_id,
                    });
                };
                Ok(apply_typed::<$prop_ty>(world, entity, v))
            }
        };
        ($fn_name:ident, $prop_id:ident, $prop_ty:ty, $variant:ident, |$v:ident| $conv:expr) => {
            fn $fn_name(
                world: &mut World,
                entity: Entity,
                value: DynamicPropValue<'_>,
            ) -> Result<PropertyChange, PropDispatchError> {
                let DynamicPropValue::$variant($v) = value else {
                    return Err(PropDispatchError::TypeMismatch {
                        prop: PropId::$prop_id,
                    });
                };
                Ok(apply_typed::<$prop_ty>(world, entity, $conv))
            }
        };
    }

    prop_fn!(apply_visible, Visible, prop::Visible, Bool);
    prop_fn!(apply_render_key, RenderKey, prop::RenderKey, U64);
    prop_fn!(apply_transform, Transform, prop::Transform, Transform);
    prop_fn!(
        apply_scroll_offset,
        ScrollOffset,
        prop::ScrollOffset,
        ScrollOffset
    );
    prop_fn!(
        apply_progress_value,
        ProgressValue,
        prop::ProgressValue,
        Fixed
    );
    prop_fn!(apply_slider_value, SliderValue, prop::SliderValue, Fixed);
    prop_fn!(
        apply_lazy_list_items,
        LazyListItems,
        prop::LazyListItems,
        U32,
        |v| crate::ui::widgets::ListItems::from(v)
    );
    prop_fn!(
        apply_lazy_list_extent,
        LazyListExtent,
        prop::LazyListExtent,
        Fixed
    );
    prop_fn!(apply_switch_on, SwitchOn, prop::SwitchOn, Bool);
    prop_fn!(
        apply_checkbox_checked,
        CheckboxChecked,
        prop::CheckboxChecked,
        Bool
    );
    prop_fn!(
        apply_bg_color,
        BackgroundColor,
        prop::BackgroundColor,
        ThemedColor
    );
    prop_fn!(
        apply_border_color,
        BorderColor,
        prop::BorderColor,
        ThemedColor
    );
    prop_fn!(apply_border_width, BorderWidth, prop::BorderWidth, Fixed);
    prop_fn!(
        apply_outline_color,
        OutlineColor,
        prop::OutlineColor,
        ThemedColor
    );
    prop_fn!(apply_outline_width, OutlineWidth, prop::OutlineWidth, Fixed);
    prop_fn!(apply_text_color, TextColor, prop::TextColor, ThemedColor);
    prop_fn!(apply_font_size, FontSize, prop::FontSize, FontSize);
    prop_fn!(apply_direction, Direction, prop::Direction, FlexDirection);
    prop_fn!(apply_padding, Padding, prop::Padding, Padding);
    prop_fn!(apply_row_gap, RowGap, prop::RowGap, Dimension);
    prop_fn!(apply_column_gap, ColumnGap, prop::ColumnGap, Dimension);
    prop_fn!(apply_width, Width, prop::Width, Dimension);
    prop_fn!(apply_min_width, MinWidth, prop::MinWidth, Dimension);
    prop_fn!(apply_max_width, MaxWidth, prop::MaxWidth, Dimension);
    prop_fn!(apply_height, Height, prop::Height, Dimension);
    prop_fn!(apply_min_height, MinHeight, prop::MinHeight, Dimension);
    prop_fn!(apply_max_height, MaxHeight, prop::MaxHeight, Dimension);
    prop_fn!(apply_left, Left, prop::Left, Dimension);
    prop_fn!(apply_top, Top, prop::Top, Dimension);
    prop_fn!(
        apply_button_normal_color,
        ButtonNormalColor,
        prop::ButtonNormalColor,
        ThemedColor
    );

    fn apply_image_source(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let DynamicPropValue::Str(token) = value else {
            return Err(PropDispatchError::TypeMismatch {
                prop: PropId::ImageSource,
            });
        };
        if let Some(img) = world.get::<crate::ui::widgets::Image>(entity)
            && let crate::ui::widgets::ImageSource::Texture(existing) = &img.src
            && existing.as_ref() == token
        {
            return Ok(PropertyChange::Unchanged);
        }
        Ok(apply_to_world::<prop::ImageSource>(
            world,
            entity,
            crate::ui::widgets::ImageSource::Texture(alloc::borrow::Cow::Owned(
                alloc::string::String::from(token),
            )),
        ))
    }
    fn apply_class(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let DynamicPropValue::Str(raw) = value else {
            return Err(PropDispatchError::TypeMismatch {
                prop: PropId::Class,
            });
        };
        if let Some(existing) = world.get::<crate::ui::ClassList>(entity)
            && existing.len() == raw.split_ascii_whitespace().count()
            && existing
                .iter()
                .zip(raw.split_ascii_whitespace())
                .all(|(a, b)| a == b)
        {
            return Ok(PropertyChange::Unchanged);
        }
        let classes: crate::ui::ClassList = raw
            .split_ascii_whitespace()
            .map(|name| alloc::borrow::Cow::Owned(alloc::string::String::from(name)))
            .collect();
        crate::ui::style::set_or_replace_classes(world, entity, classes);
        Ok(PropertyChange::Unchanged)
    }
    fn apply_font_family(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let DynamicPropValue::Str(token) = value else {
            return Err(PropDispatchError::TypeMismatch {
                prop: PropId::FontFamily,
            });
        };
        let Some(current) = world.get::<crate::ui::Style>(entity) else {
            return Ok(PropertyChange::Unchanged);
        };
        if let Some(existing) = current.font_stack.as_ref()
            && existing.fallbacks().is_empty()
            && match existing.primary() {
                crate::render::font::FontToken::Custom(name) => {
                    BuiltinFontToken::from_token(token).is_none() && name.as_ref() == token
                }
                builtin => {
                    BuiltinFontToken::try_from(builtin).ok() == BuiltinFontToken::from_token(token)
                }
            }
        {
            return Ok(PropertyChange::Unchanged);
        }
        let stack = decode_font_family(token);
        let Some(style) = world.get_mut_with_change::<crate::ui::Style>(
            entity,
            crate::ecs::world::ComponentChangeKind::InheritedStyle(crate::ui::style::FONT_STACK),
        ) else {
            return Ok(PropertyChange::Unchanged);
        };
        style.font_stack = Some(stack);
        super::invalidate_for_change(world, entity, PropertyChange::Layout);
        Ok(PropertyChange::Layout)
    }
    #[doc(hidden)]
    pub fn decode_font_family(token: &str) -> crate::render::font::FontStack {
        use crate::render::font::{FontStack, FontToken};
        let token = match BuiltinFontToken::from_token(token) {
            Some(builtin) => builtin.into(),
            None => FontToken::dynamic(alloc::string::String::from(token)),
        };
        FontStack::new(token)
    }

    fn apply_text_path(
        _: &mut World,
        _: Entity,
        _: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        unsupported(PropId::TextPath)
    }
    fn apply_page(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let DynamicPropValue::Route(route) = value else {
            return Err(PropDispatchError::TypeMismatch { prop: PropId::Page });
        };
        type Route = crate::api::DynValue<0>;
        if !world
            .get::<crate::ui::widgets::page_view::PageView<Route>>(entity)
            .is_some_and(|pv| pv.page != Some(route))
        {
            return Ok(PropertyChange::Unchanged);
        }
        crate::ui::widgets::set_page::<Route>(world, entity, Some(route));
        Ok(PropertyChange::Layout)
    }
    fn parse_ease(name: &str) -> Option<&'static crate::anim::Easing> {
        mirui_schema::anim::ease_by_short_name(name).map(crate::anim::wire_easing)
    }

    fn parse_presence(source: &str) -> Option<crate::anim::Presence> {
        source
            .parse::<mirui_schema::anim::PresenceSpec>()
            .ok()?
            .try_into()
            .ok()
    }

    fn apply_page_transition(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        use crate::anim::TweenConfig;
        use crate::ui::widgets::navigation::{NavigationStack, PageDirection, PageTransition};
        use crate::ui::widgets::page_view::PageView;
        use mirui_schema::text as wire;

        let DynamicPropValue::Str(spec) = value else {
            return Err(PropDispatchError::TypeMismatch {
                prop: PropId::PageTransition,
            });
        };
        let mut parts = spec.split(':');
        let kind = parts.next().and_then(wire::PageTransitionKind::from_token);
        let parse_duration = |raw: Option<&str>| -> Result<u16, PropDispatchError> {
            match raw {
                None | Some("") => Ok(wire::PAGE_TRANSITION_MS),
                Some(s) => s.parse().map_err(|_| PropDispatchError::TypeMismatch {
                    prop: PropId::PageTransition,
                }),
            }
        };
        let parse_easing =
            |raw: Option<&str>| -> Result<&'static crate::anim::Easing, PropDispatchError> {
                match raw {
                    None | Some("") => Ok(crate::anim::wire_easing(wire::PAGE_TRANSITION_EASE)),
                    Some(s) => parse_ease(s).ok_or(PropDispatchError::TypeMismatch {
                        prop: PropId::PageTransition,
                    }),
                }
            };
        let invalid = || PropDispatchError::TypeMismatch {
            prop: PropId::PageTransition,
        };
        let transition = match kind.ok_or_else(invalid)? {
            wire::PageTransitionKind::None => PageTransition::None,
            wire::PageTransitionKind::Custom => {
                let enter = parts.next().and_then(parse_presence).ok_or_else(invalid)?;
                let exit = parts.next().and_then(parse_presence).ok_or_else(invalid)?;
                PageTransition::custom(enter, exit)
            }
            kind @ (wire::PageTransitionKind::Slide | wire::PageTransitionKind::Fade) => {
                let first = parts.next();
                let motion: crate::anim::Transition =
                    if let Some(encoded) = first.filter(|value| value.contains(',')) {
                        encoded
                            .parse::<mirui_schema::anim::AnimTransitionSpec>()
                            .ok()
                            .and_then(|spec| spec.try_into().ok())
                            .ok_or_else(invalid)?
                    } else {
                        TweenConfig::new(parse_duration(first)?, parse_easing(parts.next())?).into()
                    };
                if kind == wire::PageTransitionKind::Slide {
                    let transition = PageTransition::slide(motion);
                    match parts.next() {
                        None | Some("" | wire::PAGE_DIRECTION_AUTO) => transition,
                        Some(token) => transition.with_direction(
                            match wire::PageDirection::from_token(token).ok_or_else(invalid)? {
                                wire::PageDirection::Forward => PageDirection::Forward,
                                wire::PageDirection::Backward => PageDirection::Backward,
                            },
                        ),
                    }
                } else {
                    PageTransition::fade(motion)
                }
            }
        };
        if parts.next().is_some() {
            return Err(invalid());
        }
        if let Some(existing) = world.get::<PageView<crate::api::DynValue<0>>>(entity) {
            if existing.transition == transition {
                return Ok(PropertyChange::Unchanged);
            }
            if let Some(pv) = world.get_mut::<PageView<crate::api::DynValue<0>>>(entity) {
                pv.transition = transition;
                super::invalidate_for_change(world, entity, PropertyChange::Visual);
                return Ok(PropertyChange::Visual);
            }
        }
        if let Some(existing) = world.get::<NavigationStack<crate::api::DynValue<0>>>(entity) {
            if existing.transition == transition {
                return Ok(PropertyChange::Unchanged);
            }
            if let Some(stack) = world.get_mut::<NavigationStack<crate::api::DynValue<0>>>(entity) {
                stack.transition = transition;
                super::invalidate_for_change(world, entity, PropertyChange::Visual);
                return Ok(PropertyChange::Visual);
            }
        }
        Ok(PropertyChange::Unchanged)
    }

    fn apply_paragraph(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let DynamicPropValue::Str(spec) = value else {
            return Err(PropDispatchError::TypeMismatch {
                prop: PropId::Paragraph,
            });
        };
        let style = decode_paragraph_style(spec)?;
        Ok(apply_to_world::<prop::Paragraph>(world, entity, style))
    }

    #[doc(hidden)]
    pub fn decode_paragraph_style(
        spec: &str,
    ) -> Result<crate::ui::widgets::ParagraphStyle, PropDispatchError> {
        use crate::ui::widgets::{
            ParagraphStyle, TextAlign, TextDirection, TextOverflow, TextVerticalAlign, TextWrap,
        };
        use mirui_schema::text as wire;
        let invalid = || PropDispatchError::TypeMismatch {
            prop: PropId::Paragraph,
        };
        let mut parts = spec.split(';');
        let base = parts.next().and_then(wire::ParagraphBase::from_segment);
        let mut style = match base.ok_or_else(invalid)? {
            wire::ParagraphBase::Label => ParagraphStyle::label(),
            wire::ParagraphBase::LabelStart => ParagraphStyle::label_start(),
            wire::ParagraphBase::LabelEnd => ParagraphStyle::label_end(),
            wire::ParagraphBase::Default => ParagraphStyle::default(),
        };
        for kv in parts {
            if kv.is_empty() {
                continue;
            }
            let (k, v) = kv.split_once('=').ok_or_else(invalid)?;
            style = match wire::ParagraphKey::from_token(k).ok_or_else(invalid)? {
                wire::ParagraphKey::Wrap => {
                    style.with_wrap(match wire::TextWrap::from_token(v).ok_or_else(invalid)? {
                        wire::TextWrap::NoWrap => TextWrap::NoWrap,
                        wire::TextWrap::Word => TextWrap::Word,
                        wire::TextWrap::Grapheme => TextWrap::Grapheme,
                    })
                }
                wire::ParagraphKey::Align => {
                    style.with_align(match wire::TextAlign::from_token(v).ok_or_else(invalid)? {
                        wire::TextAlign::Start => TextAlign::Start,
                        wire::TextAlign::Center => TextAlign::Center,
                        wire::TextAlign::End => TextAlign::End,
                        wire::TextAlign::Justify => TextAlign::Justify,
                    })
                }
                wire::ParagraphKey::VerticalAlign => style.with_vertical_align(
                    match wire::TextVerticalAlign::from_token(v).ok_or_else(invalid)? {
                        wire::TextVerticalAlign::Start => TextVerticalAlign::Start,
                        wire::TextVerticalAlign::Center => TextVerticalAlign::Center,
                        wire::TextVerticalAlign::End => TextVerticalAlign::End,
                    },
                ),
                wire::ParagraphKey::Overflow => style.with_overflow(
                    match wire::TextOverflow::from_token(v).ok_or_else(invalid)? {
                        wire::TextOverflow::Clip => TextOverflow::Clip,
                        wire::TextOverflow::Ellipsis => TextOverflow::Ellipsis,
                    },
                ),
                wire::ParagraphKey::MaxLines => {
                    style.with_max_lines(v.parse().map_err(|_| invalid())?)
                }
                wire::ParagraphKey::LineHeight => {
                    style.with_line_height(Fixed::from_bits(v.parse().map_err(|_| invalid())?))
                }
                wire::ParagraphKey::Direction => style.with_direction(
                    match wire::TextDirection::from_token(v).ok_or_else(invalid)? {
                        wire::TextDirection::Auto => TextDirection::Auto,
                        wire::TextDirection::LeftToRight => TextDirection::LeftToRight,
                        wire::TextDirection::RightToLeft => TextDirection::RightToLeft,
                    },
                ),
            };
        }
        Ok(style)
    }

    fn apply_mirror_source(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let DynamicPropValue::Str(target_id) = value else {
            return Err(PropDispatchError::TypeMismatch {
                prop: PropId::MirrorSource,
            });
        };
        let Some(target) = world
            .resource::<crate::ui::IdMap>()
            .and_then(|map| map.get(target_id))
        else {
            return Ok(PropertyChange::Unchanged);
        };
        if !world
            .get::<crate::ui::widgets::mirror::MirrorOf>(entity)
            .is_some_and(|m| m.source != target)
        {
            return Ok(PropertyChange::Unchanged);
        }
        let Some(mirror) = world.get_mut::<crate::ui::widgets::mirror::MirrorOf>(entity) else {
            return Ok(PropertyChange::Unchanged);
        };
        mirror.source = target;
        super::invalidate_for_change(world, entity, PropertyChange::Visual);
        Ok(PropertyChange::Visual)
    }

    fn apply_mirror_fade(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let DynamicPropValue::U32(raw) = value else {
            return Err(PropDispatchError::TypeMismatch {
                prop: PropId::MirrorFade,
            });
        };
        let fade = raw.min(255) as u8;
        if !world
            .get::<crate::ui::widgets::mirror::MirrorOf>(entity)
            .is_some_and(|m| m.fade != fade)
        {
            return Ok(PropertyChange::Unchanged);
        }
        let Some(mirror) = world.get_mut::<crate::ui::widgets::mirror::MirrorOf>(entity) else {
            return Ok(PropertyChange::Unchanged);
        };
        mirror.fade = fade;
        super::invalidate_for_change(world, entity, PropertyChange::Visual);
        Ok(PropertyChange::Visual)
    }

    fn apply_interactive(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let DynamicPropValue::Bool(interactive) = value else {
            return Err(PropDispatchError::TypeMismatch {
                prop: PropId::Interactive,
            });
        };
        if interactive {
            world.remove::<crate::ui::IgnoreHitTest>(entity);
            world.insert(entity, crate::ui::HitTarget);
        } else {
            world.remove::<crate::ui::HitTarget>(entity);
            world.insert(entity, crate::ui::IgnoreHitTest);
        }
        Ok(PropertyChange::Unchanged)
    }

    prop_fn!(apply_border_radius, BorderRadius, prop::BorderRadius, Fixed);
    prop_fn!(apply_translate_x, TranslateX, prop::TranslateX, Fixed);
    prop_fn!(apply_translate_y, TranslateY, prop::TranslateY, Fixed);
    prop_fn!(apply_scale_x, ScaleX, prop::ScaleX, Fixed);
    prop_fn!(apply_scale_y, ScaleY, prop::ScaleY, Fixed);
    prop_fn!(apply_rotate_deg, RotateDeg, prop::RotateDeg, Fixed);
    prop_fn!(
        apply_opacity,
        Opacity,
        prop::Opacity,
        U32,
        |v| v.min(u32::from(u8::MAX)) as u8
    );

    fn apply_align_items(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let DynamicPropValue::U32(raw) = value else {
            return Err(PropDispatchError::TypeMismatch {
                prop: PropId::AlignItems,
            });
        };
        let align: crate::ui::layout::AlignItems = u8::try_from(raw)
            .ok()
            .and_then(mirui_schema::layout::AlignItems::from_u8)
            .ok_or(PropDispatchError::TypeMismatch {
                prop: PropId::AlignItems,
            })?
            .into();
        Ok(apply_typed::<prop::AlignItems>(world, entity, align))
    }

    fn apply_justify_content(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let DynamicPropValue::U32(raw) = value else {
            return Err(PropDispatchError::TypeMismatch {
                prop: PropId::JustifyContent,
            });
        };
        let justify: crate::ui::layout::JustifyContent = u8::try_from(raw)
            .ok()
            .and_then(mirui_schema::layout::JustifyContent::from_u8)
            .ok_or(PropDispatchError::TypeMismatch {
                prop: PropId::JustifyContent,
            })?
            .into();
        Ok(apply_typed::<prop::JustifyContent>(world, entity, justify))
    }

    fn apply_button_pressed_color(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let DynamicPropValue::ThemedColor(color) = value else {
            return Err(PropDispatchError::TypeMismatch {
                prop: PropId::ButtonPressedColor,
            });
        };
        if !world
            .get::<crate::ui::widgets::Button>(entity)
            .is_some_and(|btn| btn.pressed_color != color)
        {
            return Ok(PropertyChange::Unchanged);
        }
        let Some(btn) = world.get_mut::<crate::ui::widgets::Button>(entity) else {
            return Ok(PropertyChange::Unchanged);
        };
        btn.pressed_color = color;
        super::invalidate_for_change(world, entity, PropertyChange::Visual);
        Ok(PropertyChange::Visual)
    }

    /// Writes one `TextInput` field with the given invalidation policy.
    fn set_text_input_with<T: PartialEq>(
        world: &mut World,
        entity: Entity,
        value: T,
        change: PropertyChange,
        field: fn(&mut crate::ui::widgets::TextInput) -> &mut T,
    ) -> PropertyChange {
        let Some(input) = world.get_mut::<crate::ui::widgets::TextInput>(entity) else {
            return PropertyChange::Unchanged;
        };
        let slot = field(input);
        if *slot == value {
            return PropertyChange::Unchanged;
        }
        *slot = value;
        super::invalidate_for_change(world, entity, change);
        change
    }

    /// Writes one `TextInput` visual field.
    fn set_text_input<T: PartialEq>(
        world: &mut World,
        entity: Entity,
        value: T,
        field: fn(&mut crate::ui::widgets::TextInput) -> &mut T,
    ) -> PropertyChange {
        set_text_input_with(world, entity, value, PropertyChange::Visual, field)
    }

    fn apply_text_input_lines(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let DynamicPropValue::U32(raw) = value else {
            return Err(PropDispatchError::TypeMismatch {
                prop: PropId::TextInputLines,
            });
        };
        // The builder method holds the lower limit.
        let lines = crate::ui::widgets::TextInput::new()
            .with_lines(narrow_u8(raw))
            .lines;
        Ok(set_text_input_with(
            world,
            entity,
            lines,
            PropertyChange::Layout,
            |input| &mut input.lines,
        ))
    }

    fn apply_text_input_max_rows(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let DynamicPropValue::U32(raw) = value else {
            return Err(PropDispatchError::TypeMismatch {
                prop: PropId::TextInputMaxRows,
            });
        };
        let max_rows = narrow_u8(raw);
        Ok(set_text_input_with(
            world,
            entity,
            max_rows,
            PropertyChange::Layout,
            |input| &mut input.max_rows,
        ))
    }

    macro_rules! text_input_color_fn {
        ($fn_name:ident, $prop_id:ident, $field:ident) => {
            fn $fn_name(
                world: &mut World,
                entity: Entity,
                value: DynamicPropValue<'_>,
            ) -> Result<PropertyChange, PropDispatchError> {
                let DynamicPropValue::ThemedColor(color) = value else {
                    return Err(PropDispatchError::TypeMismatch {
                        prop: PropId::$prop_id,
                    });
                };
                Ok(set_text_input(world, entity, color, |input| {
                    &mut input.$field
                }))
            }
        };
    }
    text_input_color_fn!(
        apply_text_input_placeholder_color,
        TextInputPlaceholderColor,
        placeholder_color
    );
    text_input_color_fn!(
        apply_text_input_cursor_color,
        TextInputCursorColor,
        cursor_color
    );
    fn apply_text_input_focus_border_color(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let DynamicPropValue::ThemedColor(color) = value else {
            return Err(PropDispatchError::TypeMismatch {
                prop: PropId::TextInputFocusBorderColor,
            });
        };
        Ok(set_text_input(world, entity, Some(color), |input| {
            &mut input.focus_border_color
        }))
    }
    text_input_color_fn!(
        apply_text_input_selection_color,
        TextInputSelectionColor,
        selection_color
    );
    text_input_color_fn!(
        apply_text_input_preedit_underline_color,
        TextInputPreeditUnderlineColor,
        preedit_underline_color
    );

    prop_fn!(apply_origin, Origin, prop::Origin, Origin);

    fn narrow_u8(raw: u32) -> u8 {
        raw.min(u32::from(u8::MAX)) as u8
    }

    prop_fn!(
        apply_tab_bar_count,
        TabBarCount,
        prop::TabBarCount,
        U32,
        |v| narrow_u8(v)
    );
    prop_fn!(
        apply_tab_bar_selected,
        TabBarSelected,
        prop::TabBarSelected,
        U32,
        |v| narrow_u8(v)
    );
    prop_fn!(
        apply_tab_bar_indicator_color,
        TabBarIndicatorColor,
        prop::TabBarIndicatorColor,
        ThemedColor
    );
    prop_fn!(
        apply_tab_bar_indicator_height,
        TabBarIndicatorHeight,
        prop::TabBarIndicatorHeight,
        Fixed
    );
    prop_fn!(apply_slider_min, SliderMin, prop::SliderMin, Fixed);
    prop_fn!(apply_slider_max, SliderMax, prop::SliderMax, Fixed);
    prop_fn!(
        apply_progress_track_color,
        ProgressTrackColor,
        prop::ProgressTrackColor,
        ThemedColor
    );
    prop_fn!(
        apply_progress_fill_color,
        ProgressFillColor,
        prop::ProgressFillColor,
        ThemedColor
    );
    prop_fn!(
        apply_slider_track_color,
        SliderTrackColor,
        prop::SliderTrackColor,
        ThemedColor
    );
    prop_fn!(
        apply_slider_fill_color,
        SliderFillColor,
        prop::SliderFillColor,
        ThemedColor
    );
    prop_fn!(
        apply_slider_thumb_color,
        SliderThumbColor,
        prop::SliderThumbColor,
        ThemedColor
    );
    prop_fn!(
        apply_checkbox_unchecked_color,
        CheckboxUncheckedColor,
        prop::CheckboxUncheckedColor,
        ThemedColor
    );
    prop_fn!(
        apply_checkbox_checked_color,
        CheckboxCheckedColor,
        prop::CheckboxCheckedColor,
        ThemedColor
    );
    prop_fn!(
        apply_switch_off_color,
        SwitchOffColor,
        prop::SwitchOffColor,
        ThemedColor
    );
    prop_fn!(
        apply_switch_on_color,
        SwitchOnColor,
        prop::SwitchOnColor,
        ThemedColor
    );

    prop_fn!(apply_icon_color, IconColor, prop::IconColor, ThemedColor);

    fn apply_icon_path(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let mismatch = PropDispatchError::TypeMismatch {
            prop: PropId::IconPath,
        };
        let DynamicPropValue::Str(name) = value else {
            return Err(mismatch);
        };
        let asset = mirui_schema::icon::icon_by_name(name)
            .map(crate::ui::icons::IconAsset::from)
            .ok_or(mismatch)?;
        Ok(apply_typed::<prop::IconPath>(world, entity, asset.into()))
    }

    fn apply_image_composite_mode(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let mismatch = PropDispatchError::TypeMismatch {
            prop: PropId::ImageCompositeMode,
        };
        let DynamicPropValue::U32(raw) = value else {
            return Err(mismatch);
        };
        let mode = u8::try_from(raw)
            .ok()
            .and_then(mirui_schema::render::CompositeMode::from_u8)
            .ok_or(mismatch)?;
        Ok(apply_typed::<prop::ImageCompositeMode>(
            world,
            entity,
            mode.into(),
        ))
    }

    fn apply_scrollbar_visibility(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let mismatch = PropDispatchError::TypeMismatch {
            prop: PropId::ScrollbarVisibility,
        };
        let DynamicPropValue::U32(raw) = value else {
            return Err(mismatch);
        };
        let vis = match raw {
            0 => crate::ui::widgets::ScrollbarVisibility::Auto,
            1 => crate::ui::widgets::ScrollbarVisibility::Always,
            2 => crate::ui::widgets::ScrollbarVisibility::Hidden,
            _ => return Err(mismatch),
        };
        Ok(apply_typed::<prop::ScrollbarVisibility>(world, entity, vis))
    }

    fn apply_text_spans(
        _world: &mut World,
        _entity: Entity,
        _value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        unsupported(PropId::TextSpans)
    }

    fn apply_image_mode(
        _world: &mut World,
        _entity: Entity,
        _value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        unsupported(PropId::ImageMode)
    }

    fn apply_image_nine_slice(
        _world: &mut World,
        _entity: Entity,
        _value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        unsupported(PropId::ImageNineSlice)
    }

    fn apply_image_src_rect(
        _world: &mut World,
        _entity: Entity,
        _value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        unsupported(PropId::ImageSrcRect)
    }

    fn apply_flex_wrap(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let DynamicPropValue::U32(raw) = value else {
            return Err(PropDispatchError::TypeMismatch {
                prop: PropId::FlexWrap,
            });
        };
        let wrap: crate::ui::layout::FlexWrap = u8::try_from(raw)
            .ok()
            .and_then(mirui_schema::layout::FlexWrap::from_u8)
            .ok_or(PropDispatchError::TypeMismatch {
                prop: PropId::FlexWrap,
            })?
            .into();
        Ok(apply_typed::<prop::FlexWrap>(world, entity, wrap))
    }

    prop_fn!(apply_grow, Grow, prop::Grow, Fixed);
    prop_fn!(apply_shrink, Shrink, prop::Shrink, Fixed);

    fn apply_position(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let DynamicPropValue::U32(raw) = value else {
            return Err(PropDispatchError::TypeMismatch {
                prop: PropId::Position,
            });
        };
        let position: crate::ui::layout::Position = u8::try_from(raw)
            .ok()
            .and_then(mirui_schema::layout::Position::from_u8)
            .ok_or(PropDispatchError::TypeMismatch {
                prop: PropId::Position,
            })?
            .into();
        Ok(apply_typed::<prop::Position>(world, entity, position))
    }

    prop_fn!(apply_clip_children, ClipChildren, prop::ClipChildren, Bool);

    fn apply_gap(
        _world: &mut World,
        _entity: Entity,
        _value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        unsupported(PropId::Gap)
    }

    fn apply_frame(
        _world: &mut World,
        _entity: Entity,
        _value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        unsupported(PropId::Frame)
    }

    fn apply_align_self(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let DynamicPropValue::U32(raw) = value else {
            return Err(PropDispatchError::TypeMismatch {
                prop: PropId::AlignSelf,
            });
        };
        let align = if raw == u32::MAX {
            None
        } else {
            let align: crate::ui::layout::AlignItems = u8::try_from(raw)
                .ok()
                .and_then(mirui_schema::layout::AlignItems::from_u8)
                .ok_or(PropDispatchError::TypeMismatch {
                    prop: PropId::AlignSelf,
                })?
                .into();
            Some(align)
        };
        Ok(apply_typed::<prop::AlignSelf>(world, entity, align))
    }

    prop_fn!(apply_right, Right, prop::Right, Dimension);
    prop_fn!(apply_bottom, Bottom, prop::Bottom, Dimension);

    fn apply_inset(
        _world: &mut World,
        _entity: Entity,
        _value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        unsupported(PropId::Inset)
    }

    prop_fn!(apply_aspect_ratio, AspectRatio, prop::AspectRatio, Fixed);

    fn apply_grid_columns(
        _world: &mut World,
        _entity: Entity,
        _value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        unsupported(PropId::GridColumns)
    }

    prop_fn!(
        apply_grid_row_height,
        GridRowHeight,
        prop::GridRowHeight,
        Dimension
    );

    fn apply_col_span(
        world: &mut World,
        entity: Entity,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        let DynamicPropValue::U32(raw) = value else {
            return Err(PropDispatchError::TypeMismatch {
                prop: PropId::ColSpan,
            });
        };
        let span = raw.min(u32::from(u16::MAX)) as u16;
        Ok(apply_typed::<prop::ColSpan>(world, entity, span))
    }

    pub const APPLY_PROP: [ApplyPropFn; PropId::COUNT] = [
        apply_str_prop,             // 0: TextContent
        apply_image_source,         // 1: ImageSource
        apply_visible,              // 2: Visible
        apply_render_key,           // 3: RenderKey
        apply_transform,            // 4: Transform
        apply_scroll_offset,        // 5: ScrollOffset
        apply_text_path,            // 6: TextPath
        apply_progress_value,       // 7: ProgressValue
        apply_slider_value,         // 8: SliderValue
        apply_lazy_list_items,      // 9: LazyListItems
        apply_lazy_list_extent,     // 10: LazyListExtent
        apply_page,                 // 11: Page
        apply_page_transition,      // 12: PageTransition
        apply_switch_on,            // 13: SwitchOn
        apply_checkbox_checked,     // 14: CheckboxChecked
        apply_bg_color,             // 15: BackgroundColor
        apply_border_color,         // 16: BorderColor
        apply_border_width,         // 17: BorderWidth
        apply_text_color,           // 18: TextColor
        apply_font_size,            // 19: FontSize
        apply_direction,            // 20: Direction
        apply_padding,              // 21: Padding
        apply_row_gap,              // 22: RowGap
        apply_column_gap,           // 23: ColumnGap
        apply_width,                // 24: Width
        apply_min_width,            // 25: MinWidth
        apply_max_width,            // 26: MaxWidth
        apply_height,               // 27: Height
        apply_min_height,           // 28: MinHeight
        apply_max_height,           // 29: MaxHeight
        apply_left,                 // 30: Left
        apply_top,                  // 31: Top
        apply_paragraph,            // 32: Paragraph
        apply_button_normal_color,  // 33: ButtonNormalColor
        apply_class,                // 34: Class
        apply_font_family,          // 35: FontFamily
        apply_mirror_source,        // 36: MirrorSource
        apply_mirror_fade,          // 37: MirrorFade
        apply_interactive,          // 38: Interactive
        apply_border_radius,        // 39: BorderRadius
        apply_align_items,          // 40: AlignItems
        apply_justify_content,      // 41: JustifyContent
        apply_button_pressed_color, // 42: ButtonPressedColor
        apply_translate_x,
        apply_translate_y,
        apply_scale_x,
        apply_scale_y,
        apply_rotate_deg,
        apply_opacity,
        apply_origin,
        apply_tab_bar_count,
        apply_tab_bar_selected,
        apply_tab_bar_indicator_color,
        apply_tab_bar_indicator_height,
        apply_slider_min,
        apply_slider_max,
        apply_slider_track_color,
        apply_slider_fill_color,
        apply_slider_thumb_color,
        apply_checkbox_unchecked_color,
        apply_checkbox_checked_color,
        apply_switch_off_color,
        apply_switch_on_color,
        apply_icon_color,
        apply_icon_path,
        apply_image_composite_mode,
        apply_text_input_lines,
        apply_text_input_max_rows,
        apply_text_input_placeholder_color,
        apply_text_input_cursor_color,
        apply_text_input_focus_border_color,
        apply_text_input_selection_color,
        apply_text_input_preedit_underline_color,
        apply_progress_track_color,
        apply_progress_fill_color,
        apply_outline_color,
        apply_outline_width,
        apply_scrollbar_visibility,
        apply_text_spans,
        apply_image_mode,
        apply_image_nine_slice,
        apply_image_src_rect,
        apply_flex_wrap,
        apply_grow,
        apply_shrink,
        apply_position,
        apply_clip_children,
        apply_gap,
        apply_frame,
        apply_align_self,
        apply_right,
        apply_bottom,
        apply_inset,
        apply_aspect_ratio,
        apply_grid_columns,
        apply_grid_row_height,
        apply_col_span,
    ];

    /// Dispatch a dynamic property write through the constant `APPLY_PROP` jump table.
    pub fn apply_prop(
        world: &mut World,
        entity: Entity,
        prop: PropId,
        value: DynamicPropValue<'_>,
    ) -> Result<PropertyChange, PropDispatchError> {
        APPLY_PROP[prop as usize](world, entity, value)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/ui/property.rs"]
mod tests;
