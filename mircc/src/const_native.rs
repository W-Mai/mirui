//! Compile-time calls into framework code.
//!
//! `const` initialisers and array lengths may call `const` framework
//! callables (`Fixed::from_int`, `Fixed::ONE`, `Color::rgb`). The front end
//! asks the catalog to run them ([`ApiCatalog::const_call`]); this catalog
//! runs the same generated thunk the VM runs, inside the compiler, so the
//! value is exactly native's. The thunk sees a context without a `World`:
//! a callable that needs the running app (World, commands, events, handles)
//! fails with a message instead of a value.

use mirui::api::{
    ApiCatalog, ApiDescription, CallableRef, ConstNative, NativeAbi, NativeApi, NativeTrap,
    RawSlot, Receiver, Thunk, TyRef, TypeKind,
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

type LinkedThunks = (&'static str, Vec<Thunk<ConstAbi>>);

/// [`ApiCatalog`] over borrowed descriptions that also runs `const`
/// callables of the namespaces whose thunks are linked into the compiler:
/// `mirui` and the namespaces this build of it links beside it.
pub(crate) struct ConstCatalog<'a> {
    apis: &'a [&'static ApiDescription],
    linked: &'a [LinkedThunks],
}

impl<'a> ConstCatalog<'a> {
    pub(crate) fn new(apis: &'a [&'static ApiDescription]) -> Self {
        static LINKED: std::sync::OnceLock<Vec<LinkedThunks>> = std::sync::OnceLock::new();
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
