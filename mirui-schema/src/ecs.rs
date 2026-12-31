//! Built-in components and resources available to dynamic ECS queries.

pub const BUILTIN_COMP_BIT: u16 = 0x8000;
/// A query operand `NATIVE_COMP_BIT | i` names the described component whose
/// `ComponentQuery` callable is the module's native import `i`; module-local
/// component IDs stay below it.
pub const NATIVE_COMP_BIT: u16 = 0x4000;
pub const MAX_QUERY_CURSORS: u8 = 8;
pub const MAX_QUERY_FILTERS: usize = 16;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EcsFieldKind {
    Bool,
    U32,
    Fixed,
    Color,
    Dimension,
    Enum,
    Str,
    Entity,
    Transform,
    Transform3D,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EcsFieldDesc {
    pub name: &'static str,
    pub kind: EcsFieldKind,
    pub writable: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct BuiltinCompDesc {
    pub id: BuiltinCompId,
    pub name: &'static str,
    pub fields: &'static [EcsFieldDesc],
}

macro_rules! ecs_comp_table {
    ($($name:ident => [$($field:literal : $kind:ident : $writable:literal),* $(,)?]),+ $(,)?) => {
        // Scheduler descriptors store untagged component IDs in a byte.
        #[repr(u8)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum BuiltinCompId { $($name),+ }

        pub const BUILTIN_ECS_COMPS: &[BuiltinCompDesc] = &[
            $(BuiltinCompDesc {
                id: BuiltinCompId::$name,
                name: stringify!($name),
                fields: &[$(EcsFieldDesc {
                    name: $field,
                    kind: EcsFieldKind::$kind,
                    writable: $writable,
                }),*],
            }),+
        ];

        impl BuiltinCompId {
            pub const COUNT: usize = BUILTIN_ECS_COMPS.len();

            pub const fn from_u16(raw: u16) -> Option<Self> {
                if (raw as usize) < Self::COUNT {
                    Some(BUILTIN_ECS_COMPS[raw as usize].id)
                } else {
                    None
                }
            }

            pub const fn from_wire(raw: u16) -> Option<Self> {
                if raw & BUILTIN_COMP_BIT == 0 {
                    return None;
                }
                Self::from_u16(raw & !BUILTIN_COMP_BIT)
            }

            pub const fn wire(self) -> u16 {
                BUILTIN_COMP_BIT | self as u16
            }

            pub fn named(name: &str) -> Option<Self> {
                match name { $(stringify!($name) => Some(Self::$name),)+ _ => None }
            }

            pub const fn name(self) -> &'static str {
                BUILTIN_ECS_COMPS[self as usize].name
            }

            pub const fn fields(self) -> &'static [EcsFieldDesc] {
                BUILTIN_ECS_COMPS[self as usize].fields
            }
        }
    };
}

ecs_comp_table! {
    Style => [
        "bg_color": Color: true,
        "border_color": Color: true,
        "border_width": Fixed: true,
        "border_radius": Fixed: true,
        "text_color": Color: true,
        "font_size": U32: true,
        "clip_children": Bool: true,
        "layout.left": Dimension: true,
        "layout.right": Dimension: true,
        "layout.top": Dimension: true,
        "layout.bottom": Dimension: true,
        "layout.width": Dimension: true,
        "layout.height": Dimension: true,
        "layout.min_width": Dimension: true,
        "layout.max_width": Dimension: true,
        "layout.min_height": Dimension: true,
        "layout.max_height": Dimension: true,
        "layout.grow": Fixed: true,
        "layout.shrink": Fixed: true,
        "layout.row_gap": Dimension: true,
        "layout.column_gap": Dimension: true,
        "layout.direction": U32: true,
    ],
    TransformState => [
        "tx": Fixed: true,
        "ty": Fixed: true,
        "sx": Fixed: true,
        "sy": Fixed: true,
        "rotate_deg": Fixed: true,
    ],
    NodeOpacity => [
        "0": U32: true,
    ],
    Outline => [
        "color": Color: true,
        "width": Fixed: true,
    ],
    AspectRatio => [
        "ratio": Fixed: true,
    ],
    OffscreenRender => [
        "scale": Fixed: true,
    ],
    ComputedRect => [
        "0.x": Fixed: false,
        "0.y": Fixed: false,
        "0.w": Fixed: false,
        "0.h": Fixed: false,
    ],
    Text => ["content": Str: true],
    InteractionState => ["": Enum: false],
    UserState => ["": Enum: true],
    Hidden => [],
    IgnoreHitTest => [],
    HitTarget => [],
    Focusable => [],
    InteractionFeedback => [],
    InputBlocked => [],
    DropShadow => [
        "blur_radius": Fixed: true,
        "offset.0": Fixed: true,
        "offset.1": Fixed: true,
        "color": Color: true,
        "opacity": U32: true,
    ],
    DropGlow => [
        "blur_radius": Fixed: true,
        "color": Color: true,
        "opacity": U32: true,
    ],
    BackgroundBlur => [
        "radius": Fixed: true,
        "spread": Fixed: true,
    ],
    FollowBounds => [
        "target": Entity: true,
        "outset": Fixed: true,
        "offset.x": Fixed: true,
        "offset.y": Fixed: true,
    ],
    WidgetTransform => [
        "0": Transform: true,
    ],
    WidgetTransform3D => [
        "0": Transform3D: true,
    ],
    TransformOrigin => [
        "x": Fixed: true,
        "y": Fixed: true,
    ],
    ScrollOffset => [
        "x": Fixed: true,
        "y": Fixed: true,
    ],
    TabBar => [
        "selected": U32: true,
        "count": U32: true,
    ],
    Canvas => [],
    Parent => [
        "0": Entity: false,
    ],
    Dirty => [],
    TextEditing => [],
}

macro_rules! ecs_res_table {
    ($($name:ident),+ $(,)?) => {
        #[repr(u16)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum BuiltinResId { $($name),+ }

        pub const BUILTIN_ECS_RESOURCES: &[(BuiltinResId, &str)] = &[
            $((BuiltinResId::$name, stringify!($name))),+
        ];

        impl BuiltinResId {
            pub const COUNT: usize = BUILTIN_ECS_RESOURCES.len();

            pub const fn from_u16(raw: u16) -> Option<Self> {
                if (raw as usize) < Self::COUNT {
                    Some(BUILTIN_ECS_RESOURCES[raw as usize].0)
                } else {
                    None
                }
            }

            pub fn named(name: &str) -> Option<Self> {
                match name { $(stringify!($name) => Some(Self::$name),)+ _ => None }
            }

            pub const fn name(self) -> &'static str {
                BUILTIN_ECS_RESOURCES[self as usize].1
            }
        }
    };
}

ecs_res_table! {
    DeltaTimeMs,
    WidgetRoot,
    MotionPolicy,
    FocusState,
    Theme,
}

/// Find a built-in component by its declared name.
pub fn ecs_comp_by_name(name: &str) -> Option<&'static BuiltinCompDesc> {
    ecs_comp_by_id(BuiltinCompId::named(name)? as u16)
}

/// Find a built-in component by its untagged ID.
pub const fn ecs_comp_by_id(id: u16) -> Option<&'static BuiltinCompDesc> {
    if (id as usize) < BUILTIN_ECS_COMPS.len() {
        Some(&BUILTIN_ECS_COMPS[id as usize])
    } else {
        None
    }
}

/// Find a built-in resource ID by its declared name.
pub fn ecs_res_by_name(name: &str) -> Option<BuiltinResId> {
    BuiltinResId::named(name)
}

/// Find the declared name of a built-in resource by ID.
pub const fn ecs_res_by_id(id: u16) -> Option<&'static str> {
    match BuiltinResId::from_u16(id) {
        Some(resource) => Some(resource.name()),
        None => None,
    }
}
