//! Host component and resource access for dynamic ECS queries.

use core::any::TypeId;
use mirui::anim::{TransformState, Transition};
use mirui::ecs::{Entity, World};
use mirui::types::Fixed;
use mirui::ui::dirty::Dirty;
use mirui::ui::property::{PropertyChange, invalidate_for_change};
use mirui::ui::widgets::{
    BackgroundBlur, Canvas, DropGlow, DropShadow, FollowBounds, TabBar, Text, TransformOrigin,
    WidgetTransform, WidgetTransform3D,
};
use mirui::ui::{
    ComputedRect, FontSize, InteractionState, OffscreenRender, Parent, Style, ThemedColor,
    UserState,
};

use crate::error::VmError;
use crate::format::ModuleView;
use crate::runtime::{ModuleId, VmLocalComponents, VmRuntime};
use crate::val::{ScratchBuf, TempArena, Val, ValTag, decode_wire};
use mirui_schema::color::ColorTokenId;
use mirui_schema::enchant::EnchantId;

use mirui_schema::ecs::{BuiltinCompId, BuiltinResId};

/// Host component type used by the query engine.
#[doc(hidden)]
pub fn component_type_id(id: BuiltinCompId) -> TypeId {
    match id {
        BuiltinCompId::Style => TypeId::of::<mirui::ui::Style>(),
        BuiltinCompId::TransformState => TypeId::of::<mirui::anim::TransformState>(),
        BuiltinCompId::OffscreenRender => TypeId::of::<mirui::ui::OffscreenRender>(),
        BuiltinCompId::ComputedRect => TypeId::of::<mirui::ui::ComputedRect>(),
        BuiltinCompId::Text => TypeId::of::<mirui::ui::widgets::Text>(),
        BuiltinCompId::InteractionState => TypeId::of::<mirui::ui::InteractionState>(),
        BuiltinCompId::UserState => TypeId::of::<mirui::ui::UserState>(),
        BuiltinCompId::Hidden => TypeId::of::<mirui::ui::Hidden>(),
        BuiltinCompId::IgnoreHitTest => TypeId::of::<mirui::ui::IgnoreHitTest>(),
        BuiltinCompId::HitTarget => TypeId::of::<mirui::ui::HitTarget>(),
        BuiltinCompId::Focusable => TypeId::of::<mirui::input::event::focus::Focusable>(),
        BuiltinCompId::LayoutContainer => TypeId::of::<mirui::ui::LayoutContainer>(),
        BuiltinCompId::InteractionFeedback => TypeId::of::<mirui::ui::InteractionFeedback>(),
        BuiltinCompId::InputBlocked => TypeId::of::<mirui::input::event::InputBlocked>(),
        BuiltinCompId::DropShadow => TypeId::of::<DropShadow>(),
        BuiltinCompId::DropGlow => TypeId::of::<DropGlow>(),
        BuiltinCompId::BackgroundBlur => TypeId::of::<BackgroundBlur>(),
        BuiltinCompId::FollowBounds => TypeId::of::<FollowBounds>(),
        BuiltinCompId::WidgetTransform => TypeId::of::<WidgetTransform>(),
        BuiltinCompId::WidgetTransform3D => TypeId::of::<WidgetTransform3D>(),
        BuiltinCompId::TransformOrigin => TypeId::of::<TransformOrigin>(),
        BuiltinCompId::ScrollOffset => TypeId::of::<mirui::input::event::scroll::ScrollOffset>(),
        BuiltinCompId::TabBar => TypeId::of::<TabBar>(),
        BuiltinCompId::Canvas => TypeId::of::<Canvas>(),
        BuiltinCompId::Parent => TypeId::of::<Parent>(),
        BuiltinCompId::Dirty => TypeId::of::<Dirty>(),
        BuiltinCompId::TextEditing => TypeId::of::<mirui::ui::widgets::text_editing::TextEditing>(),
    }
}

/// Read a built-in resource using the bytecode's required, optional, or presence mode.
#[doc(hidden)]
pub fn read_resource(world: &World, id: BuiltinResId, mode: u8) -> Result<Val, VmError> {
    use mirui::anim::MotionPolicy;
    use mirui::ecs::DeltaTimeMs;
    use mirui::input::event::focus::FocusState;
    use mirui::ui::{Theme, WidgetRoot};

    if mode != 0 {
        let present = match id {
            BuiltinResId::DeltaTimeMs => world.resource::<DeltaTimeMs>().is_some(),
            BuiltinResId::WidgetRoot => world.resource::<WidgetRoot>().is_some(),
            BuiltinResId::MotionPolicy => world.resource::<MotionPolicy>().is_some(),
            BuiltinResId::FocusState => world.resource::<FocusState>().is_some(),
            BuiltinResId::Theme => world.resource::<Theme>().is_some(),
        };
        if mode == 2 {
            return Ok(Val::bool(present));
        }
        if !present {
            return Ok(Val::NONE);
        }
    }

    Ok(match id {
        BuiltinResId::DeltaTimeMs => Val::u32(u32::from(
            world.resource::<DeltaTimeMs>().map_or(0, |v| v.0),
        )),
        BuiltinResId::WidgetRoot => world
            .resource::<WidgetRoot>()
            .map_or(Val::NONE, |v| Val::from_entity(v.0)),
        BuiltinResId::MotionPolicy => {
            let policy = world
                .resource::<MotionPolicy>()
                .copied()
                .unwrap_or_default();
            Val::enum_val(0, mirui_schema::state::MotionPolicy::from(policy) as u32)
        }
        BuiltinResId::FocusState => world
            .resource::<FocusState>()
            .and_then(|v| v.focused)
            .map_or(Val::NONE, Val::from_entity),
        BuiltinResId::Theme => Val::UNIT,
    })
}

pub(crate) fn in_query_scope(world: &World, module: ModuleId, entity: Entity) -> bool {
    world.is_alive(entity)
        && match world.get::<crate::runtime::VmEntityOwner>(entity) {
            Some(owner) => owner.0 == module,
            None => world
                .get::<VmLocalComponents>(entity)
                .is_some_and(|cs| cs.0.iter().any(|c| c.module_id == module)),
        }
}

pub(crate) fn has_component(
    world: &World,
    module: ModuleId,
    entity: Entity,
    id: u16,
    natives: &[Option<TypeId>],
) -> bool {
    in_query_scope(world, module, entity)
        && match BuiltinCompId::from_wire(id) {
            Some(comp) => world.has_type(entity, component_type_id(comp)),
            None => match native_component(id, natives) {
                Some(ty) => world.has_type(entity, ty),
                None => world
                    .get::<VmLocalComponents>(entity)
                    .is_some_and(|cs| cs.get(module, id).is_some()),
            },
        }
}

/// The native type a query operand in the described-component range names
/// (see [`mirui_schema::ecs::NATIVE_COMP_BIT`]).
pub(crate) fn native_component(id: u16, natives: &[Option<TypeId>]) -> Option<TypeId> {
    use mirui_schema::ecs::{BUILTIN_COMP_BIT, NATIVE_COMP_BIT};
    if id & BUILTIN_COMP_BIT != 0 || id & NATIVE_COMP_BIT == 0 {
        return None;
    }
    natives
        .get(usize::from(id & !NATIVE_COMP_BIT))
        .copied()
        .flatten()
}

/// The `ComponentQuery` types of a module's native imports.
pub(crate) fn module_natives(
    list: &[(ModuleId, alloc::vec::Vec<Option<TypeId>>)],
    module: ModuleId,
) -> &[Option<TypeId>] {
    list.iter()
        .find(|(id, _)| *id == module)
        .map_or(&[], |(_, types)| types)
}

fn read_color(value: &Option<ThemedColor>, view: ModuleView<'_>) -> Result<Val, VmError> {
    Ok(match value {
        None => Val::NONE,
        Some(ThemedColor::Raw(color)) => Val::color(*color),
        Some(ThemedColor::Token(token)) => {
            if let Ok(id) = ColorTokenId::try_from(*token) {
                Val::builtin_color_token(id)
            } else {
                let index = (0..view.string_count())
                    .find(|&index| {
                        view.get_str(index)
                            .is_some_and(|name| mirui::ui::ColorToken::custom(name) == *token)
                    })
                    .ok_or(VmError::TypeMismatch)?;
                Val::custom_color_token(index)
            }
        }
    })
}

pub(crate) fn load_field(
    rt: &mut VmRuntime,
    world: &World,
    entity: Entity,
    view: ModuleView<'_>,
    id: BuiltinCompId,
    field: u8,
) -> Result<Val, VmError> {
    let field = id
        .fields()
        .get(usize::from(field))
        .ok_or(VmError::TypeMismatch)?
        .name;
    macro_rules! component {
        ($ty:ty) => {
            world.get::<$ty>(entity).ok_or(VmError::TypeMismatch)?
        };
    }
    Ok(match id {
        BuiltinCompId::Text => {
            if field != "content" {
                return Err(VmError::TypeMismatch);
            }
            let value = component!(Text).resolve(None);
            let value: &str = &value;
            let offset =
                u16::try_from(rt.scratch.len()).map_err(|_| VmError::ScratchBufferOverflow)?;
            let length = u16::try_from(value.len()).map_err(|_| VmError::ScratchBufferOverflow)?;
            rt.scratch.push_str_bounded(value)?;
            Val::scratch_str(offset, length)
        }
        BuiltinCompId::Style => {
            let c = component!(Style);
            match field {
                "bg_color" => read_color(&c.bg_color, view)?,
                "border_color" => read_color(&c.border_color, view)?,
                "border_width" => Val::fixed(c.border_width),
                "border_radius" => Val::fixed(c.border_radius),
                "text_color" => read_color(&c.text_color, view)?,
                "font_size" => match c.font_size {
                    FontSize::Inherit => Val::NONE,
                    FontSize::Native => Val::u32(0),
                    FontSize::Pixels(px) => Val::u32(u32::from(px)),
                },
                "clip_children" => Val::bool(c.clip_children),
                "layout.left" => Val::from_dimension(c.layout.left),
                "layout.top" => Val::from_dimension(c.layout.top),
                "layout.width" => Val::from_dimension(c.layout.width),
                "layout.height" => Val::from_dimension(c.layout.height),
                "layout.min_width" => Val::from_dimension(c.layout.min_width),
                "layout.max_width" => Val::from_dimension(c.layout.max_width),
                "layout.min_height" => Val::from_dimension(c.layout.min_height),
                "layout.max_height" => Val::from_dimension(c.layout.max_height),
                "layout.grow" => Val::fixed(c.layout.grow),
                "layout.shrink" => Val::fixed(c.layout.shrink),
                "layout.row_gap" => Val::from_dimension(c.layout.row_gap),
                "layout.column_gap" => Val::from_dimension(c.layout.column_gap),
                "layout.direction" => Val::u32(c.layout.direction as u32),
                _ => return Err(VmError::TypeMismatch),
            }
        }
        BuiltinCompId::TransformState => {
            let c = component!(TransformState);
            match field {
                "tx" => Val::fixed(c.tx),
                "ty" => Val::fixed(c.ty),
                "sx" => Val::fixed(c.sx),
                "sy" => Val::fixed(c.sy),
                "rotate_deg" => Val::fixed(c.rotate_deg),
                _ => return Err(VmError::TypeMismatch),
            }
        }
        BuiltinCompId::OffscreenRender => {
            let c = component!(OffscreenRender);
            match field {
                "opacity" => Val::u32(u32::from(c.opacity)),
                "scale" => Val::fixed(c.scale),
                _ => return Err(VmError::TypeMismatch),
            }
        }
        BuiltinCompId::ComputedRect => {
            let c = component!(ComputedRect);
            match field {
                "0.x" => Val::fixed(c.0.x),
                "0.y" => Val::fixed(c.0.y),
                "0.w" => Val::fixed(c.0.w),
                "0.h" => Val::fixed(c.0.h),
                _ => return Err(VmError::TypeMismatch),
            }
        }
        BuiltinCompId::InteractionState => {
            let c = component!(InteractionState);
            match field {
                "" => Val::enum_val(0, *c as u32),
                _ => return Err(VmError::TypeMismatch),
            }
        }
        BuiltinCompId::UserState => {
            let c = component!(UserState);
            match field {
                "" => Val::enum_val(0, *c as u32),
                _ => return Err(VmError::TypeMismatch),
            }
        }
        BuiltinCompId::DropShadow => {
            let c = component!(DropShadow);
            match field {
                "blur_radius" => Val::fixed(c.blur_radius),
                "offset.0" => Val::fixed(c.offset.0),
                "offset.1" => Val::fixed(c.offset.1),
                "color" => read_color(&Some(c.color), view)?,
                "opacity" => Val::u32(u32::from(c.opacity)),
                _ => return Err(VmError::TypeMismatch),
            }
        }
        BuiltinCompId::DropGlow => {
            let c = component!(DropGlow);
            match field {
                "blur_radius" => Val::fixed(c.blur_radius),
                "color" => read_color(&Some(c.color), view)?,
                "opacity" => Val::u32(u32::from(c.opacity)),
                _ => return Err(VmError::TypeMismatch),
            }
        }
        BuiltinCompId::BackgroundBlur => {
            let c = component!(BackgroundBlur);
            match field {
                "radius" => Val::fixed(c.radius),
                "spread" => Val::fixed(c.spread),
                _ => return Err(VmError::TypeMismatch),
            }
        }
        BuiltinCompId::FollowBounds => {
            let c = component!(FollowBounds);
            match field {
                "target" => Val::from_entity(c.target),
                "outset" => Val::fixed(c.outset),
                "offset.x" => Val::fixed(c.offset.x),
                "offset.y" => Val::fixed(c.offset.y),
                _ => return Err(VmError::TypeMismatch),
            }
        }
        BuiltinCompId::WidgetTransform => {
            let c = component!(WidgetTransform);
            match field {
                "0" => rt.arena.alloc_transform(c.0)?,
                _ => return Err(VmError::TypeMismatch),
            }
        }
        BuiltinCompId::WidgetTransform3D => {
            let c = component!(WidgetTransform3D);
            match field {
                "0" => rt.arena.alloc_transform_3d(c.0)?,
                _ => return Err(VmError::TypeMismatch),
            }
        }
        BuiltinCompId::TransformOrigin => {
            let c = component!(TransformOrigin);
            match field {
                "x" => Val::fixed(c.x),
                "y" => Val::fixed(c.y),
                _ => return Err(VmError::TypeMismatch),
            }
        }
        BuiltinCompId::ScrollOffset => {
            let c = component!(mirui::input::event::scroll::ScrollOffset);
            match field {
                "x" => Val::fixed(c.x),
                "y" => Val::fixed(c.y),
                _ => return Err(VmError::TypeMismatch),
            }
        }
        BuiltinCompId::TabBar => {
            let c = component!(TabBar);
            match field {
                "selected" => Val::u32(u32::from(c.selected)),
                "count" => Val::u32(u32::from(c.count)),
                _ => return Err(VmError::TypeMismatch),
            }
        }
        BuiltinCompId::Parent => {
            let c = component!(Parent);
            match field {
                "0" => Val::from_entity(c.0),
                _ => return Err(VmError::TypeMismatch),
            }
        }
        BuiltinCompId::Hidden
        | BuiltinCompId::IgnoreHitTest
        | BuiltinCompId::HitTarget
        | BuiltinCompId::Focusable
        | BuiltinCompId::LayoutContainer
        | BuiltinCompId::InteractionFeedback
        | BuiltinCompId::InputBlocked
        | BuiltinCompId::Canvas
        | BuiltinCompId::Dirty
        | BuiltinCompId::TextEditing => return Err(VmError::TypeMismatch),
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn store_field(
    rt: &VmRuntime,
    world: &mut World,
    module: ModuleId,
    entity: Entity,
    view: ModuleView<'_>,
    id: BuiltinCompId,
    field: u8,
    value: Val,
) -> Result<(), VmError> {
    fn color(value: Val, view: ModuleView<'_>) -> Result<Option<ThemedColor>, VmError> {
        if value.tag_enum() == Some(ValTag::None) {
            Ok(None)
        } else {
            value.as_themed_color_with(|i| view.get_str(i)).map(Some)
        }
    }
    let field = id
        .fields()
        .get(usize::from(field))
        .filter(|field| field.writable)
        .ok_or(VmError::TypeMismatch)?
        .name;
    macro_rules! component {
        ($ty:ty) => {
            world.get_mut::<$ty>(entity).ok_or(VmError::TypeMismatch)?
        };
    }
    let change = match id {
        BuiltinCompId::Text => {
            if field != "content" {
                return Err(VmError::TypeMismatch);
            }
            let text = if let Ok(slot) = value.as_string_slot() {
                rt.string_get(module, slot)?
            } else {
                value.as_transient_str(view, &rt.scratch)?
            };
            if !component!(Text)
                .try_set_str(text)
                .map_err(|_| VmError::TypeMismatch)?
            {
                return Ok(());
            }
            PropertyChange::Layout
        }
        BuiltinCompId::UserState => {
            if !field.is_empty() {
                return Err(VmError::TypeMismatch);
            }
            *component!(UserState) = decode_wire(
                value.enum_discriminant()?,
                mirui_schema::state::UserState::from_u8,
            )?;
            PropertyChange::Visual
        }
        BuiltinCompId::Style => {
            let c = component!(Style);
            match field {
                "bg_color" => c.bg_color = color(value, view)?,
                "border_color" => c.border_color = color(value, view)?,
                "border_width" => c.border_width = value.as_fixed()?,
                "border_radius" => c.border_radius = value.as_fixed()?,
                "text_color" => c.text_color = color(value, view)?,
                "font_size" => {
                    c.font_size = if value.tag_enum() == Some(ValTag::None) {
                        FontSize::Inherit
                    } else {
                        match value.as_u32()? {
                            0 => FontSize::Native,
                            n => FontSize::Pixels(n.try_into().map_err(|_| VmError::TypeMismatch)?),
                        }
                    }
                }
                "clip_children" => c.clip_children = value.as_bool()?,
                "layout.left" => c.layout.left = value.as_dimension()?,
                "layout.top" => c.layout.top = value.as_dimension()?,
                "layout.width" => c.layout.width = value.as_dimension()?,
                "layout.height" => c.layout.height = value.as_dimension()?,
                "layout.min_width" => c.layout.min_width = value.as_dimension()?,
                "layout.max_width" => c.layout.max_width = value.as_dimension()?,
                "layout.min_height" => c.layout.min_height = value.as_dimension()?,
                "layout.max_height" => c.layout.max_height = value.as_dimension()?,
                "layout.grow" => c.layout.grow = value.as_fixed()?,
                "layout.shrink" => c.layout.shrink = value.as_fixed()?,
                "layout.row_gap" => c.layout.row_gap = value.as_dimension()?,
                "layout.column_gap" => c.layout.column_gap = value.as_dimension()?,
                "layout.direction" => {
                    c.layout.direction = decode_wire(
                        value.as_u32()?,
                        mirui_schema::layout::FlexDirection::from_u8,
                    )?
                }
                _ => return Err(VmError::TypeMismatch),
            }
            if field == "font_size" || field.starts_with("layout.") {
                PropertyChange::Layout
            } else {
                PropertyChange::Visual
            }
        }
        BuiltinCompId::TransformState => {
            let mut c = *world
                .get::<TransformState>(entity)
                .ok_or(VmError::TypeMismatch)?;
            match field {
                "tx" => c.tx = value.as_fixed()?,
                "ty" => c.ty = value.as_fixed()?,
                "sx" => c.sx = value.as_fixed()?,
                "sy" => c.sy = value.as_fixed()?,
                "rotate_deg" => c.rotate_deg = value.as_fixed()?,
                _ => return Err(VmError::TypeMismatch),
            }
            c.apply(world, entity);
            return Ok(());
        }
        BuiltinCompId::OffscreenRender => {
            let c = component!(OffscreenRender);
            match field {
                "opacity" => {
                    c.opacity = value
                        .as_u32()?
                        .try_into()
                        .map_err(|_| VmError::TypeMismatch)?
                }
                "scale" => c.scale = value.as_fixed()?,
                _ => return Err(VmError::TypeMismatch),
            }
            PropertyChange::Visual
        }
        BuiltinCompId::DropShadow => {
            let c = component!(DropShadow);
            match field {
                "blur_radius" => c.blur_radius = value.as_fixed()?,
                "offset.0" => c.offset.0 = value.as_fixed()?,
                "offset.1" => c.offset.1 = value.as_fixed()?,
                "color" => c.color = value.as_themed_color_with(|i| view.get_str(i))?,
                "opacity" => {
                    c.opacity = value
                        .as_u32()?
                        .try_into()
                        .map_err(|_| VmError::TypeMismatch)?
                }
                _ => return Err(VmError::TypeMismatch),
            }
            PropertyChange::Visual
        }
        BuiltinCompId::DropGlow => {
            let c = component!(DropGlow);
            match field {
                "blur_radius" => c.blur_radius = value.as_fixed()?,
                "color" => c.color = value.as_themed_color_with(|i| view.get_str(i))?,
                "opacity" => {
                    c.opacity = value
                        .as_u32()?
                        .try_into()
                        .map_err(|_| VmError::TypeMismatch)?
                }
                _ => return Err(VmError::TypeMismatch),
            }
            PropertyChange::Visual
        }
        BuiltinCompId::BackgroundBlur => {
            let c = component!(BackgroundBlur);
            match field {
                "radius" => c.radius = value.as_fixed()?,
                "spread" => c.spread = value.as_fixed()?,
                _ => return Err(VmError::TypeMismatch),
            }
            PropertyChange::Visual
        }
        BuiltinCompId::FollowBounds => {
            let c = component!(FollowBounds);
            match field {
                "target" => {
                    let target = value.as_entity().ok_or(VmError::TypeMismatch)?;
                    c.target = target;
                }
                "outset" => c.outset = value.as_fixed()?,
                "offset.x" => c.offset.x = value.as_fixed()?,
                "offset.y" => c.offset.y = value.as_fixed()?,
                _ => return Err(VmError::TypeMismatch),
            }
            PropertyChange::Layout
        }
        BuiltinCompId::WidgetTransform => {
            let t = value.as_transform(view, &rt.arena)?;
            let c = component!(WidgetTransform);
            match field {
                "0" => c.0 = t,
                _ => return Err(VmError::TypeMismatch),
            }
            PropertyChange::Visual
        }
        BuiltinCompId::WidgetTransform3D => {
            let t = value.as_transform_3d(view, &rt.arena)?;
            let c = component!(WidgetTransform3D);
            match field {
                "0" => c.0 = t,
                _ => return Err(VmError::TypeMismatch),
            }
            PropertyChange::Layout
        }
        BuiltinCompId::TransformOrigin => {
            let c = component!(TransformOrigin);
            match field {
                "x" => c.x = value.as_fixed()?,
                "y" => c.y = value.as_fixed()?,
                _ => return Err(VmError::TypeMismatch),
            }
            PropertyChange::Visual
        }
        BuiltinCompId::ScrollOffset => {
            let c = component!(mirui::input::event::scroll::ScrollOffset);
            match field {
                "x" => c.x = value.as_fixed()?,
                "y" => c.y = value.as_fixed()?,
                _ => return Err(VmError::TypeMismatch),
            }
            PropertyChange::Visual
        }
        BuiltinCompId::TabBar => {
            let c = component!(TabBar);
            match field {
                "selected" => {
                    c.selected = value
                        .as_u32()?
                        .try_into()
                        .map_err(|_| VmError::TypeMismatch)?
                }
                "count" => {
                    c.count = value
                        .as_u32()?
                        .try_into()
                        .map_err(|_| VmError::TypeMismatch)?
                }
                _ => return Err(VmError::TypeMismatch),
            }
            PropertyChange::Visual
        }
        BuiltinCompId::ComputedRect
        | BuiltinCompId::InteractionState
        | BuiltinCompId::Hidden
        | BuiltinCompId::IgnoreHitTest
        | BuiltinCompId::HitTarget
        | BuiltinCompId::Focusable
        | BuiltinCompId::LayoutContainer
        | BuiltinCompId::InteractionFeedback
        | BuiltinCompId::InputBlocked
        | BuiltinCompId::Canvas
        | BuiltinCompId::Parent
        | BuiltinCompId::Dirty
        | BuiltinCompId::TextEditing => return Err(VmError::TypeMismatch),
    };
    invalidate_for_change(world, entity, change);
    Ok(())
}

pub(crate) fn validate_builtin_enchant_args(
    id: u16,
    args: &[Val],
    view: ModuleView<'_>,
    arena: &TempArena,
    scratch: &ScratchBuf,
) -> Result<(), VmError> {
    use mirui_schema::prop::PropValueKind as Kind;

    let Some(desc) = mirui_schema::enchant::enchant_by_id(id) else {
        return Ok(());
    };
    if desc.args.len() != args.len() {
        return Err(VmError::TypeMismatch);
    }
    for (arg, &value) in desc.args.iter().zip(args) {
        if arg.optional && value.is_none() {
            continue;
        }
        match arg.kind {
            Kind::Bool => {
                value.as_bool()?;
            }
            Kind::Fixed => {
                value.as_fixed()?;
            }
            Kind::U8 => {
                byte(value)?;
            }
            Kind::Str => {
                value.as_transient_str(view, scratch)?;
            }
            Kind::Entity => {
                if value.as_entity().is_none() {
                    value.as_transient_str(view, scratch)?;
                }
            }
            Kind::ThemedColor => {
                value.as_themed_color_with(|idx| view.get_str(idx))?;
            }
            Kind::Transform => {
                value.as_transform(view, arena)?;
            }
            Kind::Transform3D => {
                value.as_transform_3d(view, arena)?;
            }
            Kind::Transition => {
                transition(value)?;
            }
            Kind::Enum => {
                let count = match EnchantId::from_u16(id) {
                    Some(EnchantId::UserState | EnchantId::PointerFocus) => 2,
                    Some(EnchantId::ScrollConfig) => 3,
                    Some(EnchantId::TouchAction) => 4,
                    _ => return Err(VmError::TypeMismatch),
                };
                if value.enum_discriminant().or_else(|_| value.as_u32())? >= count {
                    return Err(VmError::TypeMismatch);
                }
            }
            _ => return Err(VmError::TypeMismatch),
        }
    }
    if id == EnchantId::OffscreenRender as u16 && args[0].as_fixed()? <= Fixed::ZERO {
        return Err(VmError::TypeMismatch);
    }
    Ok(())
}

pub(crate) fn byte(val: Val) -> Result<u8, VmError> {
    u8::try_from(val.as_u32()?).map_err(|_| VmError::TypeMismatch)
}

pub(crate) fn transition(val: Val) -> Result<Option<Transition>, VmError> {
    if val.is_none() {
        Ok(None)
    } else {
        val.as_transition().map(Some)
    }
}

/// Remove a schema-whitelisted built-in enchant from a module-owned widget.
pub(crate) fn remove_enchant(world: &mut World, entity: Entity, id: u16) -> Result<(), VmError> {
    use mirui::input::event::{
        InputBlocked,
        focus::{Focusable, PointerFocus},
        scroll::{ScrollConfig, ScrollOffset, TouchAction},
    };
    use mirui::ui::property::{Property, prop::Visible};
    use mirui::ui::widgets::{
        BackgroundBlur, DropGlow, DropShadow, FollowBounds, Placeholder, TabContent,
        TransformOrigin, WidgetTransform, WidgetTransform3D, mirror::MirrorOf,
        temporal_mix::TemporalMix,
    };
    use mirui::ui::{
        HitTarget, IgnoreHitTest, InteractionFeedback, LayoutContainer, RespectSafeArea,
    };

    match EnchantId::from_u16(id).ok_or(VmError::TypeMismatch)? {
        EnchantId::Hidden => {
            Visible::apply(world, entity, true);
        }
        EnchantId::OffscreenRender => {
            world.remove::<OffscreenRender>(entity);
            mirui::ui::offscreen::reconcile_texture_outputs(world);
        }
        EnchantId::IgnoreHitTest => {
            world.remove::<IgnoreHitTest>(entity);
        }
        EnchantId::HitTarget => {
            world.remove::<HitTarget>(entity);
        }
        EnchantId::RespectSafeArea => {
            world.remove::<RespectSafeArea>(entity);
        }
        EnchantId::Focusable => {
            world.remove::<Focusable>(entity);
        }
        EnchantId::PointerFocus => {
            world.remove::<PointerFocus>(entity);
        }
        EnchantId::UserState => {
            world.remove::<UserState>(entity);
        }
        EnchantId::TouchAction => {
            world.remove::<TouchAction>(entity);
        }
        EnchantId::TransformOrigin => {
            world.remove::<TransformOrigin>(entity);
        }
        EnchantId::Text => {
            world.remove::<Text>(entity);
        }
        EnchantId::Placeholder => {
            world.remove::<Placeholder>(entity);
        }
        EnchantId::DropShadow => {
            world.remove::<DropShadow>(entity);
        }
        EnchantId::BackgroundBlur => {
            world.remove::<BackgroundBlur>(entity);
        }
        EnchantId::FollowBounds => {
            world.remove::<FollowBounds>(entity);
        }
        EnchantId::MirrorOf => {
            world.remove::<MirrorOf>(entity);
        }
        EnchantId::TemporalMix => {
            world.remove::<TemporalMix>(entity);
        }
        EnchantId::LayoutContainer => {
            world.remove::<LayoutContainer>(entity);
        }
        EnchantId::DropGlow => {
            world.remove::<DropGlow>(entity);
        }
        EnchantId::InteractionFeedback => {
            world.remove::<InteractionFeedback>(entity);
        }
        EnchantId::InputBlocked => {
            world.remove::<InputBlocked>(entity);
        }
        EnchantId::TabContent => {
            world.remove::<TabContent>(entity);
        }
        EnchantId::ScrollConfig => {
            world.remove::<ScrollConfig>(entity);
        }
        EnchantId::ScrollOffset => {
            world.remove::<ScrollOffset>(entity);
        }
        EnchantId::WidgetTransform => {
            world.remove::<WidgetTransform>(entity);
        }
        EnchantId::WidgetTransform3D => {
            world.remove::<WidgetTransform3D>(entity);
        }
        EnchantId::Dirty => {
            world.remove::<Dirty>(entity);
        }
    }
    mirui::ui::attach_handlers_for(world, entity);
    mirui::ui::property::invalidate_for_change(
        world,
        entity,
        mirui::ui::property::PropertyChange::Layout,
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::{ModuleBuilder, VerifyLimits, verify_module};
    use mirui::types::Rect;
    use mirui_schema::ecs::BUILTIN_ECS_COMPS;

    #[test]
    fn every_declared_field_has_the_expected_bridge_access() {
        let bytes = ModuleBuilder::new().encode();
        let view = verify_module(&bytes, &VerifyLimits::default()).unwrap();
        let mut runtime = VmRuntime::new();
        let mut world = World::new();
        let entity = world.spawn_empty();
        let module = ModuleId(0);
        world.insert(entity, Style::default());
        world.insert(entity, TransformState::default());
        world.insert(entity, OffscreenRender::default());
        world.insert(entity, ComputedRect(Rect::ZERO));
        world.insert(entity, Text::new("label"));
        world.insert(entity, InteractionState::Hovered);
        world.insert(entity, UserState::Disabled);
        world.insert(entity, DropShadow::new(entity));
        world.insert(entity, DropGlow::new(entity));
        world.insert(entity, BackgroundBlur::new(Fixed::from_int(4)));
        world.insert(entity, FollowBounds::new(entity));
        world.insert(entity, WidgetTransform(mirui::types::Transform::IDENTITY));
        world.insert(
            entity,
            WidgetTransform3D(mirui::types::Transform3D::IDENTITY),
        );
        world.insert(entity, TransformOrigin::CENTRE);
        world.insert(entity, mirui::input::event::scroll::ScrollOffset::default());
        world.insert(entity, TabBar::new(3));
        world.insert(entity, Parent(entity));

        for desc in BUILTIN_ECS_COMPS {
            for (index, field) in desc.fields.iter().enumerate() {
                let index = u8::try_from(index).unwrap();
                let value = load_field(&mut runtime, &world, entity, view, desc.id, index)
                    .unwrap_or_else(|err| {
                        panic!("cannot read {}::{}: {err:?}", desc.name, field.name)
                    });
                let result = store_field(
                    &runtime, &mut world, module, entity, view, desc.id, index, value,
                );
                assert_eq!(
                    result,
                    if field.writable {
                        Ok(())
                    } else {
                        Err(VmError::TypeMismatch)
                    },
                    "{}::{}",
                    desc.name,
                    field.name,
                );
            }
            let past_end = u8::try_from(desc.fields.len()).unwrap();
            assert!(matches!(
                load_field(&mut runtime, &world, entity, view, desc.id, past_end),
                Err(VmError::TypeMismatch)
            ));
        }
    }
}
