//! Inference variables and unification.

use crate::thir::ty::{FloatTy, IntTy, Ty, TyVar};

#[derive(Clone, Debug)]
enum VarState {
    /// Any type.
    General,
    /// An integer literal of not-yet-known width.
    Int,
    /// A float literal of not-yet-known width.
    Float,
    Bound(Ty),
}

#[derive(Clone, Debug, Default)]
pub struct Vars {
    vars: Vec<VarState>,
}

impl Vars {
    fn fresh(&mut self, state: VarState) -> Ty {
        self.vars.push(state);
        Ty::Infer(TyVar(self.vars.len() as u32 - 1))
    }

    pub fn general(&mut self) -> Ty {
        self.fresh(VarState::General)
    }

    pub fn int(&mut self) -> Ty {
        self.fresh(VarState::Int)
    }

    pub fn float(&mut self) -> Ty {
        self.fresh(VarState::Float)
    }

    /// Resolve the outermost variable chain; an array whose length
    /// variable is known becomes a plain [`Ty::Array`].
    pub fn shallow(&self, ty: &Ty) -> Ty {
        let mut cur = ty.clone();
        while let Ty::Infer(v) = cur {
            match &self.vars[v.0 as usize] {
                VarState::Bound(b) => cur = b.clone(),
                _ => return cur,
            }
        }
        if let Ty::ArrayParam(elem, n) = &cur
            && let Ty::ConstArg(n) = self.shallow(n)
            && let Ok(n) = u32::try_from(n)
        {
            return Ty::Array(elem.clone(), n);
        }
        cur
    }

    pub fn is_int_var(&self, ty: &Ty) -> bool {
        matches!(self.shallow(ty), Ty::Infer(v) if matches!(self.vars[v.0 as usize], VarState::Int))
    }

    pub fn is_float_var(&self, ty: &Ty) -> bool {
        matches!(self.shallow(ty), Ty::Infer(v) if matches!(self.vars[v.0 as usize], VarState::Float))
    }

    pub fn is_integral(&self, ty: &Ty) -> bool {
        matches!(self.shallow(ty), Ty::Int(_)) || self.is_int_var(ty)
    }

    pub fn is_floating(&self, ty: &Ty) -> bool {
        matches!(self.shallow(ty), Ty::Float(_)) || self.is_float_var(ty)
    }

    pub fn is_numeric(&self, ty: &Ty) -> bool {
        self.is_integral(ty) || self.is_floating(ty)
    }

    /// Fully resolve, defaulting numeric literals (`i32` / `f64`).
    /// Unresolved general variables become [`Ty::Error`] and are reported by
    /// the caller through `unresolved`.
    pub fn resolve(&self, ty: &Ty, unresolved: &mut bool) -> Ty {
        match ty {
            Ty::Infer(v) => match &self.vars[v.0 as usize] {
                VarState::Bound(b) => self.resolve(b, unresolved),
                VarState::Int => Ty::Int(IntTy::I32),
                VarState::Float => Ty::Float(FloatTy::F64),
                VarState::General => {
                    *unresolved = true;
                    Ty::Error
                }
            },
            Ty::Tuple(ts) => Ty::Tuple(ts.iter().map(|t| self.resolve(t, unresolved)).collect()),
            Ty::Generic(id, ts) => Ty::Generic(
                *id,
                ts.iter().map(|t| self.resolve(t, unresolved)).collect(),
            ),
            Ty::Model(m) => Ty::Model(crate::thir::ModelTy {
                args: m.args.iter().map(|t| self.resolve(t, unresolved)).collect(),
                ..m.clone()
            }),
            Ty::ArrayParam(t, n) => {
                let elem = self.resolve(t, unresolved);
                match self.resolve(n, unresolved) {
                    Ty::ConstArg(n) => match u32::try_from(n) {
                        Ok(n) => Ty::Array(Box::new(elem), n),
                        Err(_) => Ty::Error,
                    },
                    _ => Ty::Error,
                }
            }
            Ty::Array(t, n) => Ty::Array(Box::new(self.resolve(t, unresolved)), *n),
            Ty::Slice(t) => Ty::Slice(Box::new(self.resolve(t, unresolved))),
            Ty::Ref(m, t) => Ty::Ref(*m, Box::new(self.resolve(t, unresolved))),
            Ty::Option(t) => Ty::Option(Box::new(self.resolve(t, unresolved))),
            Ty::Vec(t) => Ty::Vec(Box::new(self.resolve(t, unresolved))),
            Ty::Cow(t) => Ty::Cow(Box::new(self.resolve(t, unresolved))),
            Ty::Signal(t) => Ty::Signal(Box::new(self.resolve(t, unresolved))),
            Ty::ModelList(t, h) => Ty::ModelList(Box::new(self.resolve(t, unresolved)), *h),
            Ty::ModelMap(k, v, h) => Ty::ModelMap(
                Box::new(self.resolve(k, unresolved)),
                Box::new(self.resolve(v, unresolved)),
                *h,
            ),
            Ty::ModelSet(k, h) => Ty::ModelSet(Box::new(self.resolve(k, unresolved)), *h),
            Ty::Range(t, i) => Ty::Range(Box::new(self.resolve(t, unresolved)), *i),
            Ty::Result(a, b) => Ty::Result(
                Box::new(self.resolve(a, unresolved)),
                Box::new(self.resolve(b, unresolved)),
            ),
            Ty::FnPtr(ps, r) => Ty::FnPtr(
                ps.iter().map(|t| self.resolve(t, unresolved)).collect(),
                Box::new(self.resolve(r, unresolved)),
            ),
            other => other.clone(),
        }
    }

    fn occurs(&self, v: TyVar, ty: &Ty) -> bool {
        match self.shallow(ty) {
            Ty::Infer(w) => v == w,
            Ty::Tuple(ts) | Ty::Generic(_, ts) => ts.iter().any(|t| self.occurs(v, t)),
            Ty::Model(m) => m.args.iter().any(|t| self.occurs(v, t)),
            Ty::ArrayParam(t, n) => self.occurs(v, &t) || self.occurs(v, &n),
            Ty::FnPtr(ps, r) => ps.iter().any(|t| self.occurs(v, t)) || self.occurs(v, &r),
            Ty::Array(t, _)
            | Ty::Slice(t)
            | Ty::Ref(_, t)
            | Ty::Option(t)
            | Ty::Vec(t)
            | Ty::Cow(t)
            | Ty::Signal(t)
            | Ty::ModelList(t, _)
            | Ty::ModelSet(t, _)
            | Ty::Range(t, _) => self.occurs(v, &t),
            Ty::Result(a, b) | Ty::ModelMap(a, b, _) => self.occurs(v, &a) || self.occurs(v, &b),
            _ => false,
        }
    }

    fn bind(&mut self, v: TyVar, ty: Ty) -> bool {
        let state = self.vars[v.0 as usize].clone();
        let ok = match (&state, &ty) {
            (VarState::General, _) => !self.occurs(v, &ty),
            (VarState::Int, Ty::Int(_)) | (VarState::Float, Ty::Float(_)) => true,
            (VarState::Int | VarState::Float, Ty::Error) => true,
            (VarState::Int, Ty::Infer(w)) => match self.vars[w.0 as usize] {
                VarState::General | VarState::Int => {
                    self.vars[w.0 as usize] = VarState::Int;
                    true
                }
                _ => false,
            },
            (VarState::Float, Ty::Infer(w)) => match self.vars[w.0 as usize] {
                VarState::General | VarState::Float => {
                    self.vars[w.0 as usize] = VarState::Float;
                    true
                }
                _ => false,
            },
            _ => false,
        };
        if ok {
            self.vars[v.0 as usize] = VarState::Bound(ty);
        }
        ok
    }

    /// Make `a` and `b` equal. Returns `false` on mismatch (nothing reported).
    pub fn unify(&mut self, a: &Ty, b: &Ty) -> bool {
        let a = self.shallow(a);
        let b = self.shallow(b);
        match (&a, &b) {
            // A variable meeting an error becomes the error, so later uses
            // of it do not report follow-on errors.
            (Ty::Infer(x), Ty::Error) | (Ty::Error, Ty::Infer(x)) => {
                self.bind(*x, Ty::Error);
                true
            }
            (Ty::Error, _) | (_, Ty::Error) => true,
            (Ty::Infer(x), Ty::Infer(y)) if x == y => true,
            (Ty::Infer(x), _) if matches!(self.vars[x.0 as usize], VarState::General) => {
                self.bind(*x, b.clone())
            }
            (_, Ty::Infer(y)) if matches!(self.vars[y.0 as usize], VarState::General) => {
                self.bind(*y, a.clone())
            }
            (Ty::Infer(x), _) => self.bind(*x, b.clone()),
            (_, Ty::Infer(y)) => self.bind(*y, a.clone()),
            (Ty::Tuple(x), Ty::Tuple(y)) => {
                x.len() == y.len() && x.iter().zip(y.iter()).all(|(p, q)| self.unify(p, q))
            }
            (Ty::Array(x, n), Ty::Array(y, m)) => n == m && self.unify(x, y),
            (Ty::Generic(d1, x), Ty::Generic(d2, y)) => {
                d1 == d2
                    && x.len() == y.len()
                    && x.iter().zip(y.iter()).all(|(p, q)| self.unify(p, q))
            }
            (Ty::Model(a), Ty::Model(b)) => {
                a.namespace == b.namespace
                    && a.desc.name == b.desc.name
                    && a.prepared == b.prepared
                    && a.args.len() == b.args.len()
                    && a.args.iter().zip(&b.args).all(|(p, q)| self.unify(p, q))
            }
            (Ty::ArrayParam(x, n), Ty::Array(y, m)) | (Ty::Array(y, m), Ty::ArrayParam(x, n)) => {
                self.unify(n, &Ty::ConstArg(i128::from(*m))) && self.unify(x, y)
            }
            (Ty::ArrayParam(x, n), Ty::ArrayParam(y, m)) => self.unify(n, m) && self.unify(x, y),
            (Ty::Slice(x), Ty::Slice(y))
            | (Ty::Option(x), Ty::Option(y))
            | (Ty::Vec(x), Ty::Vec(y))
            | (Ty::Cow(x), Ty::Cow(y))
            | (Ty::Signal(x), Ty::Signal(y)) => self.unify(x, y),
            (Ty::ModelList(x, h1), Ty::ModelList(y, h2)) => h1 == h2 && self.unify(x, y),
            (Ty::ModelMap(k1, v1, h1), Ty::ModelMap(k2, v2, h2)) => {
                h1 == h2 && self.unify(k1, k2) && self.unify(v1, v2)
            }
            (Ty::ModelSet(k1, h1), Ty::ModelSet(k2, h2)) => h1 == h2 && self.unify(k1, k2),
            (Ty::Range(x, i), Ty::Range(y, j)) => i == j && self.unify(x, y),
            (Ty::Ref(m1, x), Ty::Ref(m2, y)) => m1 == m2 && self.unify(x, y),
            (Ty::Result(a1, b1), Ty::Result(a2, b2)) => self.unify(a1, a2) && self.unify(b1, b2),
            (Ty::FnPtr(p1, r1), Ty::FnPtr(p2, r2)) => {
                p1.len() == p2.len()
                    && p1.iter().zip(p2.iter()).all(|(p, q)| self.unify(p, q))
                    && self.unify(r1, r2)
            }
            _ => a == b,
        }
    }
}
