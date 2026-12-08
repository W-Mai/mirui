//! The single type representation of the front end.

use std::fmt;

use mirui_schema::api::{ModelDesc, TypeDesc};

use crate::hir::DefId;
pub use crate::resolve_names::{FloatTy, IntTy};

/// Inference variable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TyVar(pub u32);

/// A native type from an API description. `arg` is its first generic
/// argument when the catalog describes the type at it (`Signal<u32>`,
/// `StylePreset<Button>`), which makes it a different type, as in Rust; a
/// default `()` argument and other arguments are erased.
#[derive(Clone, Copy, Debug)]
pub struct ExternTy {
    pub namespace: &'static str,
    pub desc: &'static TypeDesc,
    pub arg: Option<&'static mirui_schema::api::TyRef>,
}

impl ExternTy {
    /// The [`ExternTy::arg`] of a described type path's arguments.
    pub fn arg_of(
        args: &'static [mirui_schema::api::TyRef],
    ) -> Option<&'static mirui_schema::api::TyRef> {
        use mirui_schema::api::TyRef;
        args.first()
            .filter(|a| !matches!(a, TyRef::Unit | TyRef::Param(_) | TyRef::Generic(_)))
    }
}

impl PartialEq for ExternTy {
    fn eq(&self, other: &Self) -> bool {
        self.namespace == other.namespace
            && self.desc.name == other.desc.name
            && self.arg == other.arg
    }
}
impl Eq for ExternTy {}
impl std::hash::Hash for ExternTy {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.namespace.hash(state);
        self.desc.name.hash(state);
        self.arg.hash(state);
    }
}

/// A framework model from an API description (`TextDocument`,
/// `NavigationPath<R>`): the value its constructor returns, a prepared local
/// that is not yet a model, or a handle to a registered instance
/// (`model!(TextDocument)`). Both cross as one opaque handle slot.
#[derive(Clone, Debug)]
pub struct ModelTy {
    pub namespace: &'static str,
    pub desc: &'static ModelDesc,
    pub prepared: bool,
    pub args: Vec<Ty>,
}

impl PartialEq for ModelTy {
    fn eq(&self, other: &Self) -> bool {
        self.namespace == other.namespace
            && self.desc.name == other.desc.name
            && self.prepared == other.prepared
            && self.args == other.args
    }
}
impl Eq for ModelTy {}
impl std::hash::Hash for ModelTy {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.namespace.hash(state);
        self.desc.name.hash(state);
        self.prepared.hash(state);
        self.args.hash(state);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Ty {
    Unit,
    Bool,
    Char,
    Int(IntTy),
    Float(FloatTy),
    /// `str` (unsized; appears behind `&`).
    Str,
    String,
    Never,
    Tuple(Vec<Ty>),
    Array(Box<Ty>, u32),
    /// `[T]` (unsized; appears behind `&`).
    Slice(Box<Ty>),
    Ref(bool, Box<Ty>),
    /// A struct or enum defined in the module or the prelude.
    Adt(DefId),
    /// A generic struct or enum at its generic arguments (types, and
    /// [`Ty::ConstArg`] for const parameters). Only seen during type
    /// checking: the output names each instance as an [`Ty::Adt`] of its own.
    Generic(DefId, Vec<Ty>),
    /// Generic parameter `i` of the definition being described (generic
    /// struct and enum fields, `impl<T>` self types); substituted before use.
    Param(u32),
    /// Value of a const generic argument.
    ConstArg(i128),
    /// A generic parameter, or a projection such as `T::Output`, while the
    /// body of a generic item is checked against its bounds: a type known
    /// only through them. Indexes the placeholders of that check.
    Opaque(u32),
    /// `[T; N]` whose length `N` is a const generic parameter or an
    /// inference variable ([`Ty::Param`] / [`Ty::Infer`]); becomes
    /// [`Ty::Array`] once the length is known.
    ArrayParam(Box<Ty>, Box<Ty>),
    Option(Box<Ty>),
    Result(Box<Ty>, Box<Ty>),
    Vec(Box<Ty>),
    /// `Cow<'static, [T]>`: tag 0 = `Borrowed(&'static [T])`, tag 1 = `Owned(Vec<T>)`.
    Cow(Box<Ty>),
    /// Type-erased `mirui::core::reactive::Signal<T>` for arbitrary module value types.
    Signal(Box<Ty>),
    FnPtr(Vec<Ty>, Box<Ty>),
    Extern(ExternTy),
    Model(ModelTy),
    /// Owned list of a module `#[model]` struct (`ModelList<M>`).
    /// `handle == false` is a local staging value (constructed in `new()`
    /// before `.into()`), `handle == true` is a registered list handle
    /// (`parent.items()`, `model!(ModelList<M>)`).
    ModelList(Box<Ty>, bool),
    /// Owned ordered map of `Ord` keys to a module `#[model]` struct (`ModelMap<K, M>`).
    /// `handle == false` is a local staging value, `handle == true` is a registered handle.
    ModelMap(Box<Ty>, Box<Ty>, bool),
    /// Owned ordered set of `Ord` keys (`ModelSet<K>`).
    /// `handle == false` is a local staging value, `handle == true` is a registered handle.
    ModelSet(Box<Ty>, bool),
    /// Range value `a..b` / `a..=b` (only consumed by `for`, iterator chains, slicing).
    Range(Box<Ty>, bool),
    Infer(TyVar),
    /// A type that already produced an error; unifies with everything.
    Error,
}

impl Ty {
    pub fn is_error(&self) -> bool {
        matches!(self, Ty::Error)
    }

    pub fn is_integer(&self) -> bool {
        matches!(self, Ty::Int(_))
    }

    pub fn is_numeric(&self) -> bool {
        matches!(self, Ty::Int(_) | Ty::Float(_))
    }

    pub fn usize() -> Ty {
        Ty::Int(IntTy::Usize)
    }

    pub fn reference(mutable: bool, inner: Ty) -> Ty {
        Ty::Ref(mutable, Box::new(inner))
    }

    /// Strip references.
    pub fn peel_refs(&self) -> &Ty {
        match self {
            Ty::Ref(_, inner) => inner.peel_refs(),
            other => other,
        }
    }

    pub fn contains_infer(&self) -> bool {
        match self {
            Ty::Infer(_) => true,
            Ty::Tuple(ts) | Ty::Generic(_, ts) => ts.iter().any(Ty::contains_infer),
            Ty::ArrayParam(t, n) => t.contains_infer() || n.contains_infer(),
            Ty::FnPtr(ps, r) => ps.iter().any(Ty::contains_infer) || r.contains_infer(),
            Ty::Array(t, _)
            | Ty::Slice(t)
            | Ty::Ref(_, t)
            | Ty::Option(t)
            | Ty::Vec(t)
            | Ty::Cow(t)
            | Ty::Signal(t)
            | Ty::ModelList(t, _)
            | Ty::ModelSet(t, _)
            | Ty::Range(t, _) => t.contains_infer(),
            Ty::Result(a, b) | Ty::ModelMap(a, b, _) => a.contains_infer() || b.contains_infer(),
            _ => false,
        }
    }

    /// Mentions a placeholder of a generic definition being checked.
    pub fn contains_opaque(&self) -> bool {
        match self {
            Ty::Opaque(_) => true,
            Ty::Tuple(ts) | Ty::Generic(_, ts) => ts.iter().any(Ty::contains_opaque),
            Ty::ArrayParam(t, n) => t.contains_opaque() || n.contains_opaque(),
            Ty::FnPtr(ps, r) => ps.iter().any(Ty::contains_opaque) || r.contains_opaque(),
            Ty::Array(t, _)
            | Ty::Slice(t)
            | Ty::Ref(_, t)
            | Ty::Option(t)
            | Ty::Vec(t)
            | Ty::Cow(t)
            | Ty::Signal(t)
            | Ty::ModelList(t, _)
            | Ty::ModelSet(t, _)
            | Ty::Range(t, _) => t.contains_opaque(),
            Ty::Result(a, b) | Ty::ModelMap(a, b, _) => a.contains_opaque() || b.contains_opaque(),
            _ => false,
        }
    }

    pub fn contains_error(&self) -> bool {
        match self {
            Ty::Error => true,
            Ty::Tuple(ts) | Ty::Generic(_, ts) => ts.iter().any(Ty::contains_error),
            Ty::ArrayParam(t, n) => t.contains_error() || n.contains_error(),
            Ty::FnPtr(ps, r) => ps.iter().any(Ty::contains_error) || r.contains_error(),
            Ty::Array(t, _)
            | Ty::Slice(t)
            | Ty::Ref(_, t)
            | Ty::Option(t)
            | Ty::Vec(t)
            | Ty::Cow(t)
            | Ty::Signal(t)
            | Ty::ModelList(t, _)
            | Ty::ModelSet(t, _)
            | Ty::Range(t, _) => t.contains_error(),
            Ty::Result(a, b) | Ty::ModelMap(a, b, _) => a.contains_error() || b.contains_error(),
            _ => false,
        }
    }
}

impl fmt::Display for Ty {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ty::Unit => write!(f, "()"),
            Ty::Bool => write!(f, "bool"),
            Ty::Char => write!(f, "char"),
            Ty::Int(i) => write!(f, "{}", i.name()),
            Ty::Float(x) => write!(f, "{}", x.name()),
            Ty::Str => write!(f, "str"),
            Ty::String => write!(f, "String"),
            Ty::Never => write!(f, "!"),
            Ty::Tuple(ts) => {
                write!(f, "(")?;
                for (i, t) in ts.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{t}")?;
                }
                if ts.len() == 1 {
                    write!(f, ",")?;
                }
                write!(f, ")")
            }
            Ty::Array(t, n) => write!(f, "[{t}; {n}]"),
            Ty::Slice(t) => write!(f, "[{t}]"),
            Ty::Ref(m, t) => write!(f, "&{}{t}", if *m { "mut " } else { "" }),
            Ty::Adt(id) => write!(f, "adt#{}", id.0),
            Ty::Generic(id, args) => {
                write!(f, "adt#{}<", id.0)?;
                for (i, t) in args.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{t}")?;
                }
                write!(f, ">")
            }
            Ty::Param(i) => write!(f, "param#{i}"),
            Ty::ConstArg(n) => write!(f, "{n}"),
            Ty::Opaque(i) => write!(f, "opaque#{i}"),
            Ty::ArrayParam(t, n) => write!(f, "[{t}; {n}]"),
            Ty::Option(t) => write!(f, "Option<{t}>"),
            Ty::Result(a, b) => write!(f, "Result<{a}, {b}>"),
            Ty::Vec(t) => write!(f, "Vec<{t}>"),
            Ty::Cow(t) => write!(f, "Cow<'static, [{t}]>"),
            Ty::Signal(t) => write!(f, "Signal<{t}>"),
            Ty::FnPtr(ps, r) => {
                write!(f, "fn(")?;
                for (i, t) in ps.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "{t}")?;
                }
                write!(f, ") -> {r}")
            }
            Ty::Extern(e) => match e.arg {
                Some(arg) => write!(f, "{}<{}>", e.desc.name, ty_ref_name(arg)),
                None => write!(f, "{}", e.desc.name),
            },
            Ty::Model(m) => {
                if !m.prepared {
                    write!(f, "model!(")?;
                }
                write!(f, "{}", m.desc.name)?;
                if !m.args.is_empty() {
                    write!(f, "<")?;
                    for (i, a) in m.args.iter().enumerate() {
                        if i > 0 {
                            write!(f, ", ")?;
                        }
                        write!(f, "{a}")?;
                    }
                    write!(f, ">")?;
                }
                if !m.prepared {
                    write!(f, ")")?;
                }
                Ok(())
            }
            Ty::ModelList(t, handle) => {
                if *handle {
                    write!(f, "ModelListHandle<{t}>")
                } else {
                    write!(f, "ModelList<{t}>")
                }
            }
            Ty::ModelMap(k, v, handle) => {
                if *handle {
                    write!(f, "ModelMapHandle<{k}, {v}>")
                } else {
                    write!(f, "ModelMap<{k}, {v}>")
                }
            }
            Ty::ModelSet(k, handle) => {
                if *handle {
                    write!(f, "ModelSetHandle<{k}>")
                } else {
                    write!(f, "ModelSet<{k}>")
                }
            }
            Ty::Range(t, incl) => write!(f, "Range{}<{t}>", if *incl { "Inclusive" } else { "" }),
            Ty::Infer(_) => write!(f, "_"),
            Ty::Error => write!(f, "{{error}}"),
        }
    }
}

/// How a described type argument reads in Rust.
fn ty_ref_name(t: &mirui_schema::api::TyRef) -> String {
    use mirui_schema::api::TyRef;
    match t {
        TyRef::Bool => "bool".into(),
        TyRef::Char => "char".into(),
        TyRef::I8 => "i8".into(),
        TyRef::I16 => "i16".into(),
        TyRef::I32 => "i32".into(),
        TyRef::I64 => "i64".into(),
        TyRef::Isize => "isize".into(),
        TyRef::U8 => "u8".into(),
        TyRef::U16 => "u16".into(),
        TyRef::U32 => "u32".into(),
        TyRef::U64 => "u64".into(),
        TyRef::Usize => "usize".into(),
        TyRef::F32 => "f32".into(),
        TyRef::F64 => "f64".into(),
        TyRef::Str => "&str".into(),
        TyRef::String => "String".into(),
        TyRef::Named(p) => p.name.into(),
        other => format!("{other:?}"),
    }
}
