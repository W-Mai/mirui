//! Patterns: `match`, refutable `let ... else`, and destructuring `let`.
//!
//! A pattern is compiled against a [`Loc`], a place that can be read any
//! number of times without leaving anything on the stack. Tests jump to a
//! failure label; bindings are written as the test proceeds (a later failure
//! simply leaves them unused). For an unsized pattern type (`[T]`, `str`)
//! the location holds the fat value: `(ref, len)` or the string handle.

use miril::thir::{Arm, Expr, Lit, Pat, PatKind, Ty};

use super::func::{FnCx, Place, R};
use super::ops::{self, ArithOp, CmpOp, Inst, NumKind, Op, trap};

#[derive(Clone, Copy, Debug)]
pub(super) enum Loc {
    Local(u16),
    Const(u16),
    /// The place is `extra` slots past the reference stored in local `local`.
    Ref {
        local: u16,
        extra: u16,
    },
    Model {
        selector: u8,
        field: u16,
    },
}

impl Loc {
    fn sub(self, k: u16) -> R<Loc> {
        let add = |o: u16| {
            o.checked_add(k)
                .ok_or_else(|| "slot offset overflow".to_string())
        };
        Ok(match self {
            Loc::Local(o) => Loc::Local(add(o)?),
            Loc::Const(o) => Loc::Const(add(o)?),
            Loc::Ref { local, extra } => Loc::Ref {
                local,
                extra: add(extra)?,
            },
            Loc::Model { selector, field } => Loc::Model {
                selector,
                field: add(field)?,
            },
        })
    }
}

impl FnCx<'_, '_> {
    /// Materialise an expression as a re-readable location.
    fn loc_of(&mut self, e: &Expr) -> R<Loc> {
        Ok(match self.place(e)? {
            Place::Local(o) => Loc::Local(o),
            Place::Const(o) => Loc::Const(o),
            Place::Ref(extra) => {
                let t = self.alloc_temp(1)?;
                self.store_local(t, 1)?;
                Loc::Ref { local: t, extra }
            }
            Place::Model { selector, field } => Loc::Model { selector, field },
            p @ Place::Boxed { .. } => Loc::Local(self.unbox_field(p)?),
            p @ (Place::Component { .. } | Place::NativeComp { .. }) => {
                let n = self.slots(&e.ty)?;
                self.load(p, n, 0)?;
                let t = self.alloc_temp(n)?;
                self.store_local(t, n)?;
                Loc::Local(t)
            }
        })
    }

    fn loc_load(&mut self, loc: Loc, n: u16, k: u16) -> R {
        match loc.sub(k)? {
            Loc::Local(o) => self.load(Place::Local(o), n, 0),
            Loc::Const(o) => self.load(Place::Const(o), n, 0),
            Loc::Ref { local, extra } => {
                self.load_local(local, 1)?;
                self.load(Place::Ref(extra), n, 0)
            }
            Loc::Model { selector, field } => self.load(Place::Model { selector, field }, n, 0),
        }
    }

    fn loc_ref(&mut self, loc: Loc) -> R {
        match loc {
            Loc::Local(o) => self.place_ref(Place::Local(o)),
            Loc::Const(o) => self.place_ref(Place::Const(o)),
            Loc::Ref { local, extra } => {
                self.load_local(local, 1)?;
                self.ref_add(extra)
            }
            Loc::Model { selector, field } => self.place_ref(Place::Model { selector, field }),
        }
    }

    /// Location of the value a reference stored at `loc` points to.
    fn loc_deref(&mut self, loc: Loc) -> R<Loc> {
        Ok(match loc {
            Loc::Local(o) => Loc::Ref { local: o, extra: 0 },
            other => {
                self.loc_load(other, 1, 0)?;
                let t = self.alloc_temp(1)?;
                self.store_local(t, 1)?;
                Loc::Ref { local: t, extra: 0 }
            }
        })
    }

    fn fail_unless(&mut self, fails: &mut Vec<usize>) -> R {
        fails.push(self.jump(Op::JumpIfFalse)?);
        Ok(())
    }

    fn test_tag(&mut self, loc: Loc, ty: &Ty, variant: u32, fails: &mut Vec<usize>) -> R {
        if self.m.layout.variants(ty)?.len() <= 1 {
            return Ok(());
        }
        self.loc_load(loc, 1, 0)?;
        self.push_u32(variant)?;
        self.emit(ops::cmp(CmpOp::Eq, NumKind::U32), 2, 1)?;
        self.fail_unless(fails)
    }

    fn push_lit(&mut self, l: &Lit, ty: &Ty) -> R {
        let e = Expr {
            kind: miril::thir::ExprKind::Lit(l.clone()),
            ty: ty.clone(),
            span: Default::default(),
        };
        self.expr(&e)
    }

    /// Compile `p` against `loc`: falls through on a match, jumps to one of
    /// `fails` otherwise. Depth-neutral.
    pub(super) fn pat(&mut self, p: &Pat, loc: Loc, fails: &mut Vec<usize>) -> R {
        match &p.kind {
            PatKind::Wild => Ok(()),
            PatKind::Binding { local, by_ref, sub } => {
                if let Some(sub) = sub {
                    self.pat(sub, loc, fails)?;
                }
                let (off, lty) = self.local(*local)?;
                let lty = lty.clone();
                let n = self.slots(&lty)?;
                match by_ref {
                    None => {
                        if matches!(p.ty, Ty::Str | Ty::Slice(_)) {
                            return Err(format!("by-value binding of unsized `{}`", p.ty));
                        }
                        self.loc_load(loc, n, 0)?;
                    }
                    Some(_) => match p.ty {
                        // The location already holds the fat reference.
                        Ty::Str | Ty::Slice(_) => self.loc_load(loc, n, 0)?,
                        _ => self.loc_ref(loc)?,
                    },
                }
                self.store_local(off, n)
            }
            PatKind::Lit(Lit::Unit) => Ok(()),
            PatKind::Lit(l) => {
                if matches!(p.ty.peel_refs(), Ty::Str | Ty::String) {
                    self.loc_load(loc, 1, 0)?;
                    if let Ty::Ref(_, inner) = &p.ty
                        && **inner != Ty::Str
                    {
                        self.emit(Inst::new(Op::RefLoad, 1, 0), 1, 1)?;
                    }
                    self.push_lit(l, &Ty::reference(false, Ty::Str))?;
                    self.emit(Inst::op(Op::StrEq), 2, 1)?;
                    return self.fail_unless(fails);
                }
                let k = ops::num_kind(&p.ty)
                    .ok_or_else(|| format!("literal pattern of type `{}`", p.ty))?;
                self.loc_load(loc, k.slots(), 0)?;
                self.push_lit(l, &p.ty)?;
                self.emit(ops::cmp(CmpOp::Eq, k), 2 * u32::from(k.slots()), 1)?;
                self.fail_unless(fails)
            }
            PatKind::Range { lo, hi, inclusive } => {
                let k = ops::num_kind(&p.ty)
                    .ok_or_else(|| format!("range pattern of type `{}`", p.ty))?;
                let w = 2 * u32::from(k.slots());
                if let Some(lo) = lo {
                    self.loc_load(loc, k.slots(), 0)?;
                    self.push_lit(lo, &p.ty)?;
                    self.emit(ops::cmp(CmpOp::Ge, k), w, 1)?;
                    self.fail_unless(fails)?;
                }
                if let Some(hi) = hi {
                    self.loc_load(loc, k.slots(), 0)?;
                    self.push_lit(hi, &p.ty)?;
                    let op = if *inclusive { CmpOp::Le } else { CmpOp::Lt };
                    self.emit(ops::cmp(op, k), w, 1)?;
                    self.fail_unless(fails)?;
                }
                Ok(())
            }
            PatKind::Tuple(ps) => {
                for (i, sp) in ps.iter().enumerate() {
                    let off = self.m.layout.field_offset(&p.ty, 0, i as u32)?;
                    self.pat(sp, loc.sub(off)?, fails)?;
                }
                Ok(())
            }
            PatKind::Adt { variant, fields } => {
                if self.m.layout.is_enum(&p.ty)? {
                    self.test_tag(loc, &p.ty, *variant, fails)?;
                }
                for (fi, sp) in fields {
                    let off = self.m.layout.field_offset(&p.ty, *variant, *fi)?;
                    self.pat(sp, loc.sub(off)?, fails)?;
                }
                Ok(())
            }
            PatKind::LangVariant { variant, value } => {
                self.test_tag(loc, &p.ty, *variant, fails)?;
                if let Some(v) = value {
                    let off = self.m.layout.field_offset(&p.ty, *variant, 0)?;
                    self.pat(v, loc.sub(off)?, fails)?;
                }
                Ok(())
            }
            PatKind::Deref(inner) => match inner.ty {
                Ty::Str | Ty::Slice(_) => self.pat(inner, loc, fails),
                _ => {
                    let target = self.loc_deref(loc)?;
                    self.pat(inner, target, fails)
                }
            },
            PatKind::Slice {
                prefix,
                rest,
                suffix,
            } => self.slice_pat(p, prefix, rest.as_deref(), suffix, loc, fails),
            PatKind::Or(alts) => {
                let Some((last, init)) = alts.split_last() else {
                    return Ok(());
                };
                let mut ok = Vec::new();
                for alt in init {
                    let mut alt_fails = Vec::new();
                    self.pat(alt, loc, &mut alt_fails)?;
                    if self.reachable {
                        ok.push(self.jump(Op::Jump)?);
                    }
                    self.reachable = false;
                    self.patch_here(&alt_fails)?;
                }
                self.pat(last, loc, fails)?;
                let last_reachable = self.reachable;
                self.patch_here(&ok)?;
                self.reachable |= last_reachable;
                Ok(())
            }
        }
    }

    fn slice_pat(
        &mut self,
        p: &Pat,
        prefix: &[Pat],
        rest: Option<&Pat>,
        suffix: &[Pat],
        loc: Loc,
        fails: &mut Vec<usize>,
    ) -> R {
        let (pn, sn) = (prefix.len() as u16, suffix.len() as u16);
        match &p.ty {
            Ty::Array(t, n) => {
                let e = self.slots(t)?;
                let n = u16::try_from(*n).map_err(|_| "array longer than 65535")?;
                if pn + sn > n {
                    return Err("slice pattern longer than the array".into());
                }
                for (i, sp) in prefix.iter().enumerate() {
                    self.pat(sp, loc.sub(e * i as u16)?, fails)?;
                }
                for (j, sp) in suffix.iter().enumerate() {
                    self.pat(sp, loc.sub(e * (n - sn + j as u16))?, fails)?;
                }
                if let Some(r) = rest {
                    self.pat(r, loc.sub(e * pn)?, fails)?;
                }
                Ok(())
            }
            Ty::Slice(t) => {
                let e = self.slots(t)?;
                let e8 = u8::try_from(e)
                    .ok()
                    .filter(|e| *e > 0)
                    .ok_or("slice element must be 1..=255 slots")?;
                // Length test.
                self.loc_load(loc, 1, 1)?;
                self.push_u32(u32::from(pn + sn))?;
                let op = if rest.is_some() { CmpOp::Ge } else { CmpOp::Eq };
                self.emit(ops::cmp(op, NumKind::U32), 2, 1)?;
                self.fail_unless(fails)?;
                let base = match loc {
                    Loc::Local(o) => o,
                    other => {
                        self.loc_load(other, 1, 0)?;
                        let t = self.alloc_temp(1)?;
                        self.store_local(t, 1)?;
                        t
                    }
                };
                let len_at = |cx: &mut Self| cx.loc_load(loc, 1, 1);
                for (i, sp) in prefix.iter().enumerate() {
                    let at = Loc::Ref {
                        local: base,
                        extra: e * i as u16,
                    };
                    self.pat(sp, at, fails)?;
                }
                for (j, sp) in suffix.iter().enumerate() {
                    // ref + (len - (sn - j)) * e
                    self.load_local(base, 1)?;
                    len_at(self)?;
                    len_at(self)?;
                    self.push_u32(u32::from(sn - j as u16))?;
                    self.emit(ops::arith(ArithOp::Sub, NumKind::U32), 2, 1)?;
                    self.emit(Inst::new(Op::IndexRefDyn, e8, 0), 3, 1)?;
                    let t = self.alloc_temp(1)?;
                    self.store_local(t, 1)?;
                    self.pat(sp, Loc::Ref { local: t, extra: 0 }, fails)?;
                }
                match rest.map(|r| &r.kind) {
                    None | Some(PatKind::Wild) => Ok(()),
                    Some(PatKind::Binding {
                        local,
                        by_ref: Some(_),
                        sub: None,
                    }) => {
                        // (ref + pn * e, len - pn - sn)
                        let (off, _) = self.local(*local)?;
                        self.load_local(base, 1)?;
                        self.ref_add(e * pn)?;
                        len_at(self)?;
                        self.push_u32(u32::from(pn + sn))?;
                        self.emit(ops::arith(ArithOp::Sub, NumKind::U32), 2, 1)?;
                        self.store_local(off, 2)
                    }
                    Some(_) => Err("only `..` or `name @ ..` rest patterns on slices".into()),
                }
            }
            t => Err(format!("slice pattern on `{t}`")),
        }
    }

    pub(super) fn match_expr(&mut self, scrutinee: &Expr, arms: &[Arm], ty: &Ty) -> R {
        let n = self.slots(ty)?;
        let loc = self.loc_of(scrutinee)?;
        let d0 = self.depth;
        let entry_reachable = self.reachable;
        let mut ends = Vec::new();
        let mut fails: Vec<usize> = Vec::new();
        for (i, arm) in arms.iter().enumerate() {
            if i > 0 {
                self.reachable = false;
                self.patch_here(&fails)?;
                fails.clear();
            } else {
                self.reachable = entry_reachable;
            }
            self.depth = d0;
            self.pat(&arm.pat, loc, &mut fails)?;
            if let Some(g) = &arm.guard {
                self.expr_n(g, 1)?;
                fails.push(self.jump(Op::JumpIfFalse)?);
            }
            self.expr_n(&arm.body, n)?;
            if self.reachable {
                ends.push(self.jump(Op::Jump)?);
            }
        }
        self.depth = d0;
        self.reachable = arms.is_empty() && entry_reachable;
        self.patch_here(&fails)?;
        if self.reachable {
            self.trap(trap::UNREACHABLE)?;
        }
        self.patch_here(&ends)?;
        self.depth = d0 + u32::from(n);
        Ok(())
    }

    pub(super) fn let_stmt(
        &mut self,
        pat: &Pat,
        init: Option<&Expr>,
        otherwise: Option<&Expr>,
    ) -> R {
        let Some(init) = init else {
            return Ok(());
        };
        if otherwise.is_none() {
            match &pat.kind {
                PatKind::Binding {
                    local,
                    by_ref: None,
                    sub: None,
                } => {
                    let (off, lty) = self.local(*local)?;
                    let _ = lty;
                    return self.expr_into(init, off);
                }
                PatKind::Wild => {
                    let n = self.slots(&init.ty)?;
                    self.expr_n(init, n)?;
                    return self.pop_slots(u32::from(n));
                }
                _ => {}
            }
        }
        let loc = self.loc_of(init)?;
        let mut fails = Vec::new();
        self.pat(pat, loc, &mut fails)?;
        if fails.is_empty() {
            return Ok(());
        }
        let after_reachable = self.reachable;
        let over = if after_reachable {
            vec![self.jump(Op::Jump)?]
        } else {
            Vec::new()
        };
        let d0 = self.depth;
        self.reachable = false;
        self.patch_here(&fails)?;
        match otherwise {
            Some(o) => {
                let n = self.slots(&o.ty)?;
                self.expr_n(o, n)?;
                if self.reachable {
                    self.trap(trap::UNREACHABLE)?;
                }
            }
            None => self.trap(trap::UNREACHABLE)?,
        }
        self.depth = d0;
        self.patch_here(&over)?;
        self.reachable = after_reachable;
        Ok(())
    }
}
