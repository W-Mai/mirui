//! Slot layout of THIR types (contracts §1).
//!
//! A slot is one VM `Val`. The rules:
//!
//! - 1 slot: `bool`, `char`, `i8`–`i32`, `u8`–`u32`, `usize`/`isize`, `f32`,
//!   `String` and `&str` handles, `Vec<T>` handles, `fn` pointers, `&T` /
//!   `&mut T` to sized `T`, and native types described as such.
//! - 2 slots: `i64`, `u64`, `f64` (low word first), and `&[T]` / `&mut [T]`
//!   (reference, then length).
//! - 0 slots: `()` and `!`.
//! - Structs and tuples: fields concatenated in declaration order.
//! - `[T; N]`: `N × slots(T)`.
//! - Enums, `Option`, `Result`: one tag slot (the variant's declaration index;
//!   `Option`: None = 0, Some = 1; `Result`: Ok = 0, Err = 1) followed by the
//!   largest variant payload; a variant's fields start right after the tag.
//! - Ranges: start then end.
//! - Native types: `Struct` = sum of its field slots, `Enum` = tag + largest
//!   payload, `Opaque { slots }` = `slots`.
//!
//! `str` and `[T]` are unsized and have no slot count of their own; inference
//! and error types never reach the code generator.

use miril::thir::{AdtKind, Program, Ty};
use mirui_schema::api::{ApiCatalog, TyRef, TypeDesc, TypeKind};

/// Deepest type nesting the layout follows before reporting a cycle.
const MAX_DEPTH: u32 = 64;

/// Layout queries over one program (and optionally the native API catalog
/// used to resolve named native types inside native struct fields).
#[derive(Clone, Copy)]
pub struct Layout<'a> {
    program: &'a Program,
    catalog: Option<&'a dyn ApiCatalog>,
}

impl<'a> Layout<'a> {
    pub fn new(program: &'a Program) -> Self {
        Self {
            program,
            catalog: None,
        }
    }

    /// The native API catalog, when one was given.
    pub fn catalog(&self) -> Option<&'a dyn ApiCatalog> {
        self.catalog
    }

    pub fn with_catalog(mut self, catalog: &'a dyn ApiCatalog) -> Self {
        self.catalog = Some(catalog);
        self
    }

    pub fn program(&self) -> &'a Program {
        self.program
    }

    /// Number of slots a value of `ty` occupies.
    pub fn slots(&self, ty: &Ty) -> Result<u16, String> {
        let n = self.slots_at(ty, 0)?;
        u16::try_from(n).map_err(|_| format!("type `{ty}` needs {n} slots (limit 65535)"))
    }

    fn slots_at(&self, ty: &Ty, depth: u32) -> Result<u32, String> {
        if depth > MAX_DEPTH {
            return Err(format!("type `{ty}` nests too deeply (recursive type?)"));
        }
        let d = depth + 1;
        Ok(match ty {
            Ty::Unit | Ty::Never => 0,
            Ty::Bool
            | Ty::Char
            | Ty::String
            | Ty::Vec(_)
            | Ty::Signal(_)
            | Ty::FnPtr(..)
            | Ty::Model(_) => 1,
            // Both staged (`(cap, Vec<..>)`) and registered handles (`(owner, child_idx)`)
            // for `ModelList`, `ModelMap`, and `ModelSet` occupy 2 slots.
            Ty::ModelList(..) | Ty::ModelMap(..) | Ty::ModelSet(..) => 2,
            Ty::Int(i) => int_slots(*i)?,
            Ty::Float(f) => match f {
                miril::thir::FloatTy::F32 => 1,
                miril::thir::FloatTy::F64 => 2,
            },
            Ty::Str | Ty::Slice(_) => {
                return Err(format!("unsized type `{ty}` has no slot layout"));
            }
            Ty::Ref(_, inner) => match **inner {
                Ty::Slice(_) => 2,
                _ => 1,
            },
            Ty::Tuple(ts) => {
                let mut n = 0;
                for t in ts {
                    n += self.slots_at(t, d)?;
                }
                n
            }
            Ty::Array(t, len) => self.slots_at(t, d)? * len,
            Ty::Range(t, _) => self.slots_at(t, d)? * 2,
            Ty::Option(_) | Ty::Result(..) | Ty::Cow(_) | Ty::Adt(_) => {
                let variants = self.variants(ty)?;
                let mut max = 0;
                let mut sum_single = 0;
                for fields in &variants {
                    let mut n = 0;
                    for f in fields {
                        n += self.slots_at(f, d)?;
                    }
                    max = max.max(n);
                    sum_single = n;
                }
                if self.is_enum(ty)? {
                    1 + max
                } else {
                    sum_single
                }
            }
            Ty::Extern(e) => self.desc_slots(e.desc, d)?,
            Ty::Infer(_)
            | Ty::Error
            | Ty::Generic(..)
            | Ty::Param(_)
            | Ty::ConstArg(_)
            | Ty::Opaque(_)
            | Ty::ArrayParam(..) => {
                return Err(format!("type `{ty}` reached code generation"));
            }
        })
    }

    /// Whether values of `ty` own a string or vector (a `Vec` of them
    /// releases its elements when it is dropped).
    pub fn owns_heap(&self, ty: &Ty) -> Result<bool, String> {
        self.owns_heap_at(ty, 0)
    }

    fn owns_heap_at(&self, ty: &Ty, depth: u32) -> Result<bool, String> {
        if depth > MAX_DEPTH {
            return Err(format!("type `{ty}` nests too deeply (recursive type?)"));
        }
        Ok(match ty {
            Ty::String
            | Ty::Vec(_)
            | Ty::Cow(_)
            | Ty::ModelList(_, false)
            | Ty::ModelMap(_, _, false)
            | Ty::ModelSet(_, false) => true,
            Ty::Array(t, _) => self.owns_heap_at(t, depth + 1)?,
            Ty::Tuple(_) | Ty::Range(..) | Ty::Option(_) | Ty::Result(..) | Ty::Adt(_) => {
                for fields in self.variants(ty)? {
                    for f in &fields {
                        if self.owns_heap_at(f, depth + 1)? {
                            return Ok(true);
                        }
                    }
                }
                false
            }
            _ => false,
        })
    }

    /// Whether values of `ty` are plain bits throughout, so a native may
    /// copy, compare and drop them without looking inside: no string,
    /// vector, reference, closure, model handle or native object anywhere.
    pub fn is_plain(&self, ty: &Ty) -> Result<bool, String> {
        self.is_plain_at(ty, 0)
    }

    fn is_plain_at(&self, ty: &Ty, depth: u32) -> Result<bool, String> {
        if depth > MAX_DEPTH {
            return Err(format!("type `{ty}` nests too deeply (recursive type?)"));
        }
        Ok(match ty {
            Ty::Unit | Ty::Never | Ty::Bool | Ty::Char | Ty::Int(_) | Ty::Float(_) => true,
            Ty::Array(t, _) | Ty::Range(t, _) => self.is_plain_at(t, depth + 1)?,
            Ty::Tuple(_) | Ty::Option(_) | Ty::Result(..) | Ty::Adt(_) => {
                for fields in self.variants(ty)? {
                    for f in &fields {
                        if !self.is_plain_at(f, depth + 1)? {
                            return Ok(false);
                        }
                    }
                }
                true
            }
            _ => false,
        })
    }

    /// Whether values of `ty` carry a tag slot.
    pub fn is_enum(&self, ty: &Ty) -> Result<bool, String> {
        Ok(match ty {
            Ty::Option(_) | Ty::Result(..) | Ty::Cow(_) => true,
            Ty::Adt(def) => self.adt(*def)?.kind == AdtKind::Enum,
            Ty::Extern(e) => matches!(e.desc.kind, TypeKind::Enum { .. }),
            _ => false,
        })
    }

    fn adt(&self, def: miril::hir::DefId) -> Result<&'a miril::thir::AdtDef, String> {
        self.program
            .adt(def)
            .ok_or_else(|| format!("unknown ADT #{}", def.0))
    }

    /// Field types per variant (a struct or tuple has one variant).
    pub fn variants(&self, ty: &Ty) -> Result<Vec<Vec<Ty>>, String> {
        Ok(match ty {
            Ty::Option(t) => vec![vec![], vec![(**t).clone()]],
            Ty::Result(a, b) => vec![vec![(**a).clone()], vec![(**b).clone()]],
            Ty::Cow(t) => vec![
                vec![Ty::Ref(false, Box::new(Ty::Slice(t.clone())))],
                vec![Ty::Vec(t.clone())],
            ],
            Ty::Adt(def) => self
                .adt(*def)?
                .variants
                .iter()
                .map(|v| v.fields.iter().map(|f| f.ty.clone()).collect())
                .collect(),
            Ty::Tuple(ts) => vec![ts.clone()],
            Ty::Extern(e) => {
                let fields = |fs: &[mirui_schema::api::FieldDesc]| {
                    fs.iter()
                        .map(|f| self.ty_of_ref(&f.ty))
                        .collect::<Result<Vec<_>, _>>()
                };
                match e.desc.kind {
                    TypeKind::Struct { fields: fs, .. } => vec![fields(fs)?],
                    TypeKind::Enum { variants } => variants
                        .iter()
                        .map(|v| fields(v.fields))
                        .collect::<Result<_, _>>()?,
                    _ => return Err(format!("type `{ty}` has no fields")),
                }
            }
            // Lowered as the tuple `(start, end)`.
            Ty::Range(t, _) => vec![vec![(**t).clone(), (**t).clone()]],
            other => return Err(format!("type `{other}` has no fields")),
        })
    }

    /// The type a native field written in an API description has.
    fn ty_of_ref(&self, r: &TyRef) -> Result<Ty, String> {
        use miril::thir::{ExternTy, FloatTy, IntTy};
        let boxed = |r: &TyRef| self.ty_of_ref(r).map(Box::new);
        Ok(match r {
            TyRef::Unit => Ty::Unit,
            TyRef::Bool => Ty::Bool,
            TyRef::Char => Ty::Char,
            TyRef::I8 => Ty::Int(IntTy::I8),
            TyRef::I16 => Ty::Int(IntTy::I16),
            TyRef::I32 => Ty::Int(IntTy::I32),
            TyRef::I64 => Ty::Int(IntTy::I64),
            TyRef::Isize => Ty::Int(IntTy::Isize),
            TyRef::U8 => Ty::Int(IntTy::U8),
            TyRef::U16 => Ty::Int(IntTy::U16),
            TyRef::U32 => Ty::Int(IntTy::U32),
            TyRef::U64 => Ty::Int(IntTy::U64),
            TyRef::Usize => Ty::Int(IntTy::Usize),
            TyRef::F32 => Ty::Float(FloatTy::F32),
            TyRef::F64 => Ty::Float(FloatTy::F64),
            TyRef::Str => Ty::Ref(false, Box::new(Ty::Str)),
            TyRef::String => Ty::String,
            TyRef::Into(t) => return self.ty_of_ref(t),
            // Crosses as a slice of the caller's array or `Vec`.
            TyRef::IntoIter(t) => Ty::Ref(false, Box::new(Ty::Slice(boxed(t)?))),
            // `core::num::NonZero*`, which the prelude defines.
            TyRef::Named(p) if p.namespace == "core" => {
                let adt = self
                    .program
                    .adts
                    .iter()
                    .find(|a| a.name == p.name)
                    .ok_or_else(|| format!("type `core::{}` is not in the program", p.name))?;
                Ty::Adt(adt.def)
            }
            TyRef::Named(p) => {
                if let Some(desc) = self.catalog.and_then(|c| c.find_model(p.namespace, p.name)) {
                    Ty::Model(miril::thir::ModelTy {
                        namespace: p.namespace,
                        desc,
                        prepared: false,
                        args: p
                            .args
                            .iter()
                            .map(|a| self.ty_of_ref(a))
                            .collect::<Result<_, _>>()?,
                    })
                } else {
                    let desc = self
                        .catalog
                        .and_then(|c| c.find_type(p.namespace, p.name))
                        .ok_or_else(|| format!("native type `{}` is not described", p.name))?;
                    Ty::Extern(ExternTy {
                        namespace: p.namespace,
                        desc,
                        arg: ExternTy::arg_of(p.args),
                    })
                }
            }
            TyRef::Option(t) => Ty::Option(boxed(t)?),
            TyRef::Result(a, b) => Ty::Result(boxed(a)?, boxed(b)?),
            TyRef::Tuple([]) => Ty::Unit,
            TyRef::Tuple(ts) => Ty::Tuple(
                ts.iter()
                    .map(|t| self.ty_of_ref(t))
                    .collect::<Result<_, _>>()?,
            ),
            TyRef::Array(t, n) => Ty::Array(boxed(t)?, *n),
            // Unsized: a parameter is `Ref(&Slice(T))` or `RefMut(&Slice(T))`.
            TyRef::Slice(t) => Ty::Slice(boxed(t)?),
            TyRef::Ref(t) => Ty::Ref(false, boxed(t)?),
            TyRef::RefMut(t) => Ty::Ref(true, boxed(t)?),
            TyRef::Vec(t) | TyRef::BoundedVec(t, _) => Ty::Vec(boxed(t)?),
            TyRef::FnPtr(ps, ret) => Ty::FnPtr(
                ps.iter()
                    .map(|t| self.ty_of_ref(t))
                    .collect::<Result<_, _>>()?,
                boxed(ret)?,
            ),
            TyRef::Closure(..) | TyRef::Generic(_) | TyRef::Param(_) => {
                return Err("a closure or a type parameter is not a field type".into());
            }
            TyRef::Cow(t) => Ty::Cow(boxed(t)?),
        })
    }

    /// Slot offset of field `field` of `variant` inside a value of `ty`
    /// (structs and tuples use variant 0; enum fields start after the tag).
    pub fn field_offset(&self, ty: &Ty, variant: u32, field: u32) -> Result<u16, String> {
        let variants = self.variants(ty)?;
        let fields = variants
            .get(variant as usize)
            .ok_or_else(|| format!("type `{ty}` has no variant {variant}"))?;
        if field as usize >= fields.len() {
            return Err(format!("variant {variant} of `{ty}` has no field {field}"));
        }
        let mut off = u16::from(self.is_enum(ty)?);
        for f in &fields[..field as usize] {
            off += self.slots(f)?;
        }
        Ok(off)
    }

    /// Slots of the fields of one variant (without the tag).
    pub fn payload_slots(&self, ty: &Ty, variant: u32) -> Result<u16, String> {
        let variants = self.variants(ty)?;
        let fields = variants
            .get(variant as usize)
            .ok_or_else(|| format!("type `{ty}` has no variant {variant}"))?;
        let mut n = 0u16;
        for f in fields {
            n += self.slots(f)?;
        }
        Ok(n)
    }

    /// Element type and length of an array.
    pub fn array_elem(&self, ty: &Ty) -> Result<(u16, u32), String> {
        match ty {
            Ty::Array(t, n) => Ok((self.slots(t)?, *n)),
            other => Err(format!("`{other}` is not an array")),
        }
    }

    fn desc_slots(&self, desc: &TypeDesc, depth: u32) -> Result<u32, String> {
        if depth > MAX_DEPTH {
            return Err(format!("native type `{}` nests too deeply", desc.name));
        }
        Ok(match desc.kind {
            TypeKind::Opaque { slots } | TypeKind::Packed { slots, .. } => u32::from(slots),
            TypeKind::Struct { fields, .. } => {
                let mut n = 0;
                for f in fields {
                    n += self.tyref_slots_at(&f.ty, depth + 1)?;
                }
                n
            }
            TypeKind::Enum { variants } => {
                let mut max = 0;
                for v in variants {
                    let mut n = 0;
                    for f in v.fields {
                        n += self.tyref_slots_at(&f.ty, depth + 1)?;
                    }
                    max = max.max(n);
                }
                1 + max
            }
        })
    }

    /// Slots of a type written in an API description.
    pub fn tyref_slots(&self, ty: &TyRef) -> Result<u16, String> {
        let n = self.tyref_slots_at(ty, 0)?;
        u16::try_from(n).map_err(|_| format!("native type needs {n} slots (limit 65535)"))
    }

    fn tyref_slots_at(&self, ty: &TyRef, depth: u32) -> Result<u32, String> {
        if depth > MAX_DEPTH {
            return Err("native type nests too deeply".into());
        }
        let d = depth + 1;
        Ok(match ty {
            TyRef::Unit => 0,
            TyRef::I64 | TyRef::U64 | TyRef::F64 => 2,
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
            | TyRef::Str
            | TyRef::String
            | TyRef::Vec(_)
            | TyRef::FnPtr(..) => 1,
            TyRef::Into(t) => self.tyref_slots_at(t, d)?,
            // `core::num::NonZero*`: one integer.
            TyRef::Named(path) if path.namespace == "core" => 1,
            TyRef::Named(path) => {
                if self
                    .catalog
                    .and_then(|c| c.find_model(path.namespace, path.name))
                    .is_some()
                {
                    return Ok(1);
                }
                let desc = self
                    .catalog
                    .and_then(|c| c.find_type(path.namespace, path.name))
                    .ok_or_else(|| {
                        format!("native type `{}::{}` is unknown", path.namespace, path.name)
                    })?;
                self.desc_slots(desc, d)?
            }
            TyRef::Option(t) => 1 + self.tyref_slots_at(t, d)?,
            TyRef::Result(a, b) => 1 + self.tyref_slots_at(a, d)?.max(self.tyref_slots_at(b, d)?),
            TyRef::Tuple(ts) => {
                let mut n = 0;
                for t in *ts {
                    n += self.tyref_slots_at(t, d)?;
                }
                n
            }
            TyRef::Array(t, n) => self.tyref_slots_at(t, d)? * n,
            TyRef::Slice(_) => return Err("unsized native type `[T]` has no slot layout".into()),
            TyRef::Ref(t) | TyRef::RefMut(t) => match t {
                TyRef::Slice(_) => 2,
                _ => 1,
            },
            TyRef::IntoIter(_) => 2,
            // A tag, then a constant's reference and length or a vector.
            TyRef::Cow(_) => 3,
            TyRef::BoundedVec(t, n) => 1 + self.tyref_slots_at(t, d)? * n,
            TyRef::Closure(..) => 2,
            TyRef::Generic(_) => {
                return Err("a generic native type is sized by each call site".into());
            }
            // An erased value crosses padded to the erased width.
            TyRef::Param(_) => u32::from(mirui::api::MAX_ERASED_SLOTS),
        })
    }
}

fn int_slots(i: miril::thir::IntTy) -> Result<u32, String> {
    use miril::thir::IntTy::*;
    Ok(match i {
        I64 | U64 => 2,
        I128 | U128 => return Err("128-bit integers are not supported".into()),
        _ => 1,
    })
}

/// [`Layout::slots`] without a catalog.
pub fn slots(program: &Program, ty: &Ty) -> Result<u16, String> {
    Layout::new(program).slots(ty)
}

/// [`Layout::field_offset`] without a catalog.
pub fn field_offset(program: &Program, ty: &Ty, variant: u32, field: u32) -> Result<u16, String> {
    Layout::new(program).field_offset(ty, variant, field)
}

#[cfg(test)]
mod tests {
    use super::*;
    use miril::hir::DefId;
    use miril::thir::{AdtDef, ExternTy, FieldDef, FloatTy, IntTy, VariantDef};
    use mirui_schema::api::{Derives, FieldDesc, Shape, TypePath, VariantDesc};

    fn field(name: &str, ty: Ty) -> FieldDef {
        FieldDef {
            name: name.into(),
            ty,
        }
    }

    fn variant(name: &str, fields: Vec<FieldDef>, discriminant: i128) -> VariantDef {
        VariantDef {
            name: name.into(),
            fields,
            discriminant,
        }
    }

    fn program() -> Program {
        let point = AdtDef {
            def: DefId(1),
            name: "Point".into(),
            kind: AdtKind::Struct,
            variants: vec![variant(
                "Point",
                vec![
                    field("x", Ty::Int(IntTy::I32)),
                    field("big", Ty::Int(IntTy::I64)),
                    field("y", Ty::Float(FloatTy::F32)),
                ],
                0,
            )],
            is_model: false,
            is_dynamic_model: false,
            watches: Vec::new(),
            is_copy: true,
        };
        let shape = AdtDef {
            def: DefId(2),
            name: "Shape".into(),
            kind: AdtKind::Enum,
            variants: vec![
                variant("Empty", vec![], 0),
                variant("Circle", vec![field("r", Ty::Float(FloatTy::F64))], 1),
                variant(
                    "Line",
                    vec![field("a", Ty::Adt(DefId(1))), field("w", Ty::Bool)],
                    2,
                ),
            ],
            is_model: false,
            is_dynamic_model: false,
            watches: Vec::new(),
            is_copy: true,
        };
        let unit = AdtDef {
            def: DefId(3),
            name: "Marker".into(),
            kind: AdtKind::Struct,
            variants: vec![variant("Marker", vec![], 0)],
            is_model: false,
            is_dynamic_model: false,
            watches: Vec::new(),
            is_copy: true,
        };
        Program {
            adts: vec![point, shape, unit],
            ..Program::default()
        }
    }

    #[test]
    fn scalars() {
        let p = program();
        let one = [
            Ty::Bool,
            Ty::Char,
            Ty::Int(IntTy::I8),
            Ty::Int(IntTy::I16),
            Ty::Int(IntTy::I32),
            Ty::Int(IntTy::U8),
            Ty::Int(IntTy::U16),
            Ty::Int(IntTy::U32),
            Ty::Int(IntTy::Usize),
            Ty::Int(IntTy::Isize),
            Ty::Float(FloatTy::F32),
            Ty::String,
            Ty::reference(false, Ty::Str),
            Ty::reference(true, Ty::Int(IntTy::I64)),
            Ty::Vec(Box::new(Ty::Int(IntTy::I64))),
            Ty::FnPtr(vec![Ty::Int(IntTy::I64)], Box::new(Ty::Int(IntTy::I64))),
        ];
        for t in one {
            assert_eq!(slots(&p, &t), Ok(1), "{t}");
        }
        for t in [
            Ty::Int(IntTy::I64),
            Ty::Int(IntTy::U64),
            Ty::Float(FloatTy::F64),
            Ty::reference(false, Ty::Slice(Box::new(Ty::Int(IntTy::I64)))),
        ] {
            assert_eq!(slots(&p, &t), Ok(2), "{t}");
        }
        assert_eq!(slots(&p, &Ty::Unit), Ok(0));
        assert_eq!(slots(&p, &Ty::Never), Ok(0));
    }

    #[test]
    fn unsized_and_error_types_fail() {
        let p = program();
        for t in [
            Ty::Str,
            Ty::Slice(Box::new(Ty::Bool)),
            Ty::Error,
            Ty::Infer(miril::thir::ty::TyVar(0)),
            Ty::Int(IntTy::I128),
            Ty::Adt(DefId(99)),
        ] {
            assert!(slots(&p, &t).is_err(), "{t}");
        }
    }

    #[test]
    fn structs_tuples_arrays() {
        let p = program();
        let point = Ty::Adt(DefId(1));
        assert_eq!(slots(&p, &point), Ok(4));
        assert_eq!(field_offset(&p, &point, 0, 0), Ok(0));
        assert_eq!(field_offset(&p, &point, 0, 1), Ok(1));
        assert_eq!(field_offset(&p, &point, 0, 2), Ok(3));
        assert!(field_offset(&p, &point, 0, 3).is_err());
        assert_eq!(slots(&p, &Ty::Adt(DefId(3))), Ok(0));

        let tup = Ty::Tuple(vec![Ty::Bool, Ty::Int(IntTy::U64), point.clone()]);
        assert_eq!(slots(&p, &tup), Ok(7));
        assert_eq!(field_offset(&p, &tup, 0, 2), Ok(3));

        assert_eq!(slots(&p, &Ty::Array(Box::new(point.clone()), 3)), Ok(12));
        assert_eq!(
            slots(
                &p,
                &Ty::Array(Box::new(Ty::Array(Box::new(Ty::Int(IntTy::U8)), 4)), 2)
            ),
            Ok(8)
        );
        assert_eq!(slots(&p, &Ty::Array(Box::new(Ty::Bool), 0)), Ok(0));
        assert_eq!(
            slots(&p, &Ty::Range(Box::new(Ty::Int(IntTy::I64)), false)),
            Ok(4)
        );
        let range = Ty::Range(Box::new(Ty::Int(IntTy::I64)), true);
        assert_eq!(field_offset(&p, &range, 0, 1), Ok(2));
    }

    #[test]
    fn enums() {
        let p = program();
        let l = Layout::new(&p);
        let shape = Ty::Adt(DefId(2));
        // tag + max(0, 2, 4 + 1)
        assert_eq!(l.slots(&shape), Ok(6));
        assert_eq!(l.field_offset(&shape, 1, 0), Ok(1));
        assert_eq!(l.field_offset(&shape, 2, 1), Ok(5));
        assert_eq!(l.payload_slots(&shape, 0), Ok(0));
        assert_eq!(l.payload_slots(&shape, 2), Ok(5));

        let opt = Ty::Option(Box::new(Ty::Int(IntTy::I64)));
        assert_eq!(l.slots(&opt), Ok(3));
        assert_eq!(l.field_offset(&opt, 1, 0), Ok(1));
        assert_eq!(l.slots(&Ty::Option(Box::new(opt.clone()))), Ok(4));
        let res = Ty::Result(Box::new(Ty::Bool), Box::new(Ty::Adt(DefId(1))));
        assert_eq!(l.slots(&res), Ok(5));
        assert_eq!(l.field_offset(&res, 0, 0), Ok(1));
        assert_eq!(l.field_offset(&res, 1, 0), Ok(1));
        assert_eq!(l.slots(&Ty::Option(Box::new(Ty::Unit))), Ok(1));
    }

    static VEC2_FIELDS: [FieldDesc; 2] = [
        FieldDesc {
            name: "x",
            ty: TyRef::F32,
        },
        FieldDesc {
            name: "y",
            ty: TyRef::I64,
        },
    ];
    static VEC2: TypeDesc = TypeDesc {
        name: "Vec2",
        generics: &[],
        kind: TypeKind::Struct {
            shape: Shape::Named,
            fields: &VEC2_FIELDS,
        },
        derives: Derives::NONE,
    };
    static HANDLE: TypeDesc = TypeDesc {
        name: "Handle",
        generics: &[],
        kind: TypeKind::Opaque { slots: 3 },
        derives: Derives::NONE,
    };
    static NAMED_FIELD: [FieldDesc; 1] = [FieldDesc {
        name: "h",
        ty: TyRef::Named(TypePath::new("test", "Handle")),
    }];
    static EV_VARIANTS: [VariantDesc; 2] = [
        VariantDesc {
            name: "A",
            discriminant: 0,
            shape: Shape::Unit,
            fields: &[],
        },
        VariantDesc {
            name: "B",
            discriminant: 1,
            shape: Shape::Tuple,
            fields: &VEC2_FIELDS,
        },
    ];
    static EV: TypeDesc = TypeDesc {
        name: "Ev",
        generics: &[],
        kind: TypeKind::Enum {
            variants: &EV_VARIANTS,
        },
        derives: Derives::NONE,
    };
    static WRAP: TypeDesc = TypeDesc {
        name: "Wrap",
        generics: &[],
        kind: TypeKind::Struct {
            shape: Shape::Named,
            fields: &NAMED_FIELD,
        },
        derives: Derives::NONE,
    };

    #[test]
    fn extern_types() {
        let p = program();
        let ext = |desc: &'static TypeDesc| {
            Ty::Extern(ExternTy {
                namespace: "test",
                desc,
                arg: None,
            })
        };
        assert_eq!(slots(&p, &ext(&VEC2)), Ok(3));
        assert_eq!(slots(&p, &ext(&HANDLE)), Ok(3));
        assert_eq!(slots(&p, &ext(&EV)), Ok(4));
        // A named field needs the catalog.
        assert!(slots(&p, &ext(&WRAP)).is_err());

        let l = Layout::new(&p);
        assert_eq!(l.tyref_slots(&TyRef::Option(&TyRef::U64)), Ok(3));
        assert_eq!(l.tyref_slots(&TyRef::Ref(&TyRef::Slice(&TyRef::U8))), Ok(2));
        assert_eq!(l.tyref_slots(&TyRef::BoundedVec(&TyRef::I64, 4)), Ok(9));
        assert_eq!(
            l.tyref_slots(&TyRef::Result(
                &TyRef::Unit,
                &TyRef::Tuple(&[TyRef::Bool, TyRef::F64])
            )),
            Ok(4)
        );
    }
}
