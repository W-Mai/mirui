//! ECS capability metadata and the host field-access boundary.

use core::any::TypeId;
use mirui::anim::{TransformState, Transition};
use mirui::ecs::{Entity, World};
use mirui::types::Fixed;
use mirui::ui::layout::FlexDirection;
use mirui::ui::property::{PropertyChange, invalidate_for_change};
use mirui::ui::widgets::Text;
use mirui::ui::{
    ComputedRect, FontSize, InteractionState, OffscreenRender, Style, ThemedColor, UserState,
};

use crate::error::VmError;
use crate::format::ModuleView;
use crate::runtime::{ModuleId, VmLocalComponents, VmRuntime};
use crate::val::{ScratchBuf, TempArena, Val, ValTag};
use mirui_schema::color::ColorTokenId;
use mirui_schema::enchant::EnchantId;

pub const BUILTIN_COMP_BIT: u16 = 0x8000;
pub const MAX_QUERY_CURSORS: u8 = 8;
pub(crate) const MAX_QUERY_FILTERS: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    Bool,
    U32,
    Fixed,
    Color,
    Dimension,
    Enum,
    Str,
}

pub struct FieldDesc {
    pub name: &'static str,
    pub kind: FieldKind,
    pub writable: bool,
}

macro_rules! components {
    ($($name:ident = $ty:path => [$($field:literal : $kind:ident : $writable:literal),*]),+ $(,)?) => {
        #[repr(u8)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum BuiltinComp { $($name),+ }
        impl BuiltinComp {
            const ALL: &'static [Self] = &[$(Self::$name),+];

            pub fn from_wire(id: u16) -> Option<Self> {
                Self::ALL.get(usize::from(id.checked_sub(BUILTIN_COMP_BIT)?)).copied()
            }

            pub const fn wire(self) -> u16 { BUILTIN_COMP_BIT | self as u16 }

            pub fn named(name: &str) -> Option<Self> {
                match name { $(stringify!($name) => Some(Self::$name),)+ _ => None }
            }

            pub const fn fields(self) -> &'static [FieldDesc] {
                match self {
                    $(Self::$name => &[$(FieldDesc { name: $field, kind: FieldKind::$kind, writable: $writable }),*],)+
                }
            }

            pub(crate) fn type_id(self) -> TypeId {
                match self { $(Self::$name => TypeId::of::<$ty>()),+ }
            }
        }
    }
}
components! {
    Style = mirui::ui::Style => ["bg_color": Color: true, "border_color": Color: true, "border_width": Fixed: true, "border_radius": Fixed: true, "text_color": Color: true, "font_size": U32: true, "clip_children": Bool: true, "layout.left": Dimension: true, "layout.top": Dimension: true, "layout.width": Dimension: true, "layout.height": Dimension: true, "layout.min_width": Dimension: true, "layout.max_width": Dimension: true, "layout.min_height": Dimension: true, "layout.max_height": Dimension: true, "layout.grow": Fixed: true, "layout.shrink": Fixed: true, "layout.row_gap": Dimension: true, "layout.column_gap": Dimension: true, "layout.direction": U32: true],
    TransformState = mirui::anim::TransformState => ["tx": Fixed: true, "ty": Fixed: true, "sx": Fixed: true, "sy": Fixed: true, "rotate_deg": Fixed: true],
    OffscreenRender = mirui::ui::OffscreenRender => ["opacity": U32: true, "scale": Fixed: true],
    ComputedRect = mirui::ui::ComputedRect => ["0.x": Fixed: false, "0.y": Fixed: false, "0.w": Fixed: false, "0.h": Fixed: false],
    Text = mirui::ui::widgets::Text => ["content": Str: true, "0": Str: true],
    InteractionState = mirui::ui::InteractionState => ["": Enum: false],
    UserState = mirui::ui::UserState => ["": Enum: true],
    Hidden = mirui::ui::Hidden => [],
    IgnoreHitTest = mirui::ui::IgnoreHitTest => [],
    HitTarget = mirui::ui::HitTarget => [],
    Focusable = mirui::input::event::focus::Focusable => [],
    LayoutContainer = mirui::ui::LayoutContainer => [],
    InteractionFeedback = mirui::ui::InteractionFeedback => [],
    InputBlocked = mirui::input::event::InputBlocked => [],
    DropShadow = mirui::ui::widgets::DropShadow => [],
    BackgroundBlur = mirui::ui::widgets::BackgroundBlur => [],
    FollowBounds = mirui::ui::widgets::FollowBounds => [],
    WidgetTransform = mirui::ui::widgets::WidgetTransform => [],
    WidgetTransform3D = mirui::ui::widgets::WidgetTransform3D => [],
    TransformOrigin = mirui::ui::widgets::TransformOrigin => [],
}

pub const RESOURCE_NAMES: &[&str] = &["DeltaTimeMs", "WidgetRoot", "MotionPolicy", "FocusState"];

pub(crate) fn read_resource(world: &World, id: u16, mode: u8) -> Result<Val, VmError> {
    use mirui::anim::MotionPolicy;
    use mirui::ecs::DeltaTimeMs;
    use mirui::input::event::focus::FocusState;
    use mirui::ui::WidgetRoot;

    if mode != 0 {
        let present = match id {
            0 => world.resource::<DeltaTimeMs>().is_some(),
            1 => world.resource::<WidgetRoot>().is_some(),
            2 => world.resource::<MotionPolicy>().is_some(),
            3 => world.resource::<FocusState>().is_some(),
            _ => return Err(VmError::TypeMismatch),
        };
        if mode == 2 {
            return Ok(Val::bool(present));
        }
        if !present {
            return Ok(Val::NONE);
        }
    }

    Ok(match id {
        0 => Val::u32(u32::from(
            world.resource::<DeltaTimeMs>().map_or(0, |v| v.0),
        )),
        1 => world
            .resource::<WidgetRoot>()
            .map_or(Val::NONE, |v| Val::from_entity(v.0)),
        2 => Val::enum_val(
            0,
            u32::from(matches!(
                world.resource::<MotionPolicy>(),
                Some(MotionPolicy::Reduced)
            )),
        ),
        3 => world
            .resource::<FocusState>()
            .and_then(|v| v.focused)
            .map_or(Val::NONE, Val::from_entity),
        _ => return Err(VmError::TypeMismatch),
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

pub(crate) fn has_component(world: &World, module: ModuleId, entity: Entity, id: u16) -> bool {
    in_query_scope(world, module, entity)
        && match BuiltinComp::from_wire(id) {
            Some(comp) => world.has_type(entity, comp.type_id()),
            None => world
                .get::<VmLocalComponents>(entity)
                .is_some_and(|cs| cs.get(module, id).is_some()),
        }
}

fn read_color(value: &Option<ThemedColor>, view: ModuleView<'_>) -> Result<Val, VmError> {
    Ok(match value {
        None => Val::NONE,
        Some(ThemedColor::Raw(color)) => Val::color(*color),
        Some(ThemedColor::Token(token)) => {
            if let Some(id) = (0..ColorTokenId::COUNT).find_map(|raw| {
                (crate::val::builtin_token_from_u8(raw as u8).ok() == Some(*token))
                    .then(|| ColorTokenId::from_u16(raw as u16))
                    .flatten()
            }) {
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
    id: BuiltinComp,
    field: u8,
) -> Result<Val, VmError> {
    macro_rules! component {
        ($ty:ty) => {
            world.get::<$ty>(entity).ok_or(VmError::TypeMismatch)?
        };
    }
    Ok(match id {
        BuiltinComp::Text if field <= 1 => {
            let mirui::ui::widgets::TextContent::Plain(value) = component!(Text).content() else {
                return Err(VmError::TypeMismatch);
            };
            let offset =
                u16::try_from(rt.scratch.len()).map_err(|_| VmError::ScratchBufferOverflow)?;
            let length = u16::try_from(value.len()).map_err(|_| VmError::ScratchBufferOverflow)?;
            rt.scratch.push_str_bounded(value)?;
            Val::scratch_str(offset, length)
        }
        BuiltinComp::Style => {
            let c = component!(Style);
            match field {
                0 => read_color(&c.bg_color, view)?,
                1 => read_color(&c.border_color, view)?,
                2 => Val::fixed(c.border_width),
                3 => Val::fixed(c.border_radius),
                4 => read_color(&c.text_color, view)?,
                5 => match c.font_size {
                    FontSize::Inherit => Val::NONE,
                    FontSize::Native => Val::u32(0),
                    FontSize::Pixels(px) => Val::u32(u32::from(px)),
                },
                6 => Val::bool(c.clip_children),
                7 => Val::from_dimension(c.layout.left),
                8 => Val::from_dimension(c.layout.top),
                9 => Val::from_dimension(c.layout.width),
                10 => Val::from_dimension(c.layout.height),
                11 => Val::from_dimension(c.layout.min_width),
                12 => Val::from_dimension(c.layout.max_width),
                13 => Val::from_dimension(c.layout.min_height),
                14 => Val::from_dimension(c.layout.max_height),
                15 => Val::fixed(c.layout.grow),
                16 => Val::fixed(c.layout.shrink),
                17 => Val::from_dimension(c.layout.row_gap),
                18 => Val::from_dimension(c.layout.column_gap),
                19 => Val::u32(c.layout.direction as u32),
                _ => return Err(VmError::TypeMismatch),
            }
        }
        BuiltinComp::TransformState => {
            let c = component!(TransformState);
            match field {
                0 => Val::fixed(c.tx),
                1 => Val::fixed(c.ty),
                2 => Val::fixed(c.sx),
                3 => Val::fixed(c.sy),
                4 => Val::fixed(c.rotate_deg),
                _ => return Err(VmError::TypeMismatch),
            }
        }
        BuiltinComp::OffscreenRender => {
            let c = component!(OffscreenRender);
            match field {
                0 => Val::u32(u32::from(c.opacity)),
                1 => Val::fixed(c.scale),
                _ => return Err(VmError::TypeMismatch),
            }
        }
        BuiltinComp::ComputedRect => {
            let c = component!(ComputedRect);
            match field {
                0 => Val::fixed(c.0.x),
                1 => Val::fixed(c.0.y),
                2 => Val::fixed(c.0.w),
                3 => Val::fixed(c.0.h),
                _ => return Err(VmError::TypeMismatch),
            }
        }
        BuiltinComp::InteractionState => {
            let c = component!(InteractionState);
            match field {
                0 => Val::enum_val(0, *c as u32),
                _ => return Err(VmError::TypeMismatch),
            }
        }
        BuiltinComp::UserState => {
            let c = component!(UserState);
            match field {
                0 => Val::enum_val(0, *c as u32),
                _ => return Err(VmError::TypeMismatch),
            }
        }
        _ => return Err(VmError::TypeMismatch),
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn store_field(
    rt: &VmRuntime,
    world: &mut World,
    module: ModuleId,
    entity: Entity,
    view: ModuleView<'_>,
    id: BuiltinComp,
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
    macro_rules! component {
        ($ty:ty) => {
            world.get_mut::<$ty>(entity).ok_or(VmError::TypeMismatch)?
        };
    }
    let change = match id {
        BuiltinComp::Text if field <= 1 => {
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
        BuiltinComp::UserState if field == 0 => {
            *component!(UserState) = match value.enum_discriminant()? {
                0 => UserState::Disabled,
                1 => UserState::Errored,
                _ => return Err(VmError::TypeMismatch),
            };
            PropertyChange::Visual
        }
        BuiltinComp::Style => {
            let c = component!(Style);
            match field {
                0 => c.bg_color = color(value, view)?,
                1 => c.border_color = color(value, view)?,
                2 => c.border_width = value.as_fixed()?,
                3 => c.border_radius = value.as_fixed()?,
                4 => c.text_color = color(value, view)?,
                5 => {
                    c.font_size = if value.tag_enum() == Some(ValTag::None) {
                        FontSize::Inherit
                    } else {
                        match value.as_u32()? {
                            0 => FontSize::Native,
                            n => FontSize::Pixels(n.try_into().map_err(|_| VmError::TypeMismatch)?),
                        }
                    }
                }
                6 => c.clip_children = value.as_bool()?,
                7 => c.layout.left = value.as_dimension()?,
                8 => c.layout.top = value.as_dimension()?,
                9 => c.layout.width = value.as_dimension()?,
                10 => c.layout.height = value.as_dimension()?,
                11 => c.layout.min_width = value.as_dimension()?,
                12 => c.layout.max_width = value.as_dimension()?,
                13 => c.layout.min_height = value.as_dimension()?,
                14 => c.layout.max_height = value.as_dimension()?,
                15 => c.layout.grow = value.as_fixed()?,
                16 => c.layout.shrink = value.as_fixed()?,
                17 => c.layout.row_gap = value.as_dimension()?,
                18 => c.layout.column_gap = value.as_dimension()?,
                19 => {
                    c.layout.direction = match value.as_u32()? {
                        0 => FlexDirection::Row,
                        1 => FlexDirection::Column,
                        2 => FlexDirection::Stack,
                        _ => return Err(VmError::TypeMismatch),
                    }
                }
                _ => return Err(VmError::TypeMismatch),
            }
            if field == 5 || field >= 7 {
                PropertyChange::Layout
            } else {
                PropertyChange::Visual
            }
        }
        BuiltinComp::TransformState => {
            let mut c = *world
                .get::<TransformState>(entity)
                .ok_or(VmError::TypeMismatch)?;
            match field {
                0 => c.tx = value.as_fixed()?,
                1 => c.ty = value.as_fixed()?,
                2 => c.sx = value.as_fixed()?,
                3 => c.sy = value.as_fixed()?,
                4 => c.rotate_deg = value.as_fixed()?,
                _ => return Err(VmError::TypeMismatch),
            }
            c.apply(world, entity);
            return Ok(());
        }
        BuiltinComp::OffscreenRender => {
            let c = component!(OffscreenRender);
            match field {
                0 => {
                    c.opacity = value
                        .as_u32()?
                        .try_into()
                        .map_err(|_| VmError::TypeMismatch)?
                }
                1 => c.scale = value.as_fixed()?,
                _ => return Err(VmError::TypeMismatch),
            }
            PropertyChange::Visual
        }
        _ => return Err(VmError::TypeMismatch),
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
    }
    mirui::ui::attach_handlers_for(world, entity);
    mirui::ui::property::invalidate_for_change(
        world,
        entity,
        mirui::ui::property::PropertyChange::Layout,
    );
    Ok(())
}
