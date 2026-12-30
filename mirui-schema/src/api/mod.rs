//! Native API descriptions shared by the dynamic-module compiler and the VM.
//!
//! One [`ApiDescription`] describes everything a crate exposes to dynamic
//! modules: value types, methods, free functions, resources, `commands`
//! methods, events, widgets, components, exported models and exported
//! composes. `mirui` itself is the description with namespace `mirui`;
//! extensions publish their own descriptions with the same types.
//!
//! Descriptions are `'static` data produced by the `#[mirui::api]`
//! annotation. Every callable entry (method, function, constant getter,
//! resource accessor, prop applier, …) receives a local ID from its position
//! in [`ApiDescription::callables`]; the VM links `(namespace, local ID)` to a
//! runtime thunk index when a module loads.

mod catalog;
mod fingerprint;
mod policy;
pub mod wire;

#[cfg(feature = "alloc")]
pub use catalog::ConstNative;
pub use catalog::{
    ApiCatalog, ApiPath, CallableRef, Callables, CatalogEntry, RawSlot, SliceCatalog, prop_inner,
    split_path,
};
pub use fingerprint::description_fingerprint;
pub use policy::{Access, CallPolicy, NativeBinding};

use crate::widget::DefaultStyle;

/// Wire version of the description format and of the generated thunk ABI.
pub const API_FORMAT_VERSION: u16 = 2;

/// Reference to a type from a signature, a field, or a payload.
///
/// Language types have fixed encodings; native types are referenced by
/// `(namespace, name)` so that descriptions can refer to each other's types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TyRef {
    Unit,
    Bool,
    Char,
    I8,
    I16,
    I32,
    I64,
    Isize,
    U8,
    U16,
    U32,
    U64,
    Usize,
    F32,
    F64,
    /// `&str`.
    Str,
    /// `String`.
    String,
    /// A native type described by some [`ApiDescription`].
    Named(TypePath),
    Option(&'static TyRef),
    Result(&'static TyRef, &'static TyRef),
    Tuple(&'static [TyRef]),
    Array(&'static TyRef, u32),
    /// `[T]`, unsized: a slice parameter is `Ref(&Slice(T))` or
    /// `RefMut(&Slice(T))`, a reference and a length slot.
    Slice(&'static TyRef),
    Ref(&'static TyRef),
    RefMut(&'static TyRef),
    Vec(&'static TyRef),
    /// `mirui::core::BoundedVec<T, N>`.
    BoundedVec(&'static TyRef, u32),
    FnPtr(&'static [TyRef], &'static TyRef),
    /// A non-escaping closure argument (`impl FnOnce(A..) -> R` or `FnMut`):
    /// the callee calls it back during the call and never keeps it. Two
    /// slots in the VM: the lifted function and its captured environment.
    /// The callee passes a `&T` argument (other than `&str`) as a copy of
    /// the `T`, which the closure borrows.
    Closure(&'static [TyRef], &'static TyRef),
    /// The method's `n`th type parameter, fixed by each call site (the
    /// return type of a closure argument, for example).
    Generic(u8),
    /// An `impl Into<T>` parameter: the callee receives a `T`, and a caller
    /// may pass any type with a `From` conversion into `T` the API
    /// describes, converted before the call.
    Into(&'static TyRef),
    /// The `n`th erased type parameter of the callable
    /// ([`FnDesc::erased`]), such as the route `R` of `set_page::<R>`,
    /// fixed by each call. The native side runs one erased instantiation
    /// for every argument; see [`ParamKind`].
    Param(u8),
    /// An `impl IntoIterator<Item = T>` parameter, or a type parameter
    /// bounded only by it: a caller passes an array or a `Vec` of `T` by
    /// value. It crosses as a slice (a reference and a length slot), and
    /// the callee receives the elements as a `Vec<T>`.
    IntoIter(&'static TyRef),
    /// `Cow<'static, [T]>`: an enum of the calling code, `Borrowed` (tag 0)
    /// with a `&'static [T]` constant's reference and length slots, or
    /// `Owned` (tag 1) with a `Vec<T>` slot and an unused one. Three slots.
    Cow(&'static TyRef),
}

/// `(namespace, name)` of a native type, plus generic arguments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TypePath {
    pub namespace: &'static str,
    pub name: &'static str,
    pub args: &'static [TyRef],
}

impl TypePath {
    pub const fn new(namespace: &'static str, name: &'static str) -> Self {
        Self {
            namespace,
            name,
            args: &[],
        }
    }
}

/// Capability bits a callable needs. The VM grants World access per call
/// from these bits; a callable without bits is pure.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Caps(pub u8);

impl Caps {
    pub const PURE: Self = Self(0);
    pub const READ_WORLD: Self = Self(1 << 0);
    pub const WRITE_WORLD: Self = Self(1 << 1);
    pub const IO: Self = Self(1 << 2);
    /// Stages commands in the callback's command queue.
    pub const COMMANDS: Self = Self(1 << 3);
    pub const ALL: Self = Self(0x0f);

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub const fn is_pure(self) -> bool {
        self.0 == 0
    }
}

/// Metadata flags on a described field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FieldFlags(pub u8);

impl FieldFlags {
    pub const NONE: Self = Self(0);
    /// Field is annotated with `#[observe]` on a model.
    pub const OBSERVED: Self = Self(1 << 0);
    /// Field is a nested `model!(owned Child)` child model.
    pub const OWNED_CHILD: Self = Self(1 << 1);

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FieldDesc {
    /// The field's name; `#name` for a field private to its crate, which
    /// crosses with the value but which no code outside the crate names.
    pub name: &'static str,
    pub ty: TyRef,
    pub flags: FieldFlags,
}

impl FieldDesc {
    pub const fn new(name: &'static str, ty: TyRef) -> Self {
        Self {
            name,
            ty,
            flags: FieldFlags::NONE,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VariantDesc {
    pub name: &'static str,
    /// Explicit or implicit discriminant (used by `as` casts). The slot tag is
    /// always the declaration index.
    pub discriminant: i64,
    pub shape: Shape,
    pub fields: &'static [FieldDesc],
}

/// Field syntax of a struct or variant.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    Named = 0,
    Tuple = 1,
    Unit = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TypeKind {
    Struct {
        shape: Shape,
        fields: &'static [FieldDesc],
    },
    Enum {
        variants: &'static [VariantDesc],
    },
    /// Handle the VM moves without looking inside; `slots` wide.
    Opaque {
        slots: u16,
    },
    /// Value packed into `slots` slots (`Color`); fields are read and
    /// written through the `field` / `set_field` callables of its impl.
    Packed {
        slots: u16,
        fields: &'static [FieldDesc],
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TypeDesc {
    pub name: &'static str,
    /// Generic parameters (`Signal<T>` → `[T]`).
    pub generics: &'static [TypeParamDesc],
    pub kind: TypeKind,
    /// Standard traits implemented by the native type.
    pub derives: Derives,
}

/// A type parameter of a described generic type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TypeParamDesc {
    pub name: &'static str,
    pub kind: ParamKind,
}

/// What a type argument must be for the parameter's erased instantiation:
/// the native side holds every argument in one erased form, so typed code
/// may fill the parameter with a type of its own module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ParamKind {
    /// A plain value of at most [`MAX_ERASED_SLOTS`] slots, without strings,
    /// vectors or handles inside; `eq` / `ord` when the parameter is bound
    /// by `PartialEq` / `Ord`, which the argument must then derive.
    Value { eq: bool, ord: bool },
    /// A model; it crosses as its one-slot handle.
    Model,
}

/// Slots of an erased value argument: every value of a [`ParamKind::Value`]
/// parameter crosses in this many slots, padded.
pub const MAX_ERASED_SLOTS: u16 = 8;

/// Bit set of standard traits relevant to the front end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Derives(pub u16);

impl Derives {
    pub const NONE: Self = Self(0);
    pub const CLONE: Self = Self(1 << 0);
    pub const COPY: Self = Self(1 << 1);
    pub const PARTIAL_EQ: Self = Self(1 << 2);
    pub const EQ: Self = Self(1 << 3);
    pub const PARTIAL_ORD: Self = Self(1 << 4);
    pub const ORD: Self = Self(1 << 5);
    pub const DEFAULT: Self = Self(1 << 6);
    pub const DEBUG: Self = Self(1 << 7);
    pub const HASH: Self = Self(1 << 8);

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Receiver {
    /// Associated or free function.
    None = 0,
    Value = 1,
    Ref = 2,
    RefMut = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ParamDesc {
    pub name: &'static str,
    pub ty: TyRef,
}

/// Function, method, associated function, or `commands` method.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FnDesc {
    pub name: &'static str,
    pub receiver: Receiver,
    /// Parameters after the receiver.
    pub params: &'static [ParamDesc],
    pub ret: TyRef,
    pub caps: Caps,
    pub is_const: bool,
    /// Type parameters of the native callable that every module type
    /// fills through one erased instantiation; [`TyRef::Param`]`(i)` in the
    /// signature names the `i`th. A method of a generic type lists the
    /// type's parameters here.
    pub erased: &'static [TypeParamDesc],
}

/// Associated or module-level constant; its value is read through a
/// zero-argument callable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ConstDesc {
    pub name: &'static str,
    /// For a `const`, the value's type. For a `static`, `Ref(T)`: the
    /// callable yields the static's address, the value of `&STATIC`.
    pub ty: TyRef,
    pub is_static: bool,
}

/// A public re-export: `path` (e.g. `"prelude::SNAPPY"`) names the item or
/// module described at `target` (e.g. `"anim::SNAPPY"`). `path` is inside
/// this description's crate and `target` inside the crate of `namespace`,
/// both without the crate name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AliasDesc {
    pub path: &'static str,
    /// The description `target` is in: `None` for this one, or another
    /// namespace (`Some("mirx")` for `mirui::render::scene::MirxColor`,
    /// which re-exports `mirx::types::Color`).
    pub namespace: Option<&'static str>,
    pub target: &'static str,
}

/// A public `type` alias: `module::name` names `target`. A generic alias
/// lists its type parameters in `params`, and `TyRef::Generic(i)` in
/// `target` stands for `params[i]`: `type LruCache<K, V> = Cache<K, V, ..>`
/// has `params: ["K", "V"]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TypeAliasDesc {
    /// Defining module inside the crate, without the crate name.
    pub module: &'static str,
    pub name: &'static str,
    pub params: &'static [&'static str],
    pub target: TyRef,
}

/// Free functions and module-level constants of one module.
///
/// `path` is the module's path inside the crate, without the crate name:
/// `"anim::ease"` for `mirui::anim::ease`, `""` for the crate root. Several
/// entries may share a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ModuleDesc {
    pub path: &'static str,
    pub consts: &'static [ConstDesc],
    pub fns: &'static [FnDesc],
}

/// One annotated `impl` block (inherent or trait impl).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ImplDesc {
    pub self_ty: TyRef,
    /// `Some("Add")` for `impl Add for T`.
    pub trait_name: Option<&'static str>,
    pub consts: &'static [ConstDesc],
    pub fns: &'static [FnDesc],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ResourceDesc {
    pub ty: TyRef,
    pub writable: bool,
    /// Writes notify reactive observers.
    pub notify: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EventDesc {
    pub name: &'static str,
    /// Payload type; its fields come from the payload's [`TypeDesc`].
    pub payload: TyRef,
    pub route: RouteKind,
    /// What a handler returns on this route: `()` for notifications, `bool`
    /// (stop propagation) for consumable routes, `Entity` for widget
    /// construction, the declared result for requests.
    pub result: TyRef,
    /// Event options, e.g. the tap count in `Tap(2)`.
    pub options: &'static [ParamDesc],
    /// Modules may emit this event (`commands.emit`); the description then
    /// has an emit callable after the payload reader.
    pub emittable: bool,
    /// Where the event comes from, which decides the hosts a handler may
    /// be written on.
    pub source: EventSourceDesc,
    /// A gesture payload. A handler of a [`RouteKind::Bubble`] event is
    /// installed by `on E` only for a gesture, as in native code.
    pub gesture: bool,
}

/// The most argument slots an event's options take; the binding callable
/// takes the entity and then these.
pub const MAX_EVENT_OPTION_SLOTS: usize = 8;

/// The source of an event (its native `Event::Source`). A native `on E`
/// written on widget `W` type-checks exactly when the source accepts `W`:
/// every source but [`App`](Self::App) accepts every widget, except
/// [`Widget`](Self::Widget), which accepts only its own widget. `App`
/// events are handled only at App level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EventSourceDesc {
    /// A gesture or state of any widget (`EntitySource`).
    Entity,
    /// Layout geometry of any widget (`LayoutSource`).
    Layout,
    /// Scrolling of a widget with a scroll offset (`ScrollSource`).
    Scroll,
    /// Focused keyboard input of any widget, with an App fallback
    /// (`InputSource`).
    Input,
    /// The App itself, never a widget (`AppSource`).
    App,
    /// The widget or widget component of this name, e.g. `Slider` or
    /// `TextEditing` (`WidgetSource<W>`).
    Widget(&'static str),
}

impl EventSourceDesc {
    /// The wire tag of the source kind.
    pub const fn tag(self) -> u8 {
        match self {
            Self::Entity => 0,
            Self::Layout => 1,
            Self::Scroll => 2,
            Self::Input => 3,
            Self::App => 4,
            Self::Widget(_) => 5,
        }
    }

    /// Whether a handler of the event may be written on widget `widget`,
    /// or on a widget carrying component `widget` (`on TextEditing::E`).
    pub fn accepts(self, widget: &str) -> bool {
        match self {
            Self::App => false,
            Self::Widget(name) => name == widget,
            _ => true,
        }
    }
}

/// How an event travels from its source to handlers.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RouteKind {
    /// Direct, non-consumable notification on the emitting entity.
    Notification = 0,
    /// Consumable event that bubbles from the target through its ancestors.
    Bubble = 1,
    /// Direct layout notification emitted by the framework.
    Layout = 2,
    /// Non-consumable input fact delivered to its original node only.
    Input = 3,
    /// App-wide lifecycle notification.
    App = 4,
    /// Single-provider request that constructs a widget subtree.
    WidgetConstruction = 5,
    /// Single-provider request with a typed result.
    Request = 6,
    /// Input handled by focus and scroll before App listeners.
    InputFallback = 7,
    /// Widget initialization before first layout.
    Initialization = 8,
}

impl RouteKind {
    pub const fn from_u8(tag: u8) -> Option<Self> {
        Some(match tag {
            0 => Self::Notification,
            1 => Self::Bubble,
            2 => Self::Layout,
            3 => Self::Input,
            4 => Self::App,
            5 => Self::WidgetConstruction,
            6 => Self::Request,
            7 => Self::InputFallback,
            8 => Self::Initialization,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PropDesc {
    pub name: &'static str,
    pub ty: TyRef,
    pub reactive: bool,
    pub responsive: bool,
    /// Ordering of a reactive binding's effect among the widget's effects,
    /// as native bindings order them.
    pub effect_role: crate::prop::PropertyEffectRole,
}

/// Trailing `u8` argument of every prop apply callable.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PropMode {
    /// An immediate write, including a layout query that needs a result.
    Set = 0,
    /// First evaluation of a reactive binding (`Property::apply_binding`
    /// with `initial`), which snaps instead of animating.
    BindInitial = 1,
    /// Later evaluations of a reactive binding, which run the widget's
    /// transitions.
    BindUpdate = 2,
    /// Static attribute participating in the initial group of property writes.
    Initialize = 3,
}

impl PropMode {
    pub const fn from_u8(raw: u8) -> Option<Self> {
        Some(match raw {
            0 => Self::Set,
            1 => Self::BindInitial,
            2 => Self::BindUpdate,
            3 => Self::Initialize,
            _ => return None,
        })
    }
}

/// A named construction. Only advertised operations have callable IDs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WidgetDesc {
    pub name: &'static str,
    pub default_style: DefaultStyle,
    /// Construct a complete widget with no required arguments.
    pub can_spawn: bool,
    /// Supply default data to an already allocated entity.
    pub can_insert: bool,
    pub props: &'static [PropDesc],
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ComponentKind {
    Component = 0,
    Enchant = 1,
}

/// A component or enchant a module can construct and attach. Its callables,
/// in this order: new, one per builder, insert, remove, get, write, query,
/// attach, then a reader and a writer per exposed field (see
/// [`CallableRef`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ComponentDesc {
    pub name: &'static str,
    pub kind: ComponentKind,
    /// Constructor parameters.
    pub params: &'static [ParamDesc],
    /// Builder methods (`receiver: Value`, returning the component).
    pub builders: &'static [FnDesc],
    pub supports_id_ref: bool,
    pub run_before_props: bool,
    /// Fields typed code reads and writes on the component in place, by
    /// entity, without copying the whole component.
    pub fields: &'static [FieldDesc],
}

impl ComponentDesc {
    /// Offset of [`CallableRef::ComponentGet`] from the component's
    /// [`CallableRef::ComponentNew`] ID.
    pub const fn get_offset(&self) -> u16 {
        self.builders.len() as u16 + 3
    }

    /// Offset of [`CallableRef::ComponentWrite`] from `ComponentNew`.
    pub const fn write_offset(&self) -> u16 {
        self.get_offset() + 1
    }

    /// Offset of [`CallableRef::ComponentQuery`] from `ComponentNew`.
    pub const fn query_offset(&self) -> u16 {
        self.get_offset() + 2
    }

    /// Offset of [`CallableRef::ComponentAttach`] from `ComponentNew`.
    pub const fn attach_offset(&self) -> u16 {
        self.get_offset() + 3
    }

    /// Offset of the [`CallableRef::ComponentField`] reader of field
    /// `index` from `ComponentNew`; its writer follows it.
    pub const fn field_offset(&self, index: u16) -> u16 {
        self.attach_offset() + 1 + 2 * index
    }
}

/// Metadata flags on an exported model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ModelFlags(pub u8);

impl ModelFlags {
    pub const NONE: Self = Self(0);
    /// Host registers a singleton instance of this model in `World`,
    /// resolved via [`CallableRef::ModelSingleton`].
    pub const HOST_SINGLETON: Self = Self(1 << 0);

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ModelDesc {
    pub name: &'static str,
    /// Generic parameters (`NavigationPath<R>` → `[R]`).
    pub generics: &'static [TypeParamDesc],
    pub fields: &'static [FieldDesc],
    /// Methods called through the model handle.
    pub methods: &'static [FnDesc],
    /// Framework model constructors (`TextDocument::new()`): associated
    /// functions returning the model's value. The value is a prepared local,
    /// not yet a model; it crosses as an opaque handle.
    pub constructors: &'static [FnDesc],
    /// Methods called on a prepared local before it becomes a model
    /// (`d.set_text(..)`); a `&mut self` method writes the updated local to
    /// its first result slot.
    pub prepared: &'static [FnDesc],
    pub flags: ModelFlags,
}

impl ModelDesc {
    /// A model with constructors has an adopt callable that turns a
    /// prepared local into a framework model (`field: d.into()`).
    pub const fn adoptable(&self) -> bool {
        !self.constructors.is_empty()
    }

    /// Whether hosts provide a singleton handle for this model in `World`.
    pub const fn is_host_singleton(&self) -> bool {
        self.flags.contains(ModelFlags::HOST_SINGLETON)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ComposeDesc {
    pub name: &'static str,
    pub params: &'static [ParamDesc],
}

/// A trait described by a native API so dynamic modules can `impl` it.
///
/// `TyRef::Generic(i)` inside `methods` names the `i`th associated type in
/// `assoc_types` (e.g. `Self::Model`, `Self::Prepared`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TraitDesc {
    pub name: &'static str,
    pub assoc_types: &'static [&'static str],
    pub methods: &'static [FnDesc],
}

/// Everything one crate exposes to dynamic modules.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ApiDescription {
    pub namespace: &'static str,
    /// Module path at which a feature namespace's items appear in the crate
    /// that re-exports them: `"mirui::audio"` for `mirui_audio`, so
    /// `mirui::audio::Waveform` names its `Waveform`. Empty for a namespace
    /// reached by its own name.
    pub mount: &'static str,
    pub version: u32,
    /// [`description_fingerprint`] of the other fields.
    pub fingerprint: u64,
    pub types: &'static [TypeDesc],
    pub impls: &'static [ImplDesc],
    pub modules: &'static [ModuleDesc],
    /// Re-export paths of module items and modules.
    pub aliases: &'static [AliasDesc],
    pub type_aliases: &'static [TypeAliasDesc],
    pub resources: &'static [ResourceDesc],
    pub commands: &'static [FnDesc],
    pub events: &'static [EventDesc],
    pub widgets: &'static [WidgetDesc],
    /// Props every widget accepts (layout, colors, transforms), looked up
    /// after the widget's own props.
    pub common_props: &'static [PropDesc],
    pub components: &'static [ComponentDesc],
    pub models: &'static [ModelDesc],
    pub composes: &'static [ComposeDesc],
    pub traits: &'static [TraitDesc],
}

const fn same_name(left: &str, right: &str) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let mut i = 0;
    while i < left.len() {
        if left.as_bytes()[i] != right.as_bytes()[i] {
            return false;
        }
        i += 1;
    }
    true
}

impl ApiDescription {
    pub const EMPTY: Self = Self {
        namespace: "",
        mount: "",
        version: 0,
        fingerprint: 0,
        types: &[],
        impls: &[],
        modules: &[],
        aliases: &[],
        type_aliases: &[],
        resources: &[],
        commands: &[],
        events: &[],
        widgets: &[],
        common_props: &[],
        components: &[],
        models: &[],
        composes: &[],
        traits: &[],
    };

    /// Returns `self` with `fingerprint` recomputed from the contents.
    pub const fn sealed(mut self) -> Self {
        self.fingerprint = 0;
        self.fingerprint = description_fingerprint(&self);
        self
    }

    /// Checked at compile time for static tables and on import for descriptions.
    pub const fn duplicate_widget(&self) -> Option<&'static str> {
        let mut i = 0;
        while i < self.widgets.len() {
            let name = self.widgets[i].name;
            let mut j = 0;
            while j < i {
                if same_name(name, self.widgets[j].name) {
                    return Some(name);
                }
                j += 1;
            }
            i += 1;
        }
        None
    }

    pub const fn is_sealed(&self) -> bool {
        if self.duplicate_widget().is_some() {
            return false;
        }
        let mut copy = *self;
        copy.fingerprint = 0;
        description_fingerprint(&copy) == self.fingerprint
    }

    pub fn find_type(&self, name: &str) -> Option<&'static TypeDesc> {
        self.types.iter().find(|t| t.name == name)
    }

    /// Every callable entry in local-ID order. The VM thunk table generated
    /// for this description follows the same order.
    pub const fn callables(&self) -> Callables<'_> {
        Callables::new(self)
    }

    pub const fn callable_count(&self) -> usize {
        let mut cursor = self.callables();
        let mut len = 0;
        while cursor.next_entry().is_some() {
            len += 1;
        }
        len
    }

    /// Whether this API description declares at least one host singleton model.
    ///
    /// Evaluated as a `const fn` so linkers can skip host-model reflection for
    /// APIs without host singletons and allow firmware builds to discard their
    /// full static [`ApiDescription`] tables.
    pub const fn has_host_singletons(&self) -> bool {
        let mut i = 0;
        while i < self.models.len() {
            if self.models[i].is_host_singleton() {
                return true;
            }
            i += 1;
        }
        false
    }
}
