//! Deterministic `const` fingerprint over an [`ApiDescription`].

use super::{
    API_FORMAT_VERSION, AliasDesc, ApiDescription, ComponentDesc, ComposeDesc, ConstDesc,
    EventDesc, FieldDesc, FnDesc, ImplDesc, ModelDesc, ModuleDesc, ParamDesc, ParamKind, PropDesc,
    ResourceDesc, TraitDesc, TyRef, TypeAliasDesc, TypeDesc, TypeKind, TypeParamDesc, TypePath,
    VariantDesc, WidgetDesc,
};

const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

const fn byte(h: u64, b: u8) -> u64 {
    (h ^ b as u64).wrapping_mul(FNV_PRIME)
}

const fn u16_(h: u64, v: u16) -> u64 {
    let b = v.to_le_bytes();
    byte(byte(h, b[0]), b[1])
}

const fn u32_(h: u64, v: u32) -> u64 {
    let b = v.to_le_bytes();
    let mut h = h;
    let mut i = 0;
    while i < 4 {
        h = byte(h, b[i]);
        i += 1;
    }
    h
}

const fn u64_(h: u64, v: u64) -> u64 {
    u32_(u32_(h, v as u32), (v >> 32) as u32)
}

const fn bool_(h: u64, v: bool) -> u64 {
    byte(h, v as u8)
}

const fn str_(h: u64, s: &str) -> u64 {
    let b = s.as_bytes();
    let mut h = u32_(h, b.len() as u32);
    let mut i = 0;
    while i < b.len() {
        h = byte(h, b[i]);
        i += 1;
    }
    h
}

const fn opt_str(h: u64, s: Option<&str>) -> u64 {
    match s {
        Some(s) => str_(byte(h, 1), s),
        None => byte(h, 0),
    }
}

const fn path(h: u64, p: &TypePath) -> u64 {
    let h = str_(h, p.namespace);
    let h = str_(h, p.name);
    tys(h, p.args)
}

const fn tys(h: u64, list: &[TyRef]) -> u64 {
    let mut h = u32_(h, list.len() as u32);
    let mut i = 0;
    while i < list.len() {
        h = ty(h, &list[i]);
        i += 1;
    }
    h
}

const fn ty(h: u64, t: &TyRef) -> u64 {
    match t {
        TyRef::Unit => byte(h, 0),
        TyRef::Bool => byte(h, 1),
        TyRef::Char => byte(h, 2),
        TyRef::I8 => byte(h, 3),
        TyRef::I16 => byte(h, 4),
        TyRef::I32 => byte(h, 5),
        TyRef::I64 => byte(h, 6),
        TyRef::Isize => byte(h, 7),
        TyRef::U8 => byte(h, 8),
        TyRef::U16 => byte(h, 9),
        TyRef::U32 => byte(h, 10),
        TyRef::U64 => byte(h, 11),
        TyRef::Usize => byte(h, 12),
        TyRef::F32 => byte(h, 13),
        TyRef::F64 => byte(h, 14),
        TyRef::Str => byte(h, 15),
        TyRef::String => byte(h, 16),
        TyRef::Named(p) => path(byte(h, 17), p),
        TyRef::Option(t) => ty(byte(h, 18), t),
        TyRef::Result(a, b) => ty(ty(byte(h, 19), a), b),
        TyRef::Tuple(list) => tys(byte(h, 20), list),
        TyRef::Array(t, n) => u32_(ty(byte(h, 21), t), *n),
        TyRef::Slice(t) => ty(byte(h, 22), t),
        TyRef::Ref(t) => ty(byte(h, 23), t),
        TyRef::RefMut(t) => ty(byte(h, 24), t),
        TyRef::Vec(t) => ty(byte(h, 25), t),
        TyRef::BoundedVec(t, n) => u32_(ty(byte(h, 26), t), *n),
        TyRef::FnPtr(args, ret) => ty(tys(byte(h, 27), args), ret),
        TyRef::Closure(args, ret) => ty(tys(byte(h, 28), args), ret),
        TyRef::Generic(n) => byte(byte(h, 29), *n),
        TyRef::Into(t) => ty(byte(h, 30), t),
        TyRef::Param(n) => byte(byte(h, 31), *n),
        TyRef::IntoIter(t) => ty(byte(h, 32), t),
        TyRef::Cow(t) => ty(byte(h, 33), t),
    }
}

const fn fields(h: u64, list: &[FieldDesc]) -> u64 {
    let mut h = u32_(h, list.len() as u32);
    let mut i = 0;
    while i < list.len() {
        h = ty(str_(h, list[i].name), &list[i].ty);
        i += 1;
    }
    h
}

const fn params(h: u64, list: &[ParamDesc]) -> u64 {
    let mut h = u32_(h, list.len() as u32);
    let mut i = 0;
    while i < list.len() {
        h = ty(str_(h, list[i].name), &list[i].ty);
        i += 1;
    }
    h
}

const fn variants(h: u64, list: &[VariantDesc]) -> u64 {
    let mut h = u32_(h, list.len() as u32);
    let mut i = 0;
    while i < list.len() {
        let v = &list[i];
        h = str_(h, v.name);
        h = u64_(h, v.discriminant as u64);
        h = byte(h, v.shape as u8);
        h = fields(h, v.fields);
        i += 1;
    }
    h
}

const fn type_desc(h: u64, t: &TypeDesc) -> u64 {
    let mut h = str_(h, t.name);
    h = type_params(h, t.generics);
    h = u16_(h, t.derives.0);
    match t.kind {
        TypeKind::Struct { shape, fields: f } => fields(byte(byte(h, 0), shape as u8), f),
        TypeKind::Enum { variants: v } => variants(byte(h, 1), v),
        TypeKind::Opaque { slots } => u16_(byte(h, 2), slots),
        TypeKind::Packed { slots, fields: f } => fields(u16_(byte(h, 3), slots), f),
    }
}

const fn fn_desc(h: u64, f: &FnDesc) -> u64 {
    let mut h = str_(h, f.name);
    h = byte(h, f.receiver as u8);
    h = params(h, f.params);
    h = ty(h, &f.ret);
    h = byte(h, f.caps.0);
    h = bool_(h, f.is_const);
    type_params(h, f.erased)
}

const fn type_params(h: u64, list: &[TypeParamDesc]) -> u64 {
    let mut h = u32_(h, list.len() as u32);
    let mut i = 0;
    while i < list.len() {
        h = str_(h, list[i].name);
        h = match list[i].kind {
            ParamKind::Value { eq, ord } => byte(byte(byte(h, 0), eq as u8), ord as u8),
            ParamKind::Model => byte(h, 1),
        };
        i += 1;
    }
    h
}

const fn fn_list(h: u64, list: &[FnDesc]) -> u64 {
    let mut h = u32_(h, list.len() as u32);
    let mut i = 0;
    while i < list.len() {
        h = fn_desc(h, &list[i]);
        i += 1;
    }
    h
}

const fn consts(h: u64, list: &[ConstDesc]) -> u64 {
    let mut h = u32_(h, list.len() as u32);
    let mut i = 0;
    while i < list.len() {
        h = bool_(ty(str_(h, list[i].name), &list[i].ty), list[i].is_static);
        i += 1;
    }
    h
}

const fn impl_desc(h: u64, d: &ImplDesc) -> u64 {
    let h = ty(h, &d.self_ty);
    let h = opt_str(h, d.trait_name);
    let h = consts(h, d.consts);
    fn_list(h, d.fns)
}

const fn module(h: u64, d: &ModuleDesc) -> u64 {
    let h = str_(h, d.path);
    let h = consts(h, d.consts);
    fn_list(h, d.fns)
}

const fn alias(h: u64, a: &AliasDesc) -> u64 {
    str_(opt_str(str_(h, a.path), a.namespace), a.target)
}

const fn type_alias(h: u64, a: &TypeAliasDesc) -> u64 {
    let mut h = str_(str_(h, a.module), a.name);
    h = u32_(h, a.params.len() as u32);
    let mut i = 0;
    while i < a.params.len() {
        h = str_(h, a.params[i]);
        i += 1;
    }
    ty(h, &a.target)
}

const fn resource(h: u64, r: &ResourceDesc) -> u64 {
    bool_(bool_(ty(h, &r.ty), r.writable), r.notify)
}

const fn event(h: u64, e: &EventDesc) -> u64 {
    let h = str_(h, e.name);
    let h = ty(h, &e.payload);
    let h = byte(h, e.route as u8);
    let h = ty(h, &e.result);
    let h = params(h, e.options);
    let h = bool_(h, e.emittable);
    let h = byte(h, e.source.tag());
    let h = match e.source {
        super::EventSourceDesc::Widget(name) => str_(h, name),
        _ => h,
    };
    bool_(h, e.gesture)
}

const fn props(h: u64, list: &[PropDesc]) -> u64 {
    let mut h = u32_(h, list.len() as u32);
    let mut i = 0;
    while i < list.len() {
        let p = &list[i];
        h = ty(str_(h, p.name), &p.ty);
        h = bool_(bool_(bool_(h, p.reactive), p.responsive), p.apply_first);
        h = byte(h, p.effect_role as u8);
        i += 1;
    }
    h
}

const fn widget(h: u64, w: &WidgetDesc) -> u64 {
    let mut h = str_(h, w.name);
    h = opt_str(h, w.primary_prop);
    h = byte(h, w.default_direction as u8);
    h = bool_(h, w.greedy_viewport);
    h = byte(h, w.children as u8);
    h = props(h, w.props);
    h = u32_(h, w.events.len() as u32);
    let mut i = 0;
    while i < w.events.len() {
        h = str_(h, w.events[i]);
        i += 1;
    }
    h
}

const fn component(h: u64, c: &ComponentDesc) -> u64 {
    let h = str_(h, c.name);
    let h = byte(h, c.kind as u8);
    let h = params(h, c.params);
    let h = fn_list(h, c.builders);
    fields(
        bool_(bool_(h, c.supports_id_ref), c.run_before_props),
        c.fields,
    )
}

const fn model(h: u64, m: &ModelDesc) -> u64 {
    let h = fn_list(
        fields(type_params(str_(h, m.name), m.generics), m.fields),
        m.methods,
    );
    fn_list(fn_list(h, m.constructors), m.prepared)
}

const fn compose(h: u64, c: &ComposeDesc) -> u64 {
    params(str_(h, c.name), c.params)
}

const fn trait_desc(h: u64, t: &TraitDesc) -> u64 {
    let mut h = u32_(str_(h, t.name), t.assoc_types.len() as u32);
    let mut i = 0;
    while i < t.assoc_types.len() {
        h = str_(h, t.assoc_types[i]);
        i += 1;
    }
    fn_list(h, t.methods)
}

macro_rules! each {
    ($h:ident, $list:expr, $f:ident) => {{
        let list = $list;
        $h = u32_($h, list.len() as u32);
        let mut i = 0;
        while i < list.len() {
            $h = $f($h, &list[i]);
            i += 1;
        }
    }};
}

/// Fingerprint of every field except `fingerprint` itself.
///
/// Any change to a name, a type, a capability bit, or the order of entries
/// (and so of local IDs) changes the fingerprint.
pub const fn description_fingerprint(d: &ApiDescription) -> u64 {
    let mut h = u16_(FNV_OFFSET_BASIS, API_FORMAT_VERSION);
    h = str_(h, d.namespace);
    h = str_(h, d.mount);
    h = u32_(h, d.version);
    each!(h, d.types, type_desc);
    each!(h, d.impls, impl_desc);
    each!(h, d.modules, module);
    each!(h, d.aliases, alias);
    each!(h, d.type_aliases, type_alias);
    each!(h, d.resources, resource);
    h = fn_list(h, d.commands);
    each!(h, d.events, event);
    each!(h, d.widgets, widget);
    h = props(h, d.common_props);
    each!(h, d.components, component);
    each!(h, d.models, model);
    each!(h, d.composes, compose);
    if !d.traits.is_empty() {
        each!(h, d.traits, trait_desc);
    }
    h
}
