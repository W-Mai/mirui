//! Types known to the checker and their unification.

use std::fmt;

use syn::Type;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Int {
    I8,
    I16,
    I32,
    I64,
    I128,
    Isize,
    U8,
    U16,
    U32,
    U64,
    U128,
    Usize,
}

impl Int {
    pub(super) fn named(name: &str) -> Option<Self> {
        Some(match name {
            "i8" => Self::I8,
            "i16" => Self::I16,
            "i32" => Self::I32,
            "i64" => Self::I64,
            "i128" => Self::I128,
            "isize" => Self::Isize,
            "u8" => Self::U8,
            "u16" => Self::U16,
            "u32" => Self::U32,
            "u64" => Self::U64,
            "u128" => Self::U128,
            "usize" => Self::Usize,
            _ => return None,
        })
    }

    pub(super) fn signed(self) -> bool {
        matches!(
            self,
            Self::I8 | Self::I16 | Self::I32 | Self::I64 | Self::I128 | Self::Isize
        )
    }

    fn name(self) -> &'static str {
        match self {
            Self::I8 => "i8",
            Self::I16 => "i16",
            Self::I32 => "i32",
            Self::I64 => "i64",
            Self::I128 => "i128",
            Self::Isize => "isize",
            Self::U8 => "u8",
            Self::U16 => "u16",
            Self::U32 => "u32",
            Self::U64 => "u64",
            Self::U128 => "u128",
            Self::Usize => "usize",
        }
    }
}

/// `Any` stands for every type the checker cannot see, and matches everything.
/// References are not tracked, except that a borrowed `String` is a `str`.
#[derive(Clone, PartialEq)]
pub(super) enum Ty {
    Any,
    Never,
    Unit,
    Bool,
    Str,
    String,
    Int(Int),
    F32,
    F64,
    /// An unsuffixed literal whose type is not decided yet.
    Var(usize),
    Fixed,
    Fixed64,
    Color,
    ColorToken,
    Dimension,
    Entity,
    /// An enum, struct or component declared in the module.
    User(String),
    Model(String),
    Option(Box<Ty>),
    Result(Box<Ty>, Box<Ty>),
    Tuple(Vec<Ty>),
    Array(Box<Ty>),
    Range(Box<Ty>),
    /// A `prop!` parameter or `animated!` binding, read with `.get()`.
    Prop(Box<Ty>),
    /// A `query!` parameter, with the type of one row.
    Query(Box<Ty>),
}

#[derive(Clone)]
enum Var {
    Int { signed: bool },
    Float,
    Bound(Ty),
}

#[derive(Default)]
pub(super) struct Vars(Vec<Var>);

impl Vars {
    pub(super) fn int(&mut self) -> Ty {
        self.0.push(Var::Int { signed: false });
        Ty::Var(self.0.len() - 1)
    }

    pub(super) fn float(&mut self) -> Ty {
        self.0.push(Var::Float);
        Ty::Var(self.0.len() - 1)
    }

    pub(super) fn resolve(&self, ty: &Ty) -> Ty {
        match ty {
            Ty::Var(index) => match &self.0[*index] {
                Var::Bound(bound) => self.resolve(bound),
                _ => ty.clone(),
            },
            _ => ty.clone(),
        }
    }

    pub(super) fn is_integer(&self, ty: &Ty) -> bool {
        match self.resolve(ty) {
            Ty::Int(_) => true,
            Ty::Var(index) => matches!(self.0[index], Var::Int { .. }),
            _ => false,
        }
    }

    pub(super) fn is_float(&self, ty: &Ty) -> bool {
        match self.resolve(ty) {
            Ty::F32 | Ty::F64 => true,
            Ty::Var(index) => matches!(self.0[index], Var::Float),
            _ => false,
        }
    }

    /// Record that a value of this type is negated.
    pub(super) fn require_signed(&mut self, ty: &Ty) -> bool {
        match self.resolve(ty) {
            Ty::Int(kind) => kind.signed(),
            Ty::Var(index) => {
                if let Var::Int { signed } = &mut self.0[index] {
                    *signed = true;
                }
                true
            }
            _ => false,
        }
    }

    /// The common type of two values, or `None` when there is none.
    pub(super) fn unify(&mut self, left: &Ty, right: &Ty) -> Option<Ty> {
        let (left, right) = (self.resolve(left), self.resolve(right));
        if left == right {
            return Some(left);
        }
        Some(match (left, right) {
            (Ty::Never, other) | (other, Ty::Never) => other,
            (Ty::Any, other) | (other, Ty::Any) => other,
            (Ty::Prop(_), _) | (_, Ty::Prop(_)) => Ty::Any,
            (Ty::Var(a), Ty::Var(b)) => {
                let merged = match (&self.0[a], &self.0[b]) {
                    (Var::Int { signed: x }, Var::Int { signed: y }) => {
                        Var::Int { signed: *x || *y }
                    }
                    (Var::Float, Var::Float) => Var::Float,
                    _ => return None,
                };
                self.0[b] = merged;
                self.0[a] = Var::Bound(Ty::Var(b));
                Ty::Var(b)
            }
            (Ty::Var(index), other) | (other, Ty::Var(index)) => {
                let fits = match (&self.0[index], &other) {
                    (Var::Int { signed }, Ty::Int(kind)) => !signed || kind.signed(),
                    (Var::Float, Ty::F32 | Ty::F64) => true,
                    _ => false,
                };
                if !fits {
                    return None;
                }
                self.0[index] = Var::Bound(other.clone());
                other
            }
            (Ty::Str, Ty::String) | (Ty::String, Ty::Str) => Ty::Str,
            (Ty::Option(a), Ty::Option(b)) => Ty::Option(Box::new(self.unify(&a, &b)?)),
            (Ty::Result(a, c), Ty::Result(b, d)) => {
                Ty::Result(Box::new(self.unify(&a, &b)?), Box::new(self.unify(&c, &d)?))
            }
            (Ty::Array(a), Ty::Array(b)) => Ty::Array(Box::new(self.unify(&a, &b)?)),
            (Ty::Range(a), Ty::Range(b)) => Ty::Range(Box::new(self.unify(&a, &b)?)),
            (Ty::Tuple(a), Ty::Tuple(b)) if a.len() == b.len() => {
                let mut items = Vec::with_capacity(a.len());
                for (a, b) in a.iter().zip(&b) {
                    items.push(self.unify(a, b)?);
                }
                Ty::Tuple(items)
            }
            _ => return None,
        })
    }

    pub(super) fn show(&self, ty: &Ty) -> Shown {
        Shown(self.describe(ty))
    }

    fn describe(&self, ty: &Ty) -> std::string::String {
        match self.resolve(ty) {
            Ty::Any | Ty::Prop(_) | Ty::Query(_) => "_".into(),
            Ty::Never => "!".into(),
            Ty::Unit => "()".into(),
            Ty::Bool => "bool".into(),
            Ty::Str => "&str".into(),
            Ty::String => "String".into(),
            Ty::Int(kind) => kind.name().into(),
            Ty::F32 => "f32".into(),
            Ty::F64 => "f64".into(),
            Ty::Var(index) => match self.0[index] {
                Var::Float => "{float}".into(),
                _ => "{integer}".into(),
            },
            Ty::Fixed => "Fixed".into(),
            Ty::Fixed64 => "Fixed64".into(),
            Ty::Color => "Color".into(),
            Ty::ColorToken => "ColorToken".into(),
            Ty::Dimension => "Dimension".into(),
            Ty::Entity => "Entity".into(),
            Ty::User(name) | Ty::Model(name) => name,
            Ty::Option(inner) => format!("Option<{}>", self.describe(&inner)),
            Ty::Result(ok, err) => {
                format!("Result<{}, {}>", self.describe(&ok), self.describe(&err))
            }
            Ty::Tuple(items) => {
                let items: Vec<_> = items.iter().map(|item| self.describe(item)).collect();
                format!("({})", items.join(", "))
            }
            Ty::Array(item) => format!("[{}]", self.describe(&item)),
            Ty::Range(item) => format!("Range<{}>", self.describe(&item)),
        }
    }
}

pub(super) struct Shown(std::string::String);

impl fmt::Display for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Read a written type. `declared` resolves names declared in the module.
pub(super) fn from_syn(ty: &Type, declared: &dyn Fn(&str) -> Option<Ty>) -> Ty {
    match ty {
        Type::Reference(reference) => match from_syn(&reference.elem, declared) {
            // `&String` derefs to `str` and clones to `String`.
            Ty::String => Ty::Any,
            inner => inner,
        },
        Type::Paren(paren) => from_syn(&paren.elem, declared),
        Type::Group(group) => from_syn(&group.elem, declared),
        Type::Tuple(tuple) if tuple.elems.is_empty() => Ty::Unit,
        Type::Tuple(tuple) => Ty::Tuple(
            tuple
                .elems
                .iter()
                .map(|item| from_syn(item, declared))
                .collect(),
        ),
        Type::Array(array) => Ty::Array(Box::new(from_syn(&array.elem, declared))),
        Type::Slice(slice) => Ty::Array(Box::new(from_syn(&slice.elem, declared))),
        Type::Path(path) if path.qself.is_none() => {
            let Some(segment) = path.path.segments.last() else {
                return Ty::Any;
            };
            let name = segment.ident.to_string();
            let arguments: Vec<Ty> = match &segment.arguments {
                syn::PathArguments::AngleBracketed(args) => args
                    .args
                    .iter()
                    .filter_map(|arg| match arg {
                        syn::GenericArgument::Type(ty) => Some(from_syn(ty, declared)),
                        _ => None,
                    })
                    .collect(),
                _ => Vec::new(),
            };
            if let Some(ty) = declared(&name) {
                return ty;
            }
            if let Some(kind) = Int::named(&name) {
                return Ty::Int(kind);
            }
            match (name.as_str(), arguments.as_slice()) {
                ("bool", []) => Ty::Bool,
                ("f32", []) => Ty::F32,
                ("f64", []) => Ty::F64,
                ("str", []) => Ty::Str,
                ("String", []) => Ty::String,
                ("Fixed", []) => Ty::Fixed,
                ("Fixed64", []) => Ty::Fixed64,
                ("Color", []) => Ty::Color,
                ("ColorToken", []) => Ty::ColorToken,
                ("Dimension", []) => Ty::Dimension,
                ("Entity", []) => Ty::Entity,
                ("Option", [inner]) => Ty::Option(Box::new(inner.clone())),
                ("Result", [ok, err]) => Ty::Result(Box::new(ok.clone()), Box::new(err.clone())),
                _ => Ty::Any,
            }
        }
        _ => Ty::Any,
    }
}
