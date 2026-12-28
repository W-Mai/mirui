//! Human-readable labels for the entries in an API description.

use super::Listing;
use mirui::api::{
    CallableRef as C, FnDesc, ImplDesc, ParamDesc, Receiver, TyRef as T, TypeParamDesc,
};

pub(super) fn type_name(
    namespace: &str,
    t: &T,
    generics: &[&str],
    erased: &[TypeParamDesc],
) -> String {
    let ty = |t: &T| type_name(namespace, t, generics, erased);
    let types = |items: &[T]| items.iter().map(ty).collect::<Vec<_>>().join(", ");
    match t {
        T::Unit => "()".into(),
        T::Str => "&str".into(),
        T::String => "String".into(),
        T::Bool => "bool".into(),
        T::Char => "char".into(),
        T::I8 => "i8".into(),
        T::I16 => "i16".into(),
        T::I32 => "i32".into(),
        T::I64 => "i64".into(),
        T::Isize => "isize".into(),
        T::U8 => "u8".into(),
        T::U16 => "u16".into(),
        T::U32 => "u32".into(),
        T::U64 => "u64".into(),
        T::Usize => "usize".into(),
        T::F32 => "f32".into(),
        T::F64 => "f64".into(),
        T::Named(p) => {
            let mut name = if p.namespace == namespace {
                p.name.to_owned()
            } else {
                qualified(p.namespace, p.name)
            };
            if !p.args.is_empty() {
                name = format!("{name}<{}>", types(p.args));
            }
            name
        }
        T::Option(v) => format!("Option<{}>", ty(v)),
        T::Result(v, e) => format!("Result<{}, {}>", ty(v), ty(e)),
        T::Tuple([v]) => format!("({},)", ty(v)),
        T::Tuple(v) => format!("({})", types(v)),
        T::Array(v, n) => format!("[{}; {n}]", ty(v)),
        T::Slice(v) => format!("[{}]", ty(v)),
        T::Ref(v) => format!("&{}", ty(v)),
        T::RefMut(v) => format!("&mut {}", ty(v)),
        T::Vec(v) => format!("Vec<{}>", ty(v)),
        T::BoundedVec(v, n) => format!("BoundedVec<{}, {n}>", ty(v)),
        T::FnPtr(args, ret) => format!("fn({}) -> {}", types(args), ty(ret)),
        T::Closure(args, ret) => format!("closure({}) -> {}", types(args), ty(ret)),
        T::Generic(i) => generics
            .get(usize::from(*i))
            .map_or_else(|| format!("T{i}"), |s| (*s).into()),
        T::Param(i) => erased
            .get(usize::from(*i))
            .map_or_else(|| format!("P{i}"), |p| p.name.into()),
        T::Into(v) => format!("Into<{}>", ty(v)),
        T::IntoIter(v) => format!("IntoIterator<Item = {}>", ty(v)),
        T::Cow(v) => format!("Cow<[{}]>", ty(v)),
    }
}

pub(super) fn qualified(module: &str, name: &str) -> String {
    if module.is_empty() {
        name.into()
    } else {
        format!("{module}::{name}")
    }
}

fn parameters(receiver: Receiver, params: &[ParamDesc], ty: impl Fn(&T) -> String) -> String {
    let receiver = match receiver {
        Receiver::None => None,
        Receiver::Value => Some("self"),
        Receiver::Ref => Some("&self"),
        Receiver::RefMut => Some("&mut self"),
    };
    receiver
        .into_iter()
        .map(str::to_owned)
        .chain(params.iter().map(|p| format!("{}: {}", p.name, ty(&p.ty))))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn signature(namespace: &str, item: &FnDesc, generics: &[&str]) -> String {
    let ty = |t: &T| type_name(namespace, t, generics, item.erased);
    let args = parameters(item.receiver, item.params, ty);
    format!("{}({args}) -> {}", item.name, ty(&item.ret))
}

pub(super) fn describe(namespace: &str, call: C, listing: Listing) -> (&'static str, String) {
    let ty = |t: &T| type_name(namespace, t, &[], &[]);
    let full = matches!(listing, Listing::Description);
    let function = |item: &FnDesc| {
        if full {
            return signature(namespace, item, &[]);
        }
        let args = item
            .params
            .iter()
            .map(|p| ty(&p.ty))
            .collect::<Vec<_>>()
            .join(", ");
        format!("{}({args})", item.name)
    };
    let member = |owner: &ImplDesc, name: &str| {
        let receiver = ty(&owner.self_ty);
        match owner.trait_name {
            Some(trait_name) => format!("{receiver}::{name} [{trait_name}]"),
            None => format!("{receiver}::{name}"),
        }
    };
    let (kind, mut label) = match call {
        C::Const { owner, item } => ("const", member(owner, item.name)),
        C::Method { owner, item } => ("method", member(owner, &function(item))),
        C::ModuleConst { module, item } => (
            if item.is_static { "static" } else { "const" },
            qualified(module.path, item.name),
        ),
        C::Fn { module, item } => ("function", qualified(module.path, &function(item))),
        C::ResourceGet(r) => ("resource get", ty(&r.ty)),
        C::ResourceSet(r) => ("resource set", ty(&r.ty)),
        C::ResourceTryGet(r) => ("resource try_get", ty(&r.ty)),
        C::Command(item) => ("command", function(item)),
        C::EventPayload(event) => ("event payload", event.name.into()),
        C::EventEmit(event) => ("event emit", event.name.into()),
        C::EventBind(event) => ("event bind", event.name.into()),
        C::WidgetSpawn(widget) => ("widget spawn", widget.name.into()),
        C::WidgetInsert(widget) => ("widget insert", widget.name.into()),
        C::PropApply { widget, prop } => ("widget prop", format!("{}.{}", widget.name, prop.name)),
        C::CommonPropApply(prop) => ("common prop", prop.name.into()),
        C::ComponentNew(c) => ("component new", c.name.into()),
        C::ComponentBuilder { component, item } => (
            "component builder",
            qualified(component.name, &function(item)),
        ),
        C::ComponentInsert(c) => ("component insert", c.name.into()),
        C::ComponentRemove(c) => ("component remove", c.name.into()),
        C::ComponentGet(c) => ("component get", c.name.into()),
        C::ComponentWrite(c) => ("component write", c.name.into()),
        C::ComponentQuery(c) => ("component query", c.name.into()),
        C::ComponentAttach(c) => ("component attach", c.name.into()),
        C::ComponentField {
            component,
            field,
            write,
        } => (
            if write { "field write" } else { "field read" },
            format!("{}.{}", component.name, field.name),
        ),
        C::ModelGet { model, field } => ("model get", format!("{}.{}", model.name, field.name)),
        C::ModelSingleton(model) => ("model singleton", model.name.into()),
        C::ModelMethod { model, item } => ("model method", qualified(model.name, &function(item))),
        C::ModelNew { model, item } => ("model new", qualified(model.name, &function(item))),
        C::ModelPrepared { model, item } => {
            ("prepared method", qualified(model.name, &function(item)))
        }
        C::ModelAdopt(model) => ("model adopt", model.name.into()),
        C::ComposeMount(c) => ("compose mount", c.name.into()),
        C::ComposePropSet { compose, param } => {
            ("compose prop", format!("{}.{}", compose.name, param.name))
        }
    };
    if full {
        let value = match call {
            C::Const { item, .. } | C::ModuleConst { item, .. } => Some(&item.ty),
            C::PropApply { prop, .. } | C::CommonPropApply(prop) => Some(&prop.ty),
            C::ComponentField { field, .. } | C::ModelGet { field, .. } => Some(&field.ty),
            C::ComposePropSet { param, .. } => Some(&param.ty),
            C::EventPayload(event) => Some(&event.payload),
            _ => None,
        };
        if let Some(t) = value {
            label.push_str(": ");
            label.push_str(&ty(t));
        }
        let params = match call {
            C::ComponentNew(c) => Some(c.params),
            C::ComposeMount(c) => Some(c.params),
            _ => None,
        };
        if let Some(params) = params {
            label.push('(');
            label.push_str(&parameters(Receiver::None, params, ty));
            label.push(')');
        }
    }
    (kind, label)
}
