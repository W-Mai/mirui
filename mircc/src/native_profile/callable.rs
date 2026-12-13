//! Human-readable labels for the entries in an API description.

use mirui::api::{CallableRef as C, FnDesc, ImplDesc, TyRef as T};

fn type_name(namespace: &str, t: &T) -> String {
    let ty = |t: &T| type_name(namespace, t);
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
        T::Generic(i) => format!("T{i}"),
        T::Param(i) => format!("P{i}"),
        T::Into(v) => format!("Into<{}>", ty(v)),
        T::IntoIter(v) => format!("IntoIterator<Item = {}>", ty(v)),
        T::Cow(v) => format!("Cow<[{}]>", ty(v)),
    }
}

fn qualified(module: &str, name: &str) -> String {
    if module.is_empty() {
        name.into()
    } else {
        format!("{module}::{name}")
    }
}

pub(super) fn describe(namespace: &str, call: C) -> (&'static str, String) {
    let ty = |t: &T| type_name(namespace, t);
    let function = |item: &FnDesc| {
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
    match call {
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
    }
}
