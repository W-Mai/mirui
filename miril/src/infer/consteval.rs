//! Compile-time evaluation of typed bodies (`const` / `static` initialisers,
//! array lengths, enum discriminants and the `const fn`s they call).
//!
//! Integer arithmetic wraps to the operand width, as at run time.

use std::collections::HashMap;

use mirui_schema::api::{CallableRef, ConstNative, RawSlot};

use super::Cx;
use crate::diag::Span;
use crate::thir::*;

/// Steps after which evaluation gives up (guards against endless loops).
const STEP_LIMIT: u64 = 2_000_000;
const DEPTH_LIMIT: usize = 256;

#[derive(Clone, Debug)]
pub struct ConstEvalError {
    pub span: Option<Span>,
    pub message: String,
}

#[derive(Clone, Debug)]
enum Val {
    Unit,
    Bool(bool),
    Int(i128),
    Float(f64),
    Char(char),
    Str(String),
    Bytes(Vec<u8>),
    /// Tuple, array, struct (tag `None`), enum variant / `Option` / `Result` (tag `Some`), `Vec`.
    Agg(Option<u32>, Vec<Val>),
    Ptr(Place),
    Fn(FnId),
    /// Value of a described native type, as produced by its native code.
    Native(Vec<RawSlot>),
    /// Uninitialised local.
    Undef,
}

#[derive(Clone, Debug)]
enum Root {
    Local(usize, LocalId),
    Value(Box<Val>),
}

#[derive(Clone, Debug)]
struct Place {
    root: Root,
    proj: Vec<usize>,
}

enum Flow {
    Break(LabelId, Val),
    Continue(LabelId),
    Return(Val),
    Fail(ConstEvalError),
}

type R<T> = Result<T, Flow>;

struct Interp<'c, 'a> {
    cx: &'c mut Cx<'a>,
    frames: Vec<Vec<Val>>,
    steps: u64,
    bodies: HashMap<FnId, std::rc::Rc<Body>>,
    allow_statics: bool,
}

/// Evaluation stopped at a framework function the catalog cannot run at
/// compile time; the caller may still substitute the initializer at its uses.
pub(crate) const NATIVE_CALL: &str = "framework functions cannot be called in constants";

/// The failure of a constant that looks into a value a framework function
/// computed, which runs at its uses instead (see [`NATIVE_CALL`]).
fn native_value() -> Flow {
    Flow::Fail(ConstEvalError {
        span: None,
        message: NATIVE_CALL.into(),
    })
}

fn fail<T>(span: Span, message: impl Into<String>) -> R<T> {
    Err(Flow::Fail(ConstEvalError {
        span: Some(span),
        message: message.into(),
    }))
}

/// Evaluate `body` with `args` bound to its parameters.
pub(crate) fn eval_body(
    cx: &mut Cx<'_>,
    body: &Body,
    args: Vec<ConstValue>,
) -> Result<ConstValue, ConstEvalError> {
    eval_body_with_statics(cx, body, args, false)
}

/// Evaluate `body` with `args`, optionally allowing reads of immutable `static`
/// items (permitted in `static` initialisers, disallowed in `const`).
pub(crate) fn eval_body_with_statics(
    cx: &mut Cx<'_>,
    body: &Body,
    args: Vec<ConstValue>,
    allow_statics: bool,
) -> Result<ConstValue, ConstEvalError> {
    let mut it = Interp {
        cx,
        frames: Vec::new(),
        steps: 0,
        bodies: HashMap::new(),
        allow_statics,
    };
    let args = args.into_iter().map(from_const).collect();
    match it.run(body, args) {
        Ok(v) => it
            .const_of(&v, &body.value.ty)
            .ok_or_else(|| ConstEvalError {
                span: Some(body.value.span),
                message: "constant value contains a reference to a local".into(),
            }),
        Err(Flow::Fail(e)) => Err(e),
        Err(_) => Err(ConstEvalError {
            span: Some(body.value.span),
            message: "invalid control flow in constant".into(),
        }),
    }
}

fn from_const(c: ConstValue) -> Val {
    match c {
        ConstValue::Unit => Val::Unit,
        ConstValue::Bool(b) => Val::Bool(b),
        ConstValue::Int(n) => Val::Int(n),
        ConstValue::Float(f) => Val::Float(f),
        ConstValue::Char(c) => Val::Char(c),
        ConstValue::Str(s) => Val::Str(s),
        ConstValue::Bytes(bs) => Val::Bytes(bs),
        ConstValue::Tuple(v) | ConstValue::Array(v) => {
            Val::Agg(None, v.into_iter().map(from_const).collect())
        }
        ConstValue::Adt { variant, fields } => {
            Val::Agg(Some(variant), fields.into_iter().map(from_const).collect())
        }
        ConstValue::Lang { variant, value } => Val::Agg(
            Some(variant),
            value.into_iter().map(|v| from_const(*v)).collect(),
        ),
        ConstValue::Ref(v) => Val::Ptr(Place {
            root: Root::Value(Box::new(from_const(*v))),
            proj: Vec::new(),
        }),
        ConstValue::FnPtr(f) => Val::Fn(f),
        ConstValue::Native(slots) => Val::Native(slots),
    }
}

fn wrap(n: i128, ty: &Ty) -> i128 {
    match ty {
        Ty::Int(it) => {
            let bits = it.bits();
            if bits >= 128 {
                return n;
            }
            let mask = (1i128 << bits) - 1;
            let v = n & mask;
            if it.signed() && v >> (bits - 1) & 1 == 1 {
                v - (1i128 << bits)
            } else {
                v
            }
        }
        _ => n,
    }
}

fn round_float(f: f64, ty: &Ty) -> f64 {
    match ty {
        Ty::Float(FloatTy::F32) => f as f32 as f64,
        _ => f,
    }
}

impl Interp<'_, '_> {
    fn run(&mut self, body: &Body, args: Vec<Val>) -> R<Val> {
        if self.frames.len() >= DEPTH_LIMIT {
            return fail(
                body.value.span,
                "recursion limit reached during constant evaluation",
            );
        }
        let mut frame = vec![Val::Undef; body.locals.len()];
        for (p, a) in body.params.iter().zip(args) {
            frame[p.0 as usize] = a;
        }
        self.frames.push(frame);
        let r = self.expr(&body.value);
        self.frames.pop();
        match r {
            Err(Flow::Return(v)) => Ok(v),
            other => other,
        }
    }

    fn frame(&self) -> usize {
        self.frames.len() - 1
    }

    fn tick(&mut self, span: Span) -> R<()> {
        self.steps += 1;
        if self.steps > STEP_LIMIT {
            return fail(span, "constant evaluation took too long");
        }
        Ok(())
    }

    fn const_of(&mut self, v: &Val, ty: &Ty) -> Option<ConstValue> {
        Some(match v {
            Val::Unit | Val::Undef => ConstValue::Unit,
            Val::Bool(b) => ConstValue::Bool(*b),
            Val::Int(n) => ConstValue::Int(*n),
            Val::Float(f) => ConstValue::Float(*f),
            Val::Char(c) => ConstValue::Char(*c),
            Val::Str(s) => ConstValue::Str(s.clone()),
            Val::Bytes(bs) => ConstValue::Bytes(bs.clone()),
            Val::Fn(f) => ConstValue::FnPtr(*f),
            Val::Native(slots) => ConstValue::Native(slots.clone()),
            Val::Ptr(p) => {
                let inner = match ty {
                    Ty::Ref(_, t) => t.as_ref().clone(),
                    _ => Ty::Error,
                };
                let target = self.read_place(p).ok()?;
                ConstValue::Ref(Box::new(self.const_of(&target, &inner)?))
            }
            Val::Agg(tag, items) => match ty {
                Ty::Tuple(ts) => ConstValue::Tuple(
                    items
                        .iter()
                        .zip(ts)
                        .map(|(v, t)| self.const_of(v, t))
                        .collect::<Option<_>>()?,
                ),
                Ty::Array(t, _) | Ty::Slice(t) | Ty::Vec(t) => ConstValue::Array(
                    items
                        .iter()
                        .map(|v| self.const_of(v, t))
                        .collect::<Option<_>>()?,
                ),
                Ty::Option(t) => ConstValue::Lang {
                    variant: tag.unwrap_or(0),
                    value: match items.first() {
                        Some(v) => Some(Box::new(self.const_of(v, t)?)),
                        None => None,
                    },
                },
                Ty::Result(o, e) => {
                    let variant = tag.unwrap_or(0);
                    let t = if variant == 0 { o } else { e };
                    ConstValue::Lang {
                        variant,
                        value: Some(Box::new(self.const_of(items.first()?, t)?)),
                    }
                }
                Ty::Cow(t) => {
                    let variant = tag.unwrap_or(0);
                    let inner_ty = if variant == 0 {
                        Ty::Ref(false, Box::new(Ty::Slice(t.clone())))
                    } else {
                        Ty::Vec(t.clone())
                    };
                    ConstValue::Lang {
                        variant,
                        value: Some(Box::new(self.const_of(items.first()?, &inner_ty)?)),
                    }
                }
                Ty::Adt(_) | Ty::Generic(..) => {
                    let variant = tag.unwrap_or(0);
                    let def = self.cx.adt_def_of(ty)?;
                    let fields = &def.variants.get(variant as usize)?.fields;
                    ConstValue::Adt {
                        variant,
                        fields: items
                            .iter()
                            .zip(fields)
                            .map(|(v, f)| self.const_of(v, &f.ty))
                            .collect::<Option<_>>()?,
                    }
                }
                // A described value type built field by field.
                Ty::Extern(e) => {
                    let variant = tag.unwrap_or(0);
                    let fields = match e.desc.kind {
                        mirui_schema::api::TypeKind::Struct { fields, .. } => fields,
                        mirui_schema::api::TypeKind::Enum { variants } => {
                            variants.get(variant as usize)?.fields
                        }
                        _ => return None,
                    };
                    let mut values = Vec::with_capacity(items.len());
                    for (v, f) in items.iter().zip(fields) {
                        let t = self.cx.ty_from_ref(&f.ty, Span::default());
                        values.push(self.const_of(v, &t)?);
                    }
                    ConstValue::Adt {
                        variant,
                        fields: values,
                    }
                }
                Ty::Range(t, _) => ConstValue::Tuple(
                    items
                        .iter()
                        .map(|v| self.const_of(v, t))
                        .collect::<Option<_>>()?,
                ),
                _ => ConstValue::Tuple(
                    items
                        .iter()
                        .map(|v| self.const_of(v, &Ty::Error))
                        .collect::<Option<_>>()?,
                ),
            },
        })
    }

    // ----------------------------------------------------------- places

    fn read_place(&self, p: &Place) -> R<Val> {
        let mut v = match &p.root {
            Root::Local(f, l) => &self.frames[*f][l.0 as usize],
            Root::Value(v) => v.as_ref(),
        };
        for (step, &i) in p.proj.iter().enumerate() {
            v = match v {
                Val::Agg(_, items) => match items.get(i) {
                    Some(x) => x,
                    None => {
                        return Err(Flow::Fail(ConstEvalError {
                            span: None,
                            message: "index out of bounds in constant".into(),
                        }));
                    }
                },
                Val::Bytes(bs) if step + 1 == p.proj.len() => match bs.get(i) {
                    Some(&b) => return Ok(Val::Int(i128::from(b))),
                    None => {
                        return Err(Flow::Fail(ConstEvalError {
                            span: None,
                            message: "index out of bounds in constant".into(),
                        }));
                    }
                },
                // A value a framework function computed is only its slots
                // here; the constant runs at its uses instead.
                Val::Native(_) => return Err(native_value()),
                _ => {
                    return Err(Flow::Fail(ConstEvalError {
                        span: None,
                        message: "invalid place in constant".into(),
                    }));
                }
            };
        }
        Ok(v.clone())
    }

    fn place_mut(&mut self, p: &Place, span: Span) -> R<&mut Val> {
        let mut v = match &p.root {
            Root::Local(f, l) => &mut self.frames[*f][l.0 as usize],
            Root::Value(_) => return fail(span, "cannot mutate a constant"),
        };
        for &i in &p.proj {
            v = match v {
                Val::Agg(_, items) if i < items.len() => &mut items[i],
                Val::Native(_) => return Err(native_value()),
                _ => return fail(span, "index out of bounds in constant"),
            };
        }
        Ok(v)
    }

    fn place(&mut self, e: &Expr) -> R<Place> {
        match &e.kind {
            ExprKind::Local(l) => Ok(Place {
                root: Root::Local(self.frame(), *l),
                proj: Vec::new(),
            }),
            ExprKind::Field(base, i) => {
                let mut p = self.place(base)?;
                p.proj.push(*i as usize);
                Ok(p)
            }
            ExprKind::Index(base, idx) => {
                let i = self.int(idx)?;
                let mut p = self.place(base)?;
                let len = match self.read_place(&p)? {
                    Val::Agg(_, items) => items.len(),
                    Val::Bytes(bs) => bs.len(),
                    Val::Ptr(inner) => {
                        p = inner;
                        match self.read_place(&p)? {
                            Val::Agg(_, items) => items.len(),
                            Val::Bytes(bs) => bs.len(),
                            _ => 0,
                        }
                    }
                    _ => 0,
                };
                if i < 0 || i as usize >= len {
                    return fail(
                        e.span,
                        format!("index out of bounds: the length is {len} but the index is {i}"),
                    );
                }
                p.proj.push(i as usize);
                Ok(p)
            }
            ExprKind::Deref(inner) => match self.expr(inner)? {
                Val::Ptr(p) => Ok(p),
                _ => fail(e.span, "dereference of a non-reference in constant"),
            },
            _ => {
                let v = self.expr(e)?;
                Ok(Place {
                    root: Root::Value(Box::new(v)),
                    proj: Vec::new(),
                })
            }
        }
    }

    fn int(&mut self, e: &Expr) -> R<i128> {
        match self.expr(e)? {
            Val::Int(n) => Ok(n),
            _ => fail(e.span, "expected an integer"),
        }
    }

    fn bool(&mut self, e: &Expr) -> R<bool> {
        match self.expr(e)? {
            Val::Bool(b) => Ok(b),
            _ => fail(e.span, "expected a boolean"),
        }
    }

    // ----------------------------------------------------------- expressions

    fn expr(&mut self, e: &Expr) -> R<Val> {
        self.tick(e.span)?;
        let sp = e.span;
        Ok(match &e.kind {
            ExprKind::Query { .. }
            | ExprKind::ComponentRow { .. }
            | ExprKind::HasComponent { .. }
            | ExprKind::ResourceRow { .. }
            | ExprKind::Command { .. }
            | ExprKind::ModuleEvent(_)
            | ExprKind::ModelHandle(_) => {
                return fail(sp, "queries and commands cannot run in constants");
            }
            ExprKind::Ui(_) => return fail(sp, "`ui!` cannot run in constants"),
            ExprKind::Lit(l) => match l {
                Lit::Bool(b) => Val::Bool(*b),
                Lit::Int(n) => match &e.ty {
                    Ty::Float(_) => Val::Float(*n as f64),
                    _ => Val::Int(*n),
                },
                Lit::Float(f) => Val::Float(round_float(*f, &e.ty)),
                Lit::Char(c) => Val::Char(*c),
                Lit::Str(s) => Val::Ptr(Place {
                    root: Root::Value(Box::new(Val::Str(s.clone()))),
                    proj: Vec::new(),
                }),
                Lit::Bytes(bs) => Val::Ptr(Place {
                    root: Root::Value(Box::new(Val::Bytes(bs.clone()))),
                    proj: Vec::new(),
                }),
                Lit::Unit => Val::Unit,
            },
            ExprKind::Local(_) | ExprKind::Field(..) | ExprKind::Index(..) | ExprKind::Deref(_) => {
                let p = self.place(e)?;
                let v = self.read_place(&p)?;
                if matches!(v, Val::Undef) {
                    return fail(sp, "use of an uninitialised value in constant");
                }
                v
            }
            ExprKind::Const(id) => match self.cx.const_value(*id) {
                Some((_, v)) => from_const(v),
                None => return fail(sp, "constant could not be evaluated"),
            },
            ExprKind::Static(id) => {
                if !self.allow_statics {
                    return fail(sp, "statics cannot be read in constants");
                }
                match self.cx.const_value(*id) {
                    Some((_, v)) => from_const(v),
                    None => return fail(sp, "static could not be evaluated"),
                }
            }
            ExprKind::FnPtr(f) => Val::Fn(*f),
            ExprKind::Unary(op, x) => {
                let v = self.expr(x)?;
                match (op, v) {
                    (UnOp::Neg, Val::Int(n)) => Val::Int(wrap(-n, &e.ty)),
                    (UnOp::Neg, Val::Float(f)) => Val::Float(-f),
                    (UnOp::Not, Val::Bool(b)) => Val::Bool(!b),
                    (UnOp::Not, Val::Int(n)) => Val::Int(wrap(!n, &e.ty)),
                    _ => return fail(sp, "invalid unary operand in constant"),
                }
            }
            ExprKind::Binary(op, a, b) => {
                let x = self.expr(a)?;
                let y = self.expr(b)?;
                self.binary(*op, x, y, &a.ty, &e.ty, sp)?
            }
            ExprKind::Logic(op, a, b) => {
                let x = self.bool(a)?;
                Val::Bool(match op {
                    LogicOp::And => x && self.bool(b)?,
                    LogicOp::Or => x || self.bool(b)?,
                })
            }
            ExprKind::Assign(p, v) => {
                let v = self.expr(v)?;
                let p = self.place(p)?;
                *self.place_mut(&p, sp)? = v;
                Val::Unit
            }
            ExprKind::AssignOp(op, p, v) => {
                let y = self.expr(v)?;
                let place = self.place(p)?;
                let x = self.read_place(&place)?;
                let r = self.binary(*op, x, y, &p.ty, &p.ty, sp)?;
                *self.place_mut(&place, sp)? = r;
                Val::Unit
            }
            ExprKind::Cast(x) => {
                let v = self.expr(x)?;
                self.cast(v, &x.ty, &e.ty, sp)?
            }
            ExprKind::Call { callee, args } => {
                let mut vals = Vec::with_capacity(args.len());
                for a in args {
                    vals.push(self.expr(a)?);
                }
                self.call(callee, vals, &e.ty, sp)?
            }
            ExprKind::SubSlice {
                base,
                start,
                end,
                inclusive,
            } => {
                let b = self.expr(base)?;
                let items = match &b {
                    Val::Ptr(p) => self.read_place(p)?,
                    other => other.clone(),
                };
                match items {
                    Val::Agg(_, items) => {
                        let lo = match start {
                            Some(s) => self.int(s)? as usize,
                            None => 0,
                        };
                        let mut hi = match end {
                            Some(s) => self.int(s)? as usize,
                            None => items.len(),
                        };
                        if *inclusive {
                            hi += 1;
                        }
                        if lo > hi || hi > items.len() {
                            return fail(sp, "slice range out of bounds in constant");
                        }
                        Val::Ptr(Place {
                            root: Root::Value(Box::new(Val::Agg(None, items[lo..hi].to_vec()))),
                            proj: Vec::new(),
                        })
                    }
                    Val::Bytes(bs) => {
                        let lo = match start {
                            Some(s) => self.int(s)? as usize,
                            None => 0,
                        };
                        let mut hi = match end {
                            Some(s) => self.int(s)? as usize,
                            None => bs.len(),
                        };
                        if *inclusive {
                            hi += 1;
                        }
                        if lo > hi || hi > bs.len() {
                            return fail(sp, "slice range out of bounds in constant");
                        }
                        Val::Ptr(Place {
                            root: Root::Value(Box::new(Val::Bytes(bs[lo..hi].to_vec()))),
                            proj: Vec::new(),
                        })
                    }
                    _ => return fail(sp, "sub-slicing is only supported on arrays in constants"),
                }
            }
            ExprKind::Ref(false, x) if matches!(x.kind, ExprKind::Deref(_)) => {
                let ExprKind::Deref(inner) = &x.kind else {
                    unreachable!()
                };
                self.expr(inner)?
            }
            ExprKind::Ref(_, x) => Val::Ptr(self.place(x)?),
            ExprKind::Unsize(x) => self.expr(x)?,
            ExprKind::Adt {
                variant,
                fields,
                ty,
            } => {
                let mut v = Vec::with_capacity(fields.len());
                for f in fields {
                    v.push(self.expr(f)?);
                }
                let is_enum = match ty {
                    Ty::Adt(id) | Ty::Generic(id, _) => self
                        .cx
                        .adt_def(*id)
                        .is_some_and(|d| d.kind == AdtKind::Enum),
                    Ty::Extern(e) => {
                        matches!(e.desc.kind, mirui_schema::api::TypeKind::Enum { .. })
                    }
                    _ => false,
                };
                Val::Agg(if is_enum { Some(*variant) } else { None }, v)
            }
            ExprKind::LangVariant { variant, value } => {
                let v = match value {
                    Some(x) => vec![self.expr(x)?],
                    None => Vec::new(),
                };
                Val::Agg(Some(*variant), v)
            }
            ExprKind::Tuple(xs) | ExprKind::Array(xs) | ExprKind::VecLit(xs) => {
                let mut v = Vec::with_capacity(xs.len());
                for x in xs {
                    v.push(self.expr(x)?);
                }
                Val::Agg(None, v)
            }
            ExprKind::Repeat(x, n) => {
                let v = self.expr(x)?;
                Val::Agg(None, vec![v; *n as usize])
            }
            ExprKind::VecRepeat(..) => {
                return fail(sp, "`Vec` values cannot be built in constants");
            }
            ExprKind::VariantIndex(x) => match self.expr(x)? {
                Val::Agg(Some(t), _) => Val::Int(t as i128),
                Val::Ptr(p) => match self.read_place(&p)? {
                    Val::Agg(Some(t), _) => Val::Int(t as i128),
                    _ => Val::Int(0),
                },
                _ => Val::Int(0),
            },
            ExprKind::Len(x) => {
                let v = self.expr(x)?;
                let v = match v {
                    Val::Ptr(p) => self.read_place(&p)?,
                    v => v,
                };
                match v {
                    Val::Agg(_, items) => Val::Int(items.len() as i128),
                    Val::Str(s) => Val::Int(s.len() as i128),
                    Val::Bytes(bs) => Val::Int(bs.len() as i128),
                    _ => return fail(sp, "length of a non-sequence in constant"),
                }
            }
            ExprKind::Block(b) => self.block(b)?,
            ExprKind::If {
                cond,
                then,
                otherwise,
            } => {
                if self.bool(cond)? {
                    self.expr(then)?
                } else if let Some(o) = otherwise {
                    self.expr(o)?
                } else {
                    Val::Unit
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                let place = self.place(scrutinee)?;
                for arm in arms {
                    if self.matches(&arm.pat, &place)? {
                        if let Some(g) = &arm.guard
                            && !self.bool(g)?
                        {
                            continue;
                        }
                        return self.expr(&arm.body);
                    }
                }
                return fail(sp, "no match arm matched in constant");
            }
            ExprKind::Loop { label, body } => loop {
                self.tick(sp)?;
                match self.expr(body) {
                    Ok(_) => {}
                    Err(Flow::Break(l, v)) if l == *label => break v,
                    Err(Flow::Continue(l)) if l == *label => {}
                    Err(other) => return Err(other),
                }
            },
            ExprKind::Break { label, value } => {
                let v = match value {
                    Some(x) => self.expr(x)?,
                    None => Val::Unit,
                };
                return Err(Flow::Break(*label, v));
            }
            ExprKind::Continue(l) => return Err(Flow::Continue(*l)),
            ExprKind::Return(v) => {
                let v = match v {
                    Some(x) => self.expr(x)?,
                    None => Val::Unit,
                };
                return Err(Flow::Return(v));
            }
            ExprKind::Trap(kind, msg) => {
                let what = match kind {
                    TrapKind::Panic => "panic",
                    TrapKind::Unreachable => "entered unreachable code",
                    TrapKind::Todo => "not yet implemented",
                    TrapKind::AssertFailed => "assertion failed",
                    TrapKind::UnwrapNone => "called `unwrap()` on a `None` value",
                    TrapKind::UnwrapErr => "called `unwrap()` on an `Err` value",
                    TrapKind::Expect => "`expect` failed",
                };
                let text = match msg.as_deref().map(|m| &m.kind) {
                    Some(ExprKind::Lit(Lit::Str(s))) => s.clone(),
                    _ => String::new(),
                };
                let m = if text.is_empty() {
                    what.to_string()
                } else {
                    text
                };
                return fail(sp, format!("evaluation of constant panicked: {m}"));
            }
            // Already reported where the expression failed to check.
            ExprKind::Error => return fail(sp, ""),
        })
    }

    fn block(&mut self, b: &Block) -> R<Val> {
        for s in &b.stmts {
            match s {
                Stmt::Expr(e) => {
                    self.expr(e)?;
                }
                Stmt::Let {
                    pat,
                    init,
                    otherwise,
                } => {
                    let Some(init) = init else {
                        // Declared without a value; bindings stay undefined.
                        continue;
                    };
                    let v = self.expr(init)?;
                    let place = Place {
                        root: Root::Value(Box::new(v)),
                        proj: Vec::new(),
                    };
                    if !self.matches(pat, &place)? {
                        match otherwise {
                            Some(o) => {
                                self.expr(o)?;
                                return fail(pat.span, "`let else` did not diverge");
                            }
                            None => {
                                return fail(
                                    pat.span,
                                    "refutable pattern did not match in constant",
                                );
                            }
                        }
                    }
                }
            }
        }
        match &b.tail {
            Some(t) => self.expr(t),
            None => Ok(Val::Unit),
        }
    }

    fn sub(p: &Place, i: usize) -> Place {
        let mut p = p.clone();
        p.proj.push(i);
        p
    }

    fn matches(&mut self, pat: &Pat, place: &Place) -> R<bool> {
        Ok(match &pat.kind {
            PatKind::Wild => true,
            PatKind::Binding { local, by_ref, sub } => {
                if let Some(s) = sub
                    && !self.matches(s, place)?
                {
                    return Ok(false);
                }
                let v = if by_ref.is_some() {
                    Val::Ptr(place.clone())
                } else {
                    self.read_place(place)?
                };
                let f = self.frame();
                self.frames[f][local.0 as usize] = v;
                true
            }
            PatKind::Lit(l) => {
                let v = self.read_place(place)?;
                let v = match v {
                    Val::Ptr(p) => self.read_place(&p)?,
                    v => v,
                };
                match (l, v) {
                    (Lit::Bool(a), Val::Bool(b)) => *a == b,
                    (Lit::Int(a), Val::Int(b)) => *a == b,
                    (Lit::Float(a), Val::Float(b)) => *a == b,
                    (Lit::Char(a), Val::Char(b)) => *a == b,
                    (Lit::Str(a), Val::Str(b)) => *a == b,
                    (Lit::Bytes(a), Val::Bytes(b)) => *a == b,
                    (Lit::Unit, _) => true,
                    _ => false,
                }
            }
            PatKind::Range { lo, hi, inclusive } => {
                let v = self.read_place(place)?;
                let key = |l: &Lit| match l {
                    Lit::Int(n) => *n as f64,
                    Lit::Char(c) => *c as u32 as f64,
                    Lit::Float(f) => *f,
                    _ => 0.0,
                };
                let x = match v {
                    Val::Int(n) => n as f64,
                    Val::Char(c) => c as u32 as f64,
                    Val::Float(f) => f,
                    _ => return Ok(false),
                };
                lo.as_ref().is_none_or(|l| x >= key(l))
                    && hi
                        .as_ref()
                        .is_none_or(|h| if *inclusive { x <= key(h) } else { x < key(h) })
            }
            PatKind::Tuple(ps) => {
                for (i, p) in ps.iter().enumerate() {
                    if !self.matches(p, &Self::sub(place, i))? {
                        return Ok(false);
                    }
                }
                true
            }
            PatKind::Adt { variant, fields } => {
                let v = self.read_place(place)?;
                if let Val::Native(_) = v {
                    return Err(native_value());
                }
                if let Val::Agg(Some(t), _) = v
                    && t != *variant
                {
                    return Ok(false);
                }
                for (i, p) in fields {
                    if !self.matches(p, &Self::sub(place, *i as usize))? {
                        return Ok(false);
                    }
                }
                true
            }
            PatKind::LangVariant { variant, value } => {
                let Val::Agg(Some(t), _) = self.read_place(place)? else {
                    return Ok(false);
                };
                if t != *variant {
                    return Ok(false);
                }
                match value {
                    Some(p) => self.matches(p, &Self::sub(place, 0))?,
                    None => true,
                }
            }
            PatKind::Deref(inner) => match self.read_place(place)? {
                Val::Ptr(p) => self.matches(inner, &p)?,
                _ => self.matches(inner, place)?,
            },
            PatKind::Slice {
                prefix,
                rest,
                suffix,
            } => {
                let (place, items) = match self.read_place(place)? {
                    Val::Agg(_, items) => (place.clone(), items),
                    Val::Ptr(p) => match self.read_place(&p)? {
                        Val::Agg(_, items) => (p, items),
                        _ => return Ok(false),
                    },
                    _ => return Ok(false),
                };
                let n = items.len();
                if n < prefix.len() + suffix.len()
                    || (rest.is_none() && n != prefix.len() + suffix.len())
                {
                    return Ok(false);
                }
                for (i, p) in prefix.iter().enumerate() {
                    if !self.matches(p, &Self::sub(&place, i))? {
                        return Ok(false);
                    }
                }
                for (k, p) in suffix.iter().enumerate() {
                    if !self.matches(p, &Self::sub(&place, n - suffix.len() + k))? {
                        return Ok(false);
                    }
                }
                if let Some(r) = rest {
                    let mid = items[prefix.len()..n - suffix.len()].to_vec();
                    let v = Place {
                        root: Root::Value(Box::new(Val::Agg(None, mid))),
                        proj: Vec::new(),
                    };
                    // `rest @ ..` binds a sub-slice reference.
                    let as_ref = Place {
                        root: Root::Value(Box::new(Val::Ptr(v))),
                        proj: Vec::new(),
                    };
                    if !self.matches(r, &as_ref)? {
                        return Ok(false);
                    }
                }
                true
            }
            PatKind::Or(ps) => {
                for p in ps {
                    if self.matches(p, place)? {
                        return Ok(true);
                    }
                }
                false
            }
        })
    }

    fn binary(&mut self, op: BinOp, x: Val, y: Val, operand: &Ty, result: &Ty, sp: Span) -> R<Val> {
        let deref = |s: &Self, v: Val| -> R<Val> {
            match v {
                Val::Ptr(p) => s.read_place(&p),
                v => Ok(v),
            }
        };
        let operand_ty = operand.peel_refs();
        Ok(match (deref(self, x)?, deref(self, y)?) {
            (Val::Int(a), Val::Int(b)) => {
                let w = |n: i128| Val::Int(wrap(n, result));
                match op {
                    BinOp::Add => w(a.wrapping_add(b)),
                    BinOp::Sub => w(a.wrapping_sub(b)),
                    BinOp::Mul => w(a.wrapping_mul(b)),
                    BinOp::Div | BinOp::Rem => {
                        if b == 0 {
                            return fail(sp, "attempt to divide by zero in constant");
                        }
                        let r = if op == BinOp::Div {
                            a.wrapping_div(b)
                        } else {
                            a.wrapping_rem(b)
                        };
                        w(r)
                    }
                    BinOp::BitAnd => w(a & b),
                    BinOp::BitOr => w(a | b),
                    BinOp::BitXor => w(a ^ b),
                    BinOp::Shl | BinOp::Shr => {
                        let bits = match operand_ty {
                            Ty::Int(it) => it.bits() as i128,
                            _ => 64,
                        };
                        let s = (b.rem_euclid(bits)) as u32;
                        if op == BinOp::Shl {
                            w(a.wrapping_shl(s))
                        } else {
                            w(a >> s)
                        }
                    }
                    BinOp::Eq => Val::Bool(a == b),
                    BinOp::Ne => Val::Bool(a != b),
                    BinOp::Lt => Val::Bool(a < b),
                    BinOp::Le => Val::Bool(a <= b),
                    BinOp::Gt => Val::Bool(a > b),
                    BinOp::Ge => Val::Bool(a >= b),
                }
            }
            (Val::Float(a), Val::Float(b)) => {
                let f = |v: f64| Val::Float(round_float(v, result));
                match op {
                    BinOp::Add => f(a + b),
                    BinOp::Sub => f(a - b),
                    BinOp::Mul => f(a * b),
                    BinOp::Div => f(a / b),
                    BinOp::Rem => f(a % b),
                    BinOp::Eq => Val::Bool(a == b),
                    BinOp::Ne => Val::Bool(a != b),
                    BinOp::Lt => Val::Bool(a < b),
                    BinOp::Le => Val::Bool(a <= b),
                    BinOp::Gt => Val::Bool(a > b),
                    BinOp::Ge => Val::Bool(a >= b),
                    _ => return fail(sp, "invalid float operation in constant"),
                }
            }
            (Val::Bool(a), Val::Bool(b)) => Val::Bool(match op {
                BinOp::BitAnd => a & b,
                BinOp::BitOr => a | b,
                BinOp::BitXor | BinOp::Ne => a ^ b,
                BinOp::Eq => a == b,
                BinOp::Lt => !a & b,
                BinOp::Le => a <= b,
                BinOp::Gt => a & !b,
                BinOp::Ge => a >= b,
                _ => return fail(sp, "invalid boolean operation in constant"),
            }),
            (Val::Char(a), Val::Char(b)) => Val::Bool(match op {
                BinOp::Eq => a == b,
                BinOp::Ne => a != b,
                BinOp::Lt => a < b,
                BinOp::Le => a <= b,
                BinOp::Gt => a > b,
                BinOp::Ge => a >= b,
                _ => return fail(sp, "invalid char operation in constant"),
            }),
            (Val::Str(a), Val::Str(b)) => Val::Bool(match op {
                BinOp::Eq => a == b,
                BinOp::Ne => a != b,
                _ => return fail(sp, "invalid string operation in constant"),
            }),
            (Val::Bytes(a), Val::Bytes(b)) => Val::Bool(match op {
                BinOp::Eq => a == b,
                BinOp::Ne => a != b,
                _ => return fail(sp, "invalid byte string operation in constant"),
            }),
            _ => {
                return fail(
                    sp,
                    format!(
                        "operator `{}` is not supported here in constants",
                        op.symbol()
                    ),
                );
            }
        })
    }

    fn cast(&mut self, v: Val, from: &Ty, to: &Ty, sp: Span) -> R<Val> {
        let from_int = |n: i128| -> Val {
            match to {
                Ty::Int(_) => Val::Int(wrap(n, to)),
                Ty::Float(_) => Val::Float(round_float(n as f64, to)),
                Ty::Char => Val::Char(char::from_u32(n as u32).unwrap_or('\0')),
                Ty::Bool => Val::Bool(n != 0),
                _ => Val::Int(n),
            }
        };
        Ok(match v {
            Val::Int(n) => from_int(n),
            Val::Bool(b) => from_int(b as i128),
            Val::Char(c) => from_int(c as i128),
            Val::Float(f) => match to {
                Ty::Float(_) => Val::Float(round_float(f, to)),
                Ty::Int(it) => {
                    // Saturating, NaN → 0 (Rust `as` semantics).
                    let (lo, hi) = it.range();
                    let n = if f.is_nan() {
                        0
                    } else if f <= lo as f64 {
                        lo
                    } else if f >= hi as f64 {
                        hi
                    } else {
                        f.trunc() as i128
                    };
                    Val::Int(n)
                }
                _ => return fail(sp, "invalid cast in constant"),
            },
            Val::Agg(Some(tag), _) => {
                // Fieldless enum → its discriminant.
                let disc = match from {
                    Ty::Adt(id) | Ty::Generic(id, _) => self
                        .cx
                        .adt_def(*id)
                        .and_then(|d| d.variants.get(tag as usize).map(|v| v.discriminant))
                        .unwrap_or(tag as i128),
                    _ => tag as i128,
                };
                from_int(disc)
            }
            _ => return fail(sp, "invalid cast in constant"),
        })
    }

    fn call(&mut self, callee: &Callee, args: Vec<Val>, ret: &Ty, sp: Span) -> R<Val> {
        match callee {
            Callee::Fn(id) => self.call_fn(*id, args, sp),
            Callee::Indirect(_) => fail(
                sp,
                "calls through `fn` pointers are not supported in constants",
            ),
            Callee::Native {
                namespace,
                id,
                item,
            } => self.native(namespace, *id, item, args, ret, sp),
            Callee::Intrinsic(name) => {
                let ty = ret.clone();
                let float = |name: &str| -> Option<f64> {
                    let f32_ = matches!(ty, Ty::Float(FloatTy::F32));
                    Some(match name {
                        "__max" => {
                            if f32_ {
                                f32::MAX as f64
                            } else {
                                f64::MAX
                            }
                        }
                        "__epsilon" => {
                            if f32_ {
                                f32::EPSILON as f64
                            } else {
                                f64::EPSILON
                            }
                        }
                        "__min_positive" => {
                            if f32_ {
                                f32::MIN_POSITIVE as f64
                            } else {
                                f64::MIN_POSITIVE
                            }
                        }
                        _ => return None,
                    })
                };
                let method = name.rsplit("::").next().unwrap_or(name);
                if let Some(v) = float(method) {
                    return Ok(Val::Float(v));
                }
                match (method, args.as_slice()) {
                    ("len", [Val::Ptr(p)]) => match self.read_place(p)? {
                        Val::Str(s) => Ok(Val::Int(s.len() as i128)),
                        Val::Bytes(bs) => Ok(Val::Int(bs.len() as i128)),
                        Val::Agg(_, items) => Ok(Val::Int(items.len() as i128)),
                        _ => fail(sp, "invalid `len` in constant"),
                    },
                    _ => fail(sp, format!("`{name}` cannot be called in constants")),
                }
            }
        }
    }

    /// Run a framework callable through the catalog's native implementation,
    /// so the value is exactly what native code computes.
    fn native(
        &mut self,
        namespace: &str,
        id: u16,
        item: &CallableRef,
        args: Vec<Val>,
        ret: &Ty,
        sp: Span,
    ) -> R<Val> {
        if let CallableRef::Method { item, .. } | CallableRef::Fn { item, .. } = item
            && !item.caps.is_pure()
        {
            return fail(
                sp,
                format!(
                    "`{}` needs the running app (World, IO, events or native objects), so it \
                     cannot run in a constant; compute the value at run time, for example in `new()`",
                    item.name
                ),
            );
        }
        // A `&mut self` method returns the updated receiver, which is
        // written back to the place the receiver borrows.
        let write_back = match (item, args.first()) {
            (CallableRef::Method { item, .. }, Some(Val::Ptr(p)))
                if item.receiver == mirui_schema::api::Receiver::RefMut =>
            {
                Some(p.clone())
            }
            _ => None,
        };
        let mut native = Vec::with_capacity(args.len());
        for a in args {
            match self.to_native(a) {
                Some(v) => native.push(v),
                None => return fail(sp, NATIVE_CALL),
            }
        }
        match self.cx.catalog.const_call(namespace, id, item, &native) {
            None => fail(sp, NATIVE_CALL),
            Some(Err(message)) => fail(sp, message),
            Some(Ok(v)) => {
                let v = match v {
                    ConstNative::Unit => Val::Unit,
                    ConstNative::Bool(b) => Val::Bool(b),
                    ConstNative::Int(n) => Val::Int(n),
                    ConstNative::Float(f) => Val::Float(f),
                    ConstNative::Char(c) => Val::Char(c),
                    ConstNative::Str(s) => Val::Str(s),
                    ConstNative::Raw(slots) => match ret {
                        Ty::Option(_) if !slots.is_empty() => {
                            if slots[0].data == 0 {
                                Val::Agg(Some(0), Vec::new())
                            } else {
                                Val::Agg(Some(1), vec![Val::Native(slots[1..].to_vec())])
                            }
                        }
                        _ => Val::Native(slots),
                    },
                };
                match write_back {
                    Some(p) => {
                        *self.place_mut(&p, sp)? = v;
                        Ok(Val::Unit)
                    }
                    None => Ok(v),
                }
            }
        }
    }

    /// An argument for a native call; references are passed as the value
    /// they point to. `None` for values without a native form here.
    fn to_native(&self, v: Val) -> Option<ConstNative> {
        Some(match v {
            Val::Unit => ConstNative::Unit,
            Val::Bool(b) => ConstNative::Bool(b),
            Val::Int(n) => ConstNative::Int(n),
            Val::Float(f) => ConstNative::Float(f),
            Val::Char(c) => ConstNative::Char(c),
            Val::Str(s) => ConstNative::Str(s),
            Val::Native(slots) => ConstNative::Raw(slots),
            Val::Ptr(p) => return self.to_native(self.read_place(&p).ok()?),
            Val::Agg(..) | Val::Bytes(_) | Val::Fn(_) | Val::Undef => return None,
        })
    }

    fn call_fn(&mut self, id: FnId, args: Vec<Val>, sp: Span) -> R<Val> {
        let body = match self.bodies.get(&id) {
            Some(b) => b.clone(),
            None => {
                let Some(f) = self.cx.lowered_fn(id) else {
                    return fail(sp, "unknown function in constant");
                };
                if !f.is_const {
                    let name = f.name.clone();
                    return fail(
                        sp,
                        format!("cannot call non-const fn `{name}` in constants"),
                    );
                }
                let b = std::rc::Rc::new(f.body.clone());
                self.bodies.insert(id, b.clone());
                b
            }
        };
        // Arguments that point into the caller's frame stay valid: frames are
        // only pushed, so frame indices do not move.
        self.run(&body, args)
    }
}
