//! Values crossing into code the role lowering compiles.
//!
//! The role lowering keeps a value in one `Val`: `Option` as the inner value
//! or `Val::NONE`, `Result` as the value with the error bit for `Err`, and
//! an enum as `Val::enum_val(type_id, discriminant)` or, with a payload,
//! `Val::enum_payload`. Model fields it declares and the arguments and
//! results of functions it calls use that form; generated code converts
//! at those points to and from the slot layout ([`crate::layout`]).

use miril::thir::{AdtKind, Ty};

use super::func::{FnCx, R};
use super::ops::{self, CmpOp, Inst, NumKind, Op};
use super::{ConstSlot, ModCx};

/// How a value of one type is held in a single role-lowering `Val`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Repr {
    /// The same one slot.
    Direct,
    /// `Option<T>`: inner representation and slot count.
    Option(Box<Repr>, u16),
    /// `Result<T, E>`: `Ok` and `Err` representations and slot counts.
    Result(Box<(Repr, u16, Repr, u16)>),
    /// A user enum: the role lowering's type id, per variant its payload
    /// (at most one field), and the payload area in slots.
    Enum {
        type_id: u16,
        variants: Vec<Option<(Repr, u16)>>,
        payload: u16,
    },
}

impl ModCx<'_> {
    /// The role-lowering representation of `ty`, if it has one.
    pub(crate) fn repr(&self, ty: &Ty) -> R<Repr> {
        Ok(match ty {
            Ty::Option(t) => Repr::Option(Box::new(self.repr(t)?), self.slots(t)?),
            Ty::Result(a, b) => Repr::Result(Box::new((
                self.repr(a)?,
                self.slots(a)?,
                self.repr(b)?,
                self.slots(b)?,
            ))),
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
                        [f] => Some((self.repr(&f.ty)?, self.slots(&f.ty)?)),
                        _ => {
                            return Err(format!(
                                "variant `{}::{}` has more than one field, which role code \
                                 cannot hold",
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

    /// `[val] -> [slots]`: unpack a role-lowering value.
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

    /// `[slots] -> [val]`: pack into a role-lowering value.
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
