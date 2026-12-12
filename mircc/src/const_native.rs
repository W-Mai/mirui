//! Compile-time calls into framework code.
//!
//! `const` initialisers and array lengths may call `const` framework
//! callables (`Fixed::from_int`, `Fixed::ONE`, `Color::rgb`). The front end
//! asks the catalog to run them ([`ApiCatalog::const_call`]); this catalog
//! runs the same generated thunk the VM runs, inside the compiler, so the
//! value is exactly native's. The thunk sees a context without a `World`:
//! a callable that needs the running app (World, commands, events, handles)
//! fails with a message instead of a value.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use mirui::api::{
    ApiCatalog, ApiDescription, CallableRef, CatalogEntry, ComponentDesc, ComposeDesc, ConstNative,
    EventDesc, FnDesc, ModelDesc, NativeAbi, NativeApi, NativeTrap, PropDesc, RawSlot, Receiver,
    ResourceDesc, Thunk, TraitDesc, TyRef, TypeAliasDesc, TypeDesc, TypeKind, WidgetDesc,
};
use mirui::ecs::{Entity, World};
use mirui::types::{Color, Fixed};
use mirvm::val::{Val, ValTag};

/// Slot ABI of compile-time calls: VM values, strings kept in the context.
pub(crate) enum ConstAbi {}

pub(crate) struct ConstCx {
    strings: Vec<String>,
}

/// Why a compile-time call failed.
pub(crate) enum ConstTrap {
    /// The callable needs the running app.
    NeedsApp,
    Native(NativeTrap),
}

/// Tag of a string slot: the data is an index into [`ConstCx::strings`].
const STR_TAG: u8 = 0xFE;

impl NativeAbi for ConstAbi {
    type Cx<'w> = ConstCx;
    type Slot = Val;
    type Trap = ConstTrap;

    fn trap(trap: NativeTrap) -> ConstTrap {
        ConstTrap::Native(trap)
    }

    fn put_bool(value: bool) -> Val {
        Val::bool(value)
    }
    fn get_bool(slot: Val) -> Option<bool> {
        slot.as_bool().ok()
    }
    fn put_i32(value: i32) -> Val {
        Val::i32(value)
    }
    fn get_i32(slot: Val) -> Option<i32> {
        slot.as_i32().ok()
    }
    fn put_u32(value: u32) -> Val {
        Val::u32(value)
    }
    fn get_u32(slot: Val) -> Option<u32> {
        slot.as_u32().ok()
    }
    fn put_word(bits: u32) -> Val {
        Val::word(bits)
    }
    fn get_word(slot: Val) -> Option<u32> {
        matches!(
            slot.tag_enum(),
            Some(ValTag::Word | ValTag::U32 | ValTag::I32)
        )
        .then_some(slot.data)
    }
    fn put_f32(value: f32) -> Val {
        Val::f32(value)
    }
    fn get_f32(slot: Val) -> Option<f32> {
        slot.as_f32().ok()
    }
    fn put_char(value: char) -> Val {
        Val::u32(value as u32)
    }
    fn get_char(slot: Val) -> Option<char> {
        slot.as_u32().ok().and_then(char::from_u32)
    }
    fn get_raw(slot: Val) -> u64 {
        slot.to_bits()
    }
    fn put_raw(bits: u64) -> Val {
        Val::from_bits(bits)
    }
    fn put_fixed(value: Fixed) -> Val {
        Val::fixed(value)
    }
    fn get_fixed(slot: Val) -> Option<Fixed> {
        slot.as_fixed().ok()
    }
    fn put_color(value: Color) -> Val {
        Val::color(value)
    }
    fn get_color(slot: Val) -> Option<Color> {
        slot.as_color().ok()
    }
    fn put_entity(_value: Entity) -> Val {
        Val::UNIT
    }
    fn get_entity(_slot: Val) -> Option<Entity> {
        None
    }

    fn get_str(cx: &mut ConstCx, slot: Val) -> Result<&str, ConstTrap> {
        if slot.tag != STR_TAG {
            return Err(ConstTrap::Native(NativeTrap::BadSlot(0)));
        }
        cx.strings
            .get(slot.data as usize)
            .map(String::as_str)
            .ok_or(ConstTrap::Native(NativeTrap::BadSlot(0)))
    }
    fn put_str(cx: &mut ConstCx, value: &str) -> Result<Val, ConstTrap> {
        cx.strings.push(value.to_string());
        Ok(str_slot(cx.strings.len() - 1))
    }
    fn get_handle<T: Clone + 'static>(_cx: &mut ConstCx, _slot: Val) -> Result<T, ConstTrap> {
        Err(ConstTrap::NeedsApp)
    }
    fn put_handle<T: 'static>(_cx: &mut ConstCx, _value: T) -> Result<Val, ConstTrap> {
        Err(ConstTrap::NeedsApp)
    }
    fn with_receiver<T: 'static, R>(
        _cx: &mut ConstCx,
        _slot: Val,
        _f: impl FnOnce(&T) -> R,
    ) -> Result<R, ConstTrap> {
        Err(ConstTrap::NeedsApp)
    }
    fn with_receiver_mut<T: 'static, R>(
        _cx: &mut ConstCx,
        _slot: Val,
        _f: impl FnOnce(&mut T) -> R,
    ) -> Result<R, ConstTrap> {
        Err(ConstTrap::NeedsApp)
    }
    fn ref_read(_cx: &mut ConstCx, _reference: Val, _extra: u32) -> Result<Val, ConstTrap> {
        Err(ConstTrap::NeedsApp)
    }
    fn ref_write(
        _cx: &mut ConstCx,
        _reference: Val,
        _extra: u32,
        _value: Val,
    ) -> Result<(), ConstTrap> {
        Err(ConstTrap::NeedsApp)
    }
    fn take_handle<T: 'static>(_cx: &mut ConstCx, _slot: Val) -> Result<T, ConstTrap> {
        Err(ConstTrap::NeedsApp)
    }
    fn share_handle<T: 'static>(
        _cx: &mut ConstCx,
        _slot: Val,
    ) -> Result<std::rc::Rc<T>, ConstTrap> {
        Err(ConstTrap::NeedsApp)
    }
    fn world(_cx: &mut ConstCx) -> Result<&World, ConstTrap> {
        Err(ConstTrap::NeedsApp)
    }
    fn world_mut(_cx: &mut ConstCx) -> Result<&mut World, ConstTrap> {
        Err(ConstTrap::NeedsApp)
    }
    fn commands(
        _cx: &mut ConstCx,
    ) -> Result<mirui::__macro_support::DeferredCommands<'_>, ConstTrap> {
        Err(ConstTrap::NeedsApp)
    }
    fn entity(_cx: &ConstCx) -> Result<Entity, ConstTrap> {
        Err(ConstTrap::NeedsApp)
    }
    fn event<'w>(_cx: &ConstCx) -> Result<&'w dyn core::any::Any, ConstTrap> {
        Err(ConstTrap::NeedsApp)
    }
    fn call(
        _cx: &mut ConstCx,
        _callable: &[Val],
        _args: &[Val],
        _out: &mut [Val],
    ) -> Result<(), ConstTrap> {
        Err(ConstTrap::NeedsApp)
    }
    fn event_handler(_cx: &mut ConstCx) -> Result<mirui::api::EventHandler, ConstTrap> {
        Err(ConstTrap::NeedsApp)
    }
    fn component_type(_cx: &mut ConstCx, _ty: core::any::TypeId) -> Result<(), ConstTrap> {
        Err(ConstTrap::NeedsApp)
    }
}

fn str_slot(index: usize) -> Val {
    Val {
        tag: STR_TAG,
        aux: 0,
        flags: 0,
        data: index as u32,
    }
}

fn raw(v: Val) -> RawSlot {
    RawSlot {
        tag: v.tag,
        aux: v.aux,
        flags: v.flags,
        data: v.data,
    }
}

fn val(r: RawSlot) -> Val {
    Val {
        tag: r.tag,
        aux: r.aux,
        flags: r.flags,
        data: r.data,
    }
}

type LinkedThunks = (&'static str, &'static [Thunk<ConstAbi>]);

struct NsIndex {
    desc: &'static ApiDescription,
    callables: Box<[CallableRef]>,
    types: HashMap<&'static str, &'static TypeDesc>,
    traits: HashMap<&'static str, &'static TraitDesc>,
    models: HashMap<&'static str, &'static ModelDesc>,
    type_aliases: HashMap<(&'static str, &'static str), &'static TypeAliasDesc>,
    widgets: HashMap<&'static str, CatalogEntry<&'static WidgetDesc>>,
    widget_names: HashSet<&'static str>,
    props: HashMap<(&'static str, &'static str), CatalogEntry<&'static PropDesc>>,
    common_props: HashMap<&'static str, CatalogEntry<&'static PropDesc>>,
    components: HashMap<&'static str, CatalogEntry<&'static ComponentDesc>>,
    composes: HashMap<&'static str, CatalogEntry<&'static ComposeDesc>>,
    compose_prop_sets: HashMap<(&'static str, &'static str), CatalogEntry<CallableRef>>,
    resources: HashMap<&'static str, CatalogEntry<&'static ResourceDesc>>,
    events: HashMap<&'static str, CatalogEntry<&'static EventDesc>>,
    commands: HashMap<&'static str, CatalogEntry<CallableRef>>,
    fns_by_name: HashMap<&'static str, Vec<CatalogEntry<CallableRef>>>,
    module_consts_by_name: HashMap<&'static str, Vec<CatalogEntry<CallableRef>>>,
}

/// Cached O(1) lookup index over a slice of `&'static ApiDescription`s.
struct ApiIndex {
    by_ns: HashMap<&'static str, usize>,
    ns_list: Box<[NsIndex]>,
    methods: HashMap<(&'static str, &'static str, &'static str), CatalogEntry<CallableRef>>,
    consts: HashMap<(&'static str, &'static str, &'static str), CatalogEntry<CallableRef>>,
    methods_by_name: HashMap<&'static str, Vec<CatalogEntry<CallableRef>>>,
    consts_by_name: HashMap<&'static str, Vec<CatalogEntry<CallableRef>>>,
}

fn named_ty(ty: &TyRef) -> Option<(&'static str, &'static str)> {
    match ty {
        TyRef::Named(p) => Some((p.namespace, p.name)),
        _ => None,
    }
}

impl ApiIndex {
    fn for_apis(apis: &[&'static ApiDescription]) -> Arc<Self> {
        type Entry = (Vec<usize>, Arc<ApiIndex>);
        static CACHE: OnceLock<Mutex<Vec<Entry>>> = OnceLock::new();
        let key: Vec<usize> = apis.iter().map(|&d| (d as *const _) as usize).collect();
        let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
        if let Ok(guard) = cache.lock()
            && let Some((_, existing)) = guard.iter().find(|(k, _)| *k == key)
        {
            return Arc::clone(existing);
        }
        let built = Arc::new(Self::build(apis));
        if let Ok(mut guard) = cache.lock()
            && !guard.iter().any(|(k, _)| *k == key)
        {
            guard.push((key, Arc::clone(&built)));
        }
        built
    }

    fn build(apis: &[&'static ApiDescription]) -> Self {
        let mut by_ns = HashMap::with_capacity(apis.len());
        let mut ns_list = Vec::with_capacity(apis.len());
        let mut methods: HashMap<
            (&'static str, &'static str, &'static str),
            CatalogEntry<CallableRef>,
        > = HashMap::new();
        let mut consts: HashMap<
            (&'static str, &'static str, &'static str),
            CatalogEntry<CallableRef>,
        > = HashMap::new();
        let mut methods_by_name: HashMap<&'static str, Vec<CatalogEntry<CallableRef>>> =
            HashMap::new();
        let mut consts_by_name: HashMap<&'static str, Vec<CatalogEntry<CallableRef>>> =
            HashMap::new();

        for &d in apis {
            let mut callables = Vec::new();
            let mut widgets = HashMap::new();
            let mut props = HashMap::new();
            let mut common_props = HashMap::new();
            let mut components = HashMap::new();
            let mut composes = HashMap::new();
            let mut compose_prop_sets = HashMap::new();
            let mut resources = HashMap::new();
            let mut events = HashMap::new();
            let mut commands = HashMap::new();
            let mut fns_by_name: HashMap<&'static str, Vec<CatalogEntry<CallableRef>>> =
                HashMap::new();
            let mut module_consts_by_name: HashMap<&'static str, Vec<CatalogEntry<CallableRef>>> =
                HashMap::new();

            for (id, c) in d.callables() {
                callables.push(c);
                let entry = CatalogEntry {
                    namespace: d.namespace,
                    id: Some(id),
                    item: c,
                };
                match c {
                    CallableRef::Method { owner, item } => {
                        if let Some((ns, ty)) = named_ty(&owner.self_ty) {
                            methods.entry((ns, ty, item.name)).or_insert(entry);
                        }
                        methods_by_name.entry(item.name).or_default().push(entry);
                    }
                    CallableRef::Const { owner, item } => {
                        if let Some((ns, ty)) = named_ty(&owner.self_ty) {
                            consts.entry((ns, ty, item.name)).or_insert(entry);
                        }
                        consts_by_name.entry(item.name).or_default().push(entry);
                    }
                    CallableRef::WidgetSpawn(w) => {
                        widgets.entry(w.name).or_insert(CatalogEntry {
                            namespace: d.namespace,
                            id: Some(id),
                            item: w,
                        });
                    }
                    CallableRef::PropApply { widget, prop } => {
                        props
                            .entry((widget.name, prop.name))
                            .or_insert(CatalogEntry {
                                namespace: d.namespace,
                                id: Some(id),
                                item: prop,
                            });
                    }
                    CallableRef::CommonPropApply(prop) => {
                        common_props.entry(prop.name).or_insert(CatalogEntry {
                            namespace: d.namespace,
                            id: Some(id),
                            item: prop,
                        });
                    }
                    CallableRef::ComponentNew(comp) => {
                        components.entry(comp.name).or_insert(CatalogEntry {
                            namespace: d.namespace,
                            id: Some(id),
                            item: comp,
                        });
                    }
                    CallableRef::ComposeMount(comp) => {
                        composes.entry(comp.name).or_insert(CatalogEntry {
                            namespace: d.namespace,
                            id: Some(id),
                            item: comp,
                        });
                    }
                    CallableRef::ComposePropSet { compose, param } => {
                        compose_prop_sets
                            .entry((compose.name, param.name))
                            .or_insert(entry);
                    }
                    CallableRef::ResourceGet(r) => {
                        if let Some((_, name)) = named_ty(&r.ty) {
                            resources.entry(name).or_insert(CatalogEntry {
                                namespace: d.namespace,
                                id: Some(id),
                                item: r,
                            });
                        }
                    }
                    CallableRef::EventPayload(e) => {
                        events.entry(e.name).or_insert(CatalogEntry {
                            namespace: d.namespace,
                            id: Some(id),
                            item: e,
                        });
                    }
                    CallableRef::Command(f) => {
                        commands.entry(f.name).or_insert(entry);
                    }
                    CallableRef::Fn { item, .. } => {
                        fns_by_name.entry(item.name).or_default().push(entry);
                    }
                    CallableRef::ModuleConst { item, .. } => {
                        module_consts_by_name
                            .entry(item.name)
                            .or_default()
                            .push(entry);
                    }
                    _ => {}
                }
            }

            if !by_ns.contains_key(d.namespace) {
                let mut types = HashMap::with_capacity(d.types.len());
                for t in d.types {
                    types.entry(t.name).or_insert(t);
                }
                let mut traits = HashMap::with_capacity(d.traits.len());
                for t in d.traits {
                    traits.entry(t.name).or_insert(t);
                }
                let mut models = HashMap::with_capacity(d.models.len());
                for m in d.models {
                    models.entry(m.name).or_insert(m);
                }
                let mut type_aliases = HashMap::with_capacity(d.type_aliases.len());
                for a in d.type_aliases {
                    type_aliases.entry((a.module, a.name)).or_insert(a);
                }
                let widget_names: HashSet<&'static str> =
                    d.widgets.iter().map(|w| w.name).collect();

                by_ns.insert(d.namespace, ns_list.len());
                ns_list.push(NsIndex {
                    desc: d,
                    callables: callables.into_boxed_slice(),
                    types,
                    traits,
                    models,
                    type_aliases,
                    widgets,
                    widget_names,
                    props,
                    common_props,
                    components,
                    composes,
                    compose_prop_sets,
                    resources,
                    events,
                    commands,
                    fns_by_name,
                    module_consts_by_name,
                });
            }
        }

        Self {
            by_ns,
            ns_list: ns_list.into_boxed_slice(),
            methods,
            consts,
            methods_by_name,
            consts_by_name,
        }
    }

    #[inline]
    fn ns(&self, namespace: &str) -> Option<&NsIndex> {
        self.by_ns.get(namespace).map(|&idx| &self.ns_list[idx])
    }
}

/// [`ApiCatalog`] over borrowed descriptions that also runs `const`
/// callables of the namespaces whose thunks are linked into the compiler:
/// `mirui` and the namespaces this build of it links beside it.
pub(crate) struct ConstCatalog<'a> {
    apis: &'a [&'static ApiDescription],
    index: Arc<ApiIndex>,
    linked: &'a [LinkedThunks],
}

impl<'a> ConstCatalog<'a> {
    pub(crate) fn new(apis: &'a [&'static ApiDescription]) -> Self {
        static LINKED: OnceLock<Vec<LinkedThunks>> = OnceLock::new();
        let linked = LINKED.get_or_init(|| {
            struct Link<'l>(&'l mut Vec<LinkedThunks>);
            impl mirui::api::FeatureApiVisitor for Link<'_> {
                fn visit<N: NativeApi>(&mut self) {
                    self.0
                        .push((N::description().namespace, N::thunks::<ConstAbi>()));
                }
            }
            let mirui = mirui::api::Mirui::description().namespace;
            let mut linked = vec![(mirui, mirui::api::Mirui::thunks::<ConstAbi>())];
            mirui::api::visit_feature_apis(&mut Link(&mut linked));
            linked
        });
        Self {
            apis,
            index: ApiIndex::for_apis(apis),
            linked: linked.as_slice(),
        }
    }

    /// Slot width of a value of `ty` crossing the call, for the types a
    /// constant can hold; `None` otherwise.
    fn width(&self, ty: &TyRef) -> Option<usize> {
        if let TyRef::Named(p) = ty {
            return self.named_width(p.namespace, p.name);
        }
        Some(match ty {
            TyRef::Unit => 0,
            TyRef::Bool
            | TyRef::Char
            | TyRef::I8
            | TyRef::I16
            | TyRef::I32
            | TyRef::Isize
            | TyRef::U8
            | TyRef::U16
            | TyRef::U32
            | TyRef::Usize
            | TyRef::F32
            | TyRef::Str => 1,
            TyRef::I64 | TyRef::U64 | TyRef::F64 => 2,
            TyRef::Ref(TyRef::Named(p)) if p.namespace == "mirui" && p.name == "Easing" => 1,
            TyRef::Option(t) => 1 + self.field_width(t)?,
            TyRef::Result(a, b) => 1 + self.field_width(a)?.max(self.field_width(b)?),
            TyRef::Tuple(ts) => ts
                .iter()
                .map(|t| self.field_width(t))
                .sum::<Option<usize>>()?,
            TyRef::Array(t, n) => self.field_width(t)?.checked_mul(*n as usize)?,
            TyRef::Into(t) => return self.width(t),
            _ => return None,
        })
    }

    /// Slot width of a described value type whose slots are all plain data
    /// (no strings, handles or references), so that its slots, as the
    /// native code writes them, are its value in the VM and in constant
    /// data alike; `None` for any other type.
    fn named_width(&self, namespace: &str, name: &str) -> Option<usize> {
        let t = self.find_type(namespace, name)?;
        if !t.generics.is_empty() {
            return None;
        }
        let fields = |fields: &[mirui::api::FieldDesc]| -> Option<usize> {
            fields.iter().map(|f| self.field_width(&f.ty)).sum()
        };
        Some(match t.kind {
            TypeKind::Packed { slots, .. } => usize::from(slots),
            TypeKind::Struct { fields: fs, .. } => fields(fs)?,
            TypeKind::Enum { variants } => {
                let mut payload = 0;
                for v in variants {
                    payload = payload.max(fields(v.fields)?);
                }
                1 + payload
            }
            TypeKind::Opaque { .. } => return None,
        })
    }

    /// Slot width of a field of a plain-data value type.
    fn field_width(&self, ty: &TyRef) -> Option<usize> {
        match ty {
            TyRef::Str => None,
            TyRef::Named(p) => self.named_width(p.namespace, p.name),
            _ => self.width(ty),
        }
    }

    /// Encode one argument as `ty`.
    fn put(&self, cx: &mut ConstCx, ty: &TyRef, v: &ConstNative, out: &mut Vec<Val>) -> Option<()> {
        let slot = match (ty, v) {
            (TyRef::Into(t), v) => return self.put(cx, t, v, out),
            (TyRef::Bool, ConstNative::Bool(b)) => Val::bool(*b),
            (TyRef::Char, ConstNative::Char(c)) => Val::u32(*c as u32),
            (TyRef::I8 | TyRef::I16 | TyRef::I32 | TyRef::Isize, ConstNative::Int(n)) => {
                Val::i32(i32::try_from(*n).ok()?)
            }
            (TyRef::U8 | TyRef::U16 | TyRef::U32 | TyRef::Usize, ConstNative::Int(n)) => {
                Val::u32(u32::try_from(*n).ok()?)
            }
            (TyRef::I64, ConstNative::Int(n)) => {
                let bits = i64::try_from(*n).ok()? as u64;
                out.push(Val::word(bits as u32));
                out.push(Val::word((bits >> 32) as u32));
                return Some(());
            }
            (TyRef::U64, ConstNative::Int(n)) => {
                let bits = u64::try_from(*n).ok()?;
                out.push(Val::word(bits as u32));
                out.push(Val::word((bits >> 32) as u32));
                return Some(());
            }
            (TyRef::F64, ConstNative::Float(f)) => {
                let bits = f.to_bits();
                out.push(Val::word(bits as u32));
                out.push(Val::word((bits >> 32) as u32));
                return Some(());
            }
            (TyRef::F32, ConstNative::Float(f)) => Val::f32(*f as f32),
            (TyRef::Str, ConstNative::Str(s)) => {
                cx.strings.push(s.clone());
                str_slot(cx.strings.len() - 1)
            }
            (
                TyRef::Named(_)
                | TyRef::Ref(_)
                | TyRef::Option(_)
                | TyRef::Result(..)
                | TyRef::Tuple(_)
                | TyRef::Array(..),
                ConstNative::Raw(slots),
            ) if Some(slots.len()) == self.width(ty) => {
                out.extend(slots.iter().copied().map(val));
                return Some(());
            }
            (TyRef::Unit, ConstNative::Unit) => return Some(()),
            _ => return None,
        };
        out.push(slot);
        Some(())
    }

    /// Decode the result as `ty`.
    fn get(&self, cx: &ConstCx, ty: &TyRef, slots: &[Val]) -> Option<ConstNative> {
        let one = || slots.first().copied();
        Some(match ty {
            TyRef::Unit => ConstNative::Unit,
            TyRef::Bool => ConstNative::Bool(one()?.as_bool().ok()?),
            TyRef::Char => ConstNative::Char(char::from_u32(one()?.as_u32().ok()?)?),
            TyRef::I8 | TyRef::I16 | TyRef::I32 | TyRef::Isize => {
                ConstNative::Int(i128::from(one()?.as_i32().ok()?))
            }
            TyRef::U8 | TyRef::U16 | TyRef::U32 | TyRef::Usize => {
                ConstNative::Int(i128::from(one()?.as_u32().ok()?))
            }
            TyRef::I64 => {
                let lo = ConstAbi::get_word(*slots.first()?)?;
                let hi = ConstAbi::get_word(*slots.get(1)?)?;
                let bits = u64::from(lo) | (u64::from(hi) << 32);
                ConstNative::Int(i128::from(bits as i64))
            }
            TyRef::U64 => {
                let lo = ConstAbi::get_word(*slots.first()?)?;
                let hi = ConstAbi::get_word(*slots.get(1)?)?;
                let bits = u64::from(lo) | (u64::from(hi) << 32);
                ConstNative::Int(i128::from(bits))
            }
            TyRef::F64 => {
                let lo = ConstAbi::get_word(*slots.first()?)?;
                let hi = ConstAbi::get_word(*slots.get(1)?)?;
                let bits = u64::from(lo) | (u64::from(hi) << 32);
                ConstNative::Float(f64::from_bits(bits))
            }
            TyRef::F32 => ConstNative::Float(f64::from(one()?.as_f32().ok()?)),
            TyRef::Str => {
                let slot = one()?;
                (slot.tag == STR_TAG).then_some(())?;
                ConstNative::Str(cx.strings.get(slot.data as usize)?.clone())
            }
            TyRef::Named(_)
            | TyRef::Ref(_)
            | TyRef::Option(_)
            | TyRef::Result(..)
            | TyRef::Tuple(_)
            | TyRef::Array(..) => ConstNative::Raw(slots.iter().copied().map(raw).collect()),
            _ => return None,
        })
    }
}

impl ApiCatalog for ConstCatalog<'_> {
    fn descriptions(&self) -> &[&'static ApiDescription] {
        self.apis
    }

    fn description(&self, namespace: &str) -> Option<&'static ApiDescription> {
        self.index.ns(namespace).map(|ns| ns.desc)
    }

    fn find_type(&self, namespace: &str, name: &str) -> Option<&'static TypeDesc> {
        self.index.ns(namespace)?.types.get(name).copied()
    }

    fn find_trait(&self, namespace: &str, name: &str) -> Option<&'static TraitDesc> {
        self.index.ns(namespace)?.traits.get(name).copied()
    }

    fn find_model(&self, namespace: &str, name: &str) -> Option<&'static ModelDesc> {
        self.index.ns(namespace)?.models.get(name).copied()
    }

    fn find_type_alias(&self, namespace: &str, path: &str) -> Option<&'static TypeAliasDesc> {
        let (module, name) = path.rsplit_once("::").unwrap_or(("", path));
        self.index
            .ns(namespace)?
            .type_aliases
            .get(&(module, name))
            .copied()
    }

    fn find_method(
        &self,
        self_ns: &str,
        self_ty: &str,
        name: &str,
    ) -> Option<CatalogEntry<CallableRef>> {
        self.index.methods.get(&(self_ns, self_ty, name)).copied()
    }

    fn find_const(
        &self,
        self_ns: &str,
        self_ty: &str,
        name: &str,
    ) -> Option<CatalogEntry<CallableRef>> {
        self.index.consts.get(&(self_ns, self_ty, name)).copied()
    }

    fn find_method_of(
        &self,
        self_ty: &TyRef,
        name: &str,
        pred: &mut dyn FnMut(&FnDesc) -> bool,
    ) -> Option<CatalogEntry<CallableRef>> {
        let entries = self.index.methods_by_name.get(name)?;
        entries.iter().copied().find(|entry| {
            matches!(
                entry.item,
                CallableRef::Method { owner, item } if owner.self_ty == *self_ty && pred(item)
            )
        })
    }

    fn find_const_of(&self, self_ty: &TyRef, name: &str) -> Option<CatalogEntry<CallableRef>> {
        let entries = self.index.consts_by_name.get(name)?;
        entries.iter().copied().find(|entry| {
            matches!(
                entry.item,
                CallableRef::Const { owner, .. } if owner.self_ty == *self_ty
            )
        })
    }

    fn find_callable(
        &self,
        namespace: &str,
        pred: &mut dyn FnMut(&CallableRef) -> bool,
    ) -> Option<CatalogEntry<CallableRef>> {
        let ns = self.index.ns(namespace)?;
        ns.callables
            .iter()
            .enumerate()
            .find(|(_, c)| pred(c))
            .map(|(id, &item)| CatalogEntry {
                namespace: ns.desc.namespace,
                id: Some(id as u16),
                item,
            })
    }

    fn callable(&self, namespace: &str, id: u16) -> Option<CallableRef> {
        self.index
            .ns(namespace)?
            .callables
            .get(usize::from(id))
            .copied()
    }

    fn find_fn(&self, namespace: &str, path: &str) -> Option<CatalogEntry<CallableRef>> {
        let ns = self.index.ns(namespace)?;
        let (module_path, name) = self.resolve_alias(namespace, path).split();
        ns.fns_by_name.get(name)?.iter().copied().find(|entry| {
            matches!(
                entry.item,
                CallableRef::Fn { module, .. } if module_path.is(module.path)
            )
        })
    }

    fn find_module_const(&self, namespace: &str, path: &str) -> Option<CatalogEntry<CallableRef>> {
        let ns = self.index.ns(namespace)?;
        let (module_path, name) = self.resolve_alias(namespace, path).split();
        ns.module_consts_by_name
            .get(name)?
            .iter()
            .copied()
            .find(|entry| {
                matches!(
                    entry.item,
                    CallableRef::ModuleConst { module, .. } if module_path.is(module.path)
                )
            })
    }

    fn find_command(&self, namespace: &str, name: &str) -> Option<CatalogEntry<CallableRef>> {
        self.index.ns(namespace)?.commands.get(name).copied()
    }

    fn find_resource(
        &self,
        namespace: &str,
        name: &str,
    ) -> Option<CatalogEntry<&'static ResourceDesc>> {
        self.index.ns(namespace)?.resources.get(name).copied()
    }

    fn find_event(&self, namespace: &str, name: &str) -> Option<CatalogEntry<&'static EventDesc>> {
        self.index.ns(namespace)?.events.get(name).copied()
    }

    fn find_widget(
        &self,
        namespace: &str,
        name: &str,
    ) -> Option<CatalogEntry<&'static WidgetDesc>> {
        self.index.ns(namespace)?.widgets.get(name).copied()
    }

    fn find_prop(
        &self,
        namespace: &str,
        widget: &str,
        name: &str,
    ) -> Option<CatalogEntry<&'static PropDesc>> {
        let ns = self.index.ns(namespace)?;
        if let Some(&entry) = ns.props.get(&(widget, name)) {
            return Some(entry);
        }
        if ns.widget_names.contains(widget) {
            return ns.common_props.get(name).copied();
        }
        None
    }

    fn find_component(
        &self,
        namespace: &str,
        name: &str,
    ) -> Option<CatalogEntry<&'static ComponentDesc>> {
        self.index.ns(namespace)?.components.get(name).copied()
    }

    fn find_compose(
        &self,
        namespace: &str,
        name: &str,
    ) -> Option<CatalogEntry<&'static ComposeDesc>> {
        self.index.ns(namespace)?.composes.get(name).copied()
    }

    fn find_compose_prop_set(
        &self,
        namespace: &str,
        compose_name: &str,
        param_name: &str,
    ) -> Option<CatalogEntry<CallableRef>> {
        self.index
            .ns(namespace)?
            .compose_prop_sets
            .get(&(compose_name, param_name))
            .copied()
    }

    fn const_call(
        &self,
        namespace: &str,
        id: u16,
        item: &CallableRef,
        args: &[ConstNative],
    ) -> Option<Result<ConstNative, String>> {
        let (_, thunks) = self.linked.iter().find(|(ns, _)| *ns == namespace)?;
        let thunk = thunks.get(usize::from(id))?;
        let needs_app = |name: &str| {
            format!(
                "`{name}` needs the running app (World, IO, events or native objects), so it \
                 cannot run in a constant; compute the value at run time, for example in `new()`"
            )
        };
        if let CallableRef::Method { item, .. } | CallableRef::Fn { item, .. } = item
            && !item.caps.is_pure()
        {
            return Some(Err(needs_app(item.name)));
        }
        // Parameter and result types; only `const` callables (and immutable
        // framework statics whose value crosses as plain data, e.g. `ease::OUT_CUBIC`)
        // run here.
        let (name, params, ret): (&str, Vec<TyRef>, TyRef) = match item {
            CallableRef::Const { item, .. } | CallableRef::ModuleConst { item, .. } => {
                (item.name, Vec::new(), item.ty)
            }
            CallableRef::Method { owner, item } if item.is_const => {
                let mut params = Vec::new();
                if item.receiver != Receiver::None {
                    params.push(owner.self_ty);
                }
                params.extend(item.params.iter().map(|p| p.ty));
                (item.name, params, item.ret)
            }
            CallableRef::Fn { item, .. } if item.is_const => (
                item.name,
                item.params.iter().map(|p| p.ty).collect(),
                item.ret,
            ),
            _ => return None,
        };
        if params.len() != args.len() {
            return None;
        }
        // A `&mut self` method writes its updated receiver to the first
        // result slots; with no result of its own that is the value returned.
        let write_back = match item {
            CallableRef::Method { owner, item } if item.receiver == Receiver::RefMut => {
                if ret != TyRef::Unit {
                    return None;
                }
                Some(owner.self_ty)
            }
            _ => None,
        };
        let ret = write_back.unwrap_or(ret);
        let rets = self.width(&ret)?;
        let mut cx = ConstCx {
            strings: Vec::new(),
        };
        let mut slots = Vec::new();
        for (ty, arg) in params.iter().zip(args) {
            self.put(&mut cx, ty, arg, &mut slots)?;
        }
        let mut out = vec![Val::UNIT; rets];
        match thunk(&mut cx, &slots, &mut out) {
            Ok(()) => self.get(&cx, &ret, &out).map(Ok),
            Err(ConstTrap::NeedsApp) => Some(Err(needs_app(name))),
            Err(ConstTrap::Native(trap)) => Some(Err(format!(
                "`{name}` failed during constant evaluation: {trap:?}"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use mirui::api::{Caps, FnDesc, ImplDesc, TypePath};

    use super::*;

    fn catalog() -> (Vec<&'static ApiDescription>, &'static str) {
        let d = mirui::api::Mirui::description();
        (vec![d], d.namespace)
    }

    fn method(c: &ConstCatalog<'_>, ns: &str, ty: &str, name: &str) -> (u16, CallableRef) {
        let e = c.find_method(ns, ty, name).expect("described");
        (e.id.expect("callable id"), e.item)
    }

    #[test]
    fn runs_the_native_thunk() {
        let (apis, ns) = catalog();
        let c = ConstCatalog::new(&apis);
        let (id, item) = method(&c, ns, "Fixed", "from_f32");
        let Some(Ok(ConstNative::Raw(slots))) =
            c.const_call(ns, id, &item, &[ConstNative::Float(0.1)])
        else {
            panic!("no value");
        };
        assert_eq!(val(slots[0]).as_fixed().ok(), Some(Fixed::from_f32(0.1)));
        let (id, item) = method(&c, ns, "Fixed", "to_int");
        let value = c.const_call(ns, id, &item, &[ConstNative::Raw(slots)]);
        assert_eq!(value, Some(Ok(ConstNative::Int(0))));
    }

    static RET: TyRef = TyRef::I32;
    static OWNER: ImplDesc = ImplDesc {
        self_ty: TyRef::Named(TypePath::new("t", "T")),
        trait_name: None,
        consts: &[],
        fns: &[],
    };

    fn reads_world(cx: &mut ConstCx, _: &[Val], _: &mut [Val]) -> Result<(), ConstTrap> {
        ConstAbi::world(cx).map(drop)
    }

    #[test]
    fn callables_needing_the_app_fail_with_a_help() {
        static PURE: FnDesc = FnDesc {
            name: "count",
            receiver: Receiver::None,
            params: &[],
            ret: RET,
            caps: Caps::PURE,
            is_const: true,
            erased: &[],
        };
        static IO: FnDesc = FnDesc {
            caps: Caps::IO,
            ..PURE
        };
        let linked = vec![("t", vec![reads_world as Thunk<ConstAbi>])];
        let c = ConstCatalog {
            apis: &[],
            index: ApiIndex::for_apis(&[]),
            linked: &linked,
        };
        for item in [&PURE, &IO] {
            let callable = CallableRef::Method {
                owner: &OWNER,
                item,
            };
            let Some(Err(message)) = c.const_call("t", 0, &callable, &[]) else {
                panic!("expected an error");
            };
            assert!(message.contains("needs the running app"), "{message}");
        }
    }
}
