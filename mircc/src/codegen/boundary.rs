//! Values crossing the single-`Val` wire boundary (model fields, host-callable
//! model methods, and event/system entry points).
//!
//! The single-`Val` wire ABI keeps a value in one `Val`: `Option` as the inner
//! value or `Val::NONE`, `Result` as the value with the error bit for `Err`, and
//! an enum as `Val::enum_val(type_id, discriminant)` or, with a payload,
//! `Val::enum_payload`. Generated code converts at those boundaries to and from
//! the multi-slot layout ([`crate::layout`]).

use std::collections::BTreeMap;

use miril::thir::{AdtKind, FloatTy, IntTy, Program, Ty};
use mirui_schema::api::TypeKind;

use super::func::{FnCx, R};
use super::ops::{self, CmpOp, Inst, NumKind, Op};
use super::{ConstSlot, ModCx};
use crate::layout::Layout;

/// How a value of one type is held in a single wire-ABI `Val`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Repr {
    /// The same one slot.
    Direct,
    /// `Option<T>`: inner representation and slot count.
    Option(Box<Repr>, u16),
    /// `Result<T, E>`: `Ok` and `Err` representations and slot counts.
    Result(Box<(Repr, u16, Repr, u16)>),
    /// A user enum: its wire-schema type id, per variant its payload
    /// (at most one field), and the payload area in slots.
    Enum {
        type_id: u16,
        variants: Vec<Option<(Repr, u16)>>,
        payload: u16,
    },
}

/// Single source of truth for how a `#[model]` field is stored in `DynamicModelSlot`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FieldStorage {
    /// Stored in 1 `ModelFieldSchema` slot with single-`Val` wire representation
    /// (`Repr::Direct`, `Repr::Option`, or `Repr::Enum`).
    Boxed(Repr),
    /// Stored across `k` consecutive raw `ModelFieldSchema` slots (`Place::Model`).
    RawSlots(u16),
}

impl FieldStorage {
    pub(crate) const fn slot_count(&self) -> u16 {
        match self {
            Self::Boxed(_) => 1,
            Self::RawSlots(k) => *k,
        }
    }
}

pub(crate) fn resolve_enum_type_id(enum_ids: &BTreeMap<String, u16>, name: &str) -> Option<u16> {
    enum_ids.get(name).copied().or_else(|| {
        enum_ids
            .iter()
            .find(|(k, _)| k.rsplit("::").next() == Some(name))
            .map(|(_, v)| *v)
    })
}

/// Whether a 1-slot `ty` fits inside `Val::enum_payload` without trapping at runtime.
pub(crate) fn is_enum_payload_packable(program: &Program, ty: &Ty) -> bool {
    match ty {
        Ty::Bool | Ty::Char | Ty::String => true,
        Ty::Ref(false, inner) if matches!(inner.as_ref(), Ty::Str) => true,
        Ty::Int(
            IntTy::I8
            | IntTy::I16
            | IntTy::I32
            | IntTy::Isize
            | IntTy::U8
            | IntTy::U16
            | IntTy::U32
            | IntTy::Usize,
        ) => true,
        Ty::Extern(e) if e.desc.name == "Fixed" => true,
        Ty::Adt(id) => program.adt(*id).is_some_and(|a| {
            a.kind == AdtKind::Enum && a.variants.iter().all(|v| v.fields.is_empty())
        }),
        _ => false,
    }
}

fn is_atomic_single_slot(layout: &Layout<'_>, ty: &Ty) -> Result<bool, String> {
    Ok(match ty {
        Ty::Bool
        | Ty::Char
        | Ty::String
        | Ty::Vec(_)
        | Ty::Signal(_)
        | Ty::Model(_)
        | Ty::FnPtr(..)
        | Ty::Float(FloatTy::F32) => true,
        Ty::Int(
            IntTy::I8
            | IntTy::I16
            | IntTy::I32
            | IntTy::Isize
            | IntTy::U8
            | IntTy::U16
            | IntTy::U32
            | IntTy::Usize,
        ) => true,
        Ty::Ref(..) => layout.slots(ty)? == 1,
        Ty::Extern(e) => matches!(
            e.desc.kind,
            TypeKind::Opaque { slots: 1 } | TypeKind::Packed { slots: 1, .. }
        ),
        _ => false,
    })
}

/// Compute the canonical [`FieldStorage`] for a `#[model]` value field.
pub(crate) fn field_storage(
    layout: &Layout<'_>,
    enum_ids: &BTreeMap<String, u16>,
    ty: &Ty,
) -> R<FieldStorage> {
    match ty {
        Ty::Result(_, _) => Ok(FieldStorage::RawSlots(layout.slots(ty)?)),
        Ty::Option(t) => {
            if !matches!(t.as_ref(), Ty::Option(_) | Ty::Result(_, _))
                && layout.slots(t)? == 1
                && let FieldStorage::Boxed(inner) = field_storage(layout, enum_ids, t)?
            {
                return Ok(FieldStorage::Boxed(Repr::Option(Box::new(inner), 1)));
            }
            Ok(FieldStorage::RawSlots(layout.slots(ty)?))
        }
        Ty::Adt(def)
            if layout
                .program()
                .adt(*def)
                .is_some_and(|a| a.kind == AdtKind::Enum) =>
        {
            let adt = layout.program().adt(*def).ok_or("unknown enum")?;
            if let Some(type_id) = resolve_enum_type_id(enum_ids, &adt.name) {
                let mut variants = Vec::with_capacity(adt.variants.len());
                let mut can_box = true;
                for v in &adt.variants {
                    match v.fields.as_slice() {
                        [] => variants.push(None),
                        [f] if layout.slots(&f.ty)? == 1
                            && is_enum_payload_packable(layout.program(), &f.ty) =>
                        {
                            match field_storage(layout, enum_ids, &f.ty)? {
                                FieldStorage::Boxed(r) => variants.push(Some((r, 1))),
                                FieldStorage::RawSlots(_) => {
                                    can_box = false;
                                    break;
                                }
                            }
                        }
                        _ => {
                            can_box = false;
                            break;
                        }
                    }
                }
                if can_box {
                    let payload = layout.slots(ty)?.saturating_sub(1);
                    return Ok(FieldStorage::Boxed(Repr::Enum {
                        type_id,
                        variants,
                        payload,
                    }));
                }
            }
            Ok(FieldStorage::RawSlots(layout.slots(ty)?))
        }
        t if is_atomic_single_slot(layout, t)? => Ok(FieldStorage::Boxed(Repr::Direct)),
        t => Ok(FieldStorage::RawSlots(layout.slots(t)?)),
    }
}

impl ModCx<'_> {
    /// Canonical model field storage layout shared with [`crate::lower`].
    pub(crate) fn field_storage(&self, ty: &Ty) -> R<FieldStorage> {
        field_storage(&self.layout, &self.enum_ids, ty)
    }

    /// The single-`Val` wire representation of `ty`, if it has one.
    pub(crate) fn repr(&self, ty: &Ty) -> R<Repr> {
        Ok(match ty {
            Ty::Option(t) => {
                if matches!(t.as_ref(), Ty::Option(_) | Ty::Result(_, _)) {
                    return Err(format!("`{ty}` cannot be packed into one wire value"));
                }
                Repr::Option(Box::new(self.repr(t)?), self.slots(t)?)
            }
            Ty::Result(a, b) => {
                if matches!(a.as_ref(), Ty::Result(_, _) | Ty::Option(_))
                    || matches!(b.as_ref(), Ty::Result(_, _) | Ty::Option(_))
                {
                    return Err(format!("`{ty}` cannot be packed into one wire value"));
                }
                Repr::Result(Box::new((
                    self.repr(a)?,
                    self.slots(a)?,
                    self.repr(b)?,
                    self.slots(b)?,
                )))
            }
            Ty::Adt(def)
                if self
                    .program()
                    .adt(*def)
                    .is_some_and(|a| a.kind == AdtKind::Enum) =>
            {
                let adt = self.program().adt(*def).ok_or("unknown enum")?;
                let type_id = self
                    .enum_type_id(&adt.name)
                    .ok_or_else(|| format!("enum `{}` is unknown to role code", adt.name))?;
                let mut variants = Vec::new();
                for v in &adt.variants {
                    variants.push(match v.fields.as_slice() {
                        [] => None,
                        [f] if self.slots(&f.ty)? == 1
                            && is_enum_payload_packable(self.program(), &f.ty) =>
                        {
                            Some((self.repr(&f.ty)?, 1))
                        }
                        _ => {
                            return Err(format!(
                                "variant `{}::{}` cannot be packed into one wire value",
                                adt.name, v.name
                            ));
                        }
                    });
                }
                let payload = self.slots(ty)? - 1;
                Repr::Enum {
                    type_id,
                    variants,
                    payload,
                }
            }
            t if self.slots(t)? == 1 => Repr::Direct,
            t => return Err(format!("`{t}` has no one-value form in role code")),
        })
    }
}

impl FnCx<'_, '_> {
    fn push_units(&mut self, n: u16) -> R {
        for _ in 0..n {
            self.emit(Inst::op(Op::PushUnit), 0, 1)?;
        }
        Ok(())
    }

    /// `[tag] -> [bool]`: whether the tag slot is `k`.
    fn tag_is(&mut self, at: u16, k: u32) -> R {
        self.load_local(at, 1)?;
        self.push_u32(k)?;
        self.emit(ops::cmp(CmpOp::Eq, NumKind::U32), 2, 1)
    }

    /// `[val] -> [slots]`: unpack a single-`Val` wire value.
    pub(crate) fn unbox(&mut self, r: &Repr) -> R {
        match r {
            Repr::Direct => Ok(()),
            Repr::Option(inner, n) => {
                let t = self.alloc_temp(1)?;
                self.store_local(t, 1)?;
                self.load_local(t, 1)?;
                self.emit(Inst::op(Op::IsSome), 1, 1)?;
                let none = self.jump(Op::JumpIfFalse)?;
                let d0 = self.depth;
                self.push_u32(1)?;
                self.load_local(t, 1)?;
                self.unbox(inner)?;
                let end = self.jump(Op::Jump)?;
                self.depth = d0;
                self.patch_here(&[none])?;
                self.push_u32(0)?;
                self.push_units(*n)?;
                self.patch_here(&[end])?;
                self.depth = d0 + 1 + u32::from(*n);
                Ok(())
            }
            Repr::Result(parts) => {
                let (ok, oks, err, errs) = &**parts;
                let area = (*oks).max(*errs);
                let t = self.alloc_temp(1)?;
                self.store_local(t, 1)?;
                self.load_local(t, 1)?;
                self.emit(Inst::op(Op::IsErr), 1, 1)?;
                let is_ok = self.jump(Op::JumpIfFalse)?;
                let d0 = self.depth;
                self.push_u32(1)?;
                self.load_local(t, 1)?;
                self.emit(Inst::op(Op::UnwrapErr), 1, 1)?;
                self.unbox(err)?;
                self.push_units(area - errs)?;
                let end = self.jump(Op::Jump)?;
                self.depth = d0;
                self.patch_here(&[is_ok])?;
                self.push_u32(0)?;
                self.load_local(t, 1)?;
                self.unbox(ok)?;
                self.push_units(area - oks)?;
                self.patch_here(&[end])?;
                self.depth = d0 + 1 + u32::from(area);
                Ok(())
            }
            Repr::Enum {
                variants, payload, ..
            } => {
                if *payload == 0 {
                    return self.emit(Inst::op(Op::EnumDiscriminant), 1, 1);
                }
                let t = self.alloc_temp(2)?;
                self.store_local(t, 1)?;
                self.load_local(t, 1)?;
                self.emit(Inst::op(Op::EnumDiscriminant), 1, 1)?;
                self.store_local(t + 1, 1)?;
                self.load_local(t + 1, 1)?;
                let d0 = self.depth;
                let mut ends = Vec::new();
                for (k, v) in variants.iter().enumerate() {
                    let Some((r, s)) = v else { continue };
                    self.tag_is(t + 1, k as u32)?;
                    let next = self.jump(Op::JumpIfFalse)?;
                    self.load_local(t, 1)?;
                    self.emit(Inst::op(Op::EnumUnwrapPayload), 1, 1)?;
                    self.unbox(r)?;
                    self.push_units(payload - s)?;
                    ends.push(self.jump(Op::Jump)?);
                    self.depth = d0;
                    self.patch_here(&[next])?;
                }
                self.push_units(*payload)?;
                self.patch_here(&ends)?;
                self.depth = d0 + u32::from(*payload);
                Ok(())
            }
        }
    }

    /// `[slots] -> [val]`: pack into a single-`Val` wire value.
    pub(crate) fn boxed(&mut self, r: &Repr) -> R {
        match r {
            Repr::Direct => Ok(()),
            Repr::Option(inner, n) => {
                let t = self.alloc_temp(1 + n)?;
                self.store_local(t, 1 + n)?;
                self.tag_is(t, 0)?;
                let some = self.jump(Op::JumpIfFalse)?;
                let d0 = self.depth;
                self.emit(Inst::op(Op::PushNone), 0, 1)?;
                let end = self.jump(Op::Jump)?;
                self.depth = d0;
                self.patch_here(&[some])?;
                self.load_local(t + 1, *n)?;
                self.boxed(inner)?;
                self.patch_here(&[end])?;
                self.depth = d0 + 1;
                Ok(())
            }
            Repr::Result(parts) => {
                let (ok, oks, err, errs) = &**parts;
                let area = (*oks).max(*errs);
                let t = self.alloc_temp(1 + area)?;
                self.store_local(t, 1 + area)?;
                self.tag_is(t, 0)?;
                let is_err = self.jump(Op::JumpIfFalse)?;
                let d0 = self.depth;
                self.load_local(t + 1, *oks)?;
                self.boxed(ok)?;
                let end = self.jump(Op::Jump)?;
                self.depth = d0;
                self.patch_here(&[is_err])?;
                self.load_local(t + 1, *errs)?;
                self.boxed(err)?;
                self.emit(Inst::op(Op::WrapErr), 1, 1)?;
                self.patch_here(&[end])?;
                self.depth = d0 + 1;
                Ok(())
            }
            Repr::Enum {
                type_id,
                variants,
                payload,
            } => {
                let t = self.alloc_temp(1 + payload)?;
                self.store_local(t, 1 + payload)?;
                let d0 = self.depth;
                let mut ends = Vec::new();
                let last = variants.len().saturating_sub(1);
                for (k, v) in variants.iter().enumerate() {
                    let next = if k < last {
                        self.tag_is(t, k as u32)?;
                        Some(self.jump(Op::JumpIfFalse)?)
                    } else {
                        None
                    };
                    match v {
                        Some((r, s)) => {
                            self.load_local(t + 1, *s)?;
                            self.boxed(r)?;
                            let k = u16::try_from(k).map_err(|_| "too many variants")?;
                            self.emit(Inst::new(Op::MakeEnumPayload, 0, k), 1, 1)?;
                        }
                        // With payloads anywhere, unit variants carry a unit payload.
                        None if *payload > 0 => {
                            self.push_units(1)?;
                            let k = u16::try_from(k).map_err(|_| "too many variants")?;
                            self.emit(Inst::new(Op::MakeEnumPayload, 0, k), 1, 1)?;
                        }
                        None => self.push_slot(ConstSlot::Enum {
                            type_id: *type_id,
                            discriminant: k as u32,
                        })?,
                    }
                    if let Some(next) = next {
                        ends.push(self.jump(Op::Jump)?);
                        self.depth = d0;
                        self.patch_here(&[next])?;
                    }
                }
                self.patch_here(&ends)?;
                self.depth = d0 + 1;
                Ok(())
            }
        }
    }
}
