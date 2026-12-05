//! Expression, statement and pattern rules.

use proc_macro2::Span;
use syn::spanned::Spanned;
use syn::{BinOp, Block, Expr, Lit, Pat, Stmt, UnOp};

use super::Checker;
use super::ty::{Int, Ty};
use crate::error::CompileError;

type Check = Result<Ty, CompileError>;

/// A value of one of these types has no arithmetic with any other type.
fn never_arithmetic(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::Bool
            | Ty::Unit
            | Ty::Color
            | Ty::ColorToken
            | Ty::Entity
            | Ty::Option(_)
            | Ty::Result(..)
            | Ty::Tuple(_)
            | Ty::Array(_)
            | Ty::Model(_)
    )
}

fn unseen(ty: &Ty) -> bool {
    matches!(ty, Ty::Any | Ty::Never | Ty::Prop(_) | Ty::Query(_))
}

/// A check that needs the final type of a value.
pub(super) enum Pending {
    /// Arithmetic whose result must not be a narrow integer; `bounded` operations
    /// (`/`, `%`) stay in range for unsigned types.
    Narrow {
        span: Span,
        ty: Ty,
        what: String,
        bounded: bool,
    },
    /// An integer literal that must fit its final type.
    Literal { span: Span, ty: Ty, value: u128 },
}

/// Integer types the VM computes at 32 bits without truncating.
fn narrow(kind: Int) -> bool {
    matches!(kind, Int::I8 | Int::I16 | Int::U8 | Int::U16)
}

fn int_range(kind: Int) -> (u128, u128) {
    // (largest positive value, largest negated value)
    match kind {
        Int::I8 => (i8::MAX as u128, 128),
        Int::I16 => (i16::MAX as u128, 32_768),
        Int::I32 | Int::Isize => (i32::MAX as u128, 2_147_483_648),
        Int::U8 => (u8::MAX as u128, 0),
        Int::U16 => (u16::MAX as u128, 0),
        Int::U32 | Int::Usize => (u32::MAX as u128, 0),
        Int::I64 => (i64::MAX as u128, 1 << 63),
        Int::U64 => (u64::MAX as u128, 0),
        Int::I128 | Int::U128 => (u128::MAX, u128::MAX),
    }
}

/// Integer methods whose result wraps, saturates or overflows at the type's width.
fn width_dependent_method(name: &str) -> bool {
    name.starts_with("wrapping_")
        || name.starts_with("saturating_")
        || name.starts_with("checked_")
        || name.starts_with("overflowing_")
        || name.starts_with("rotate_")
        || matches!(
            name,
            "pow"
                | "abs"
                | "signum"
                | "count_ones"
                | "count_zeros"
                | "leading_zeros"
                | "trailing_zeros"
                | "swap_bytes"
                | "reverse_bits"
                | "rem_euclid"
                | "div_euclid"
                | "abs_diff"
        )
}

impl Checker<'_> {
    /// Report the checks that needed the final types of this item.
    pub(super) fn finish(&mut self) -> Result<(), CompileError> {
        for pending in std::mem::take(&mut self.pending) {
            match pending {
                Pending::Narrow {
                    span,
                    ty,
                    what,
                    bounded,
                } => {
                    if let Ty::Int(kind) = self.vars.resolve(&ty)
                        && narrow(kind)
                        && !(bounded && !kind.signed())
                    {
                        let shown = self.vars.show(&ty);
                        let wide = if kind.signed() { "i32" } else { "u32" };
                        return Err(self.fail(
                            span,
                            format!(
                                "{what} on `{shown}` would be computed at 32 bits in a dynamic \
                                 module and not wrap like native code; help: compute in `{wide}` \
                                 and convert the result with `as {shown}`, which truncates like \
                                 native code"
                            ),
                        ));
                    }
                }
                Pending::Literal { span, ty, value } => {
                    if let Ty::Int(kind) = self.vars.resolve(&ty)
                        && value > int_range(kind).0.max(int_range(kind).1)
                    {
                        return Err(self.fail(
                            span,
                            format!("literal out of range for `{}`", self.vars.show(&ty)),
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    fn narrow_result(&mut self, span: Span, ty: &Ty, what: impl Into<String>) {
        let what = what.into();
        let bounded = matches!(what.as_str(), "`/`" | "`%`" | "`/=`" | "`%=`");
        self.pending.push(Pending::Narrow {
            span,
            ty: ty.clone(),
            what,
            bounded,
        });
    }

    pub(super) fn fail(&self, span: Span, detail: impl Into<String>) -> CompileError {
        CompileError::TypeMismatch {
            detail: detail.into(),
        }
        .at(span, &self.module)
    }

    fn mismatch(&self, span: Span, expected: &Ty, found: &Ty) -> CompileError {
        self.fail(
            span,
            format!(
                "expected `{}`, found `{}`",
                self.vars.show(expected),
                self.vars.show(found)
            ),
        )
    }

    /// Require a value of type `found` where `expected` is written.
    pub(super) fn coerce(&mut self, expected: &Ty, found: &Ty, span: Span) -> Check {
        // `&str` does not become an owned `String`; the reverse is a deref.
        if self.vars.resolve(expected) == Ty::String && self.vars.resolve(found) == Ty::Str {
            return Err(self.mismatch(span, expected, found));
        }
        match self.vars.unify(expected, found) {
            Some(_) => Ok(self.vars.resolve(expected)),
            None => Err(self.mismatch(span, expected, found)),
        }
    }

    pub(super) fn expect(&mut self, expr: &Expr, expected: &Ty) -> Check {
        let found = self.infer(expr, Some(expected))?;
        self.coerce(expected, &found, expr.span())
    }

    fn join(&mut self, left: &Ty, right: &Ty, span: Span, what: &str) -> Check {
        match self.vars.unify(left, right) {
            Some(ty) => Ok(ty),
            None => Err(self.fail(
                span,
                format!(
                    "{what} have incompatible types `{}` and `{}`",
                    self.vars.show(left),
                    self.vars.show(right)
                ),
            )),
        }
    }

    pub(super) fn infer(&mut self, expr: &Expr, expected: Option<&Ty>) -> Check {
        match expr {
            Expr::Lit(lit) => {
                if matches!(lit.lit, Lit::Float(_)) && !self.attribute_value && !self.float_argument
                {
                    return Err(self.fail(
                        lit.span(),
                        format!(
                            "floating-point literal `{}` would be a 24.8 fixed-point value in a \
                             dynamic module and give different results; help: write \
                             `Fixed::from_f32({0})` or `Fixed::from_ratio(..)` and keep the value \
                             in `Fixed`",
                            quote::quote!(#lit)
                        ),
                    ));
                }
                Ok(self.literal(&lit.lit))
            }
            Expr::Path(path) => Ok(self.path(&path.path)),
            Expr::Paren(paren) => self.infer(&paren.expr, expected),
            Expr::Group(group) => self.infer(&group.expr, expected),
            Expr::Reference(reference) => Ok(match self.infer(&reference.expr, None)? {
                Ty::String => Ty::Str,
                ty => ty,
            }),
            Expr::Binary(binary) => self.binary(binary),
            Expr::Unary(unary) => self.unary(unary, expected),
            Expr::Assign(assign) => {
                let target = self.infer(&assign.left, None)?;
                let target = match self.vars.resolve(&target) {
                    Ty::Prop(_) => Ty::Any,
                    ty => ty,
                };
                self.expect(&assign.right, &target)?;
                Ok(Ty::Unit)
            }
            Expr::Cast(cast) => {
                let from = self.infer(&cast.expr, None)?;
                let from = self.vars.resolve(&from);
                let to = self.written(&cast.ty);
                let numeric = self.vars.is_integer(&from) || self.vars.is_float(&from);
                let fieldless = matches!(&from, Ty::User(name) if self.items.is_unit_enum(name));
                let allowed = unseen(&from)
                    || match &to {
                        Ty::Int(_) => numeric || fieldless || from == Ty::Bool,
                        Ty::F32 | Ty::F64 => numeric,
                        Ty::Any => true,
                        other => *other == from,
                    };
                let unsupported = match &to {
                    Ty::F32 | Ty::F64 => Some(
                        "floating-point values would run as 24.8 fixed point; help: use \
                         `Fixed::from_int(n)` and keep the value in `Fixed`",
                    ),
                    Ty::Int(Int::I64 | Int::U64 | Int::I128 | Int::U128) => Some(
                        "64-bit and wider integers would be computed at 32 bits; help: use \
                         `i32` or `u32`",
                    ),
                    _ => None,
                };
                if let Some(help) = unsupported {
                    return Err(self.fail(
                        cast.as_token.span(),
                        format!(
                            "cast to `{}` is not supported in dynamic modules: {help}",
                            self.vars.show(&to)
                        ),
                    ));
                }
                if !allowed {
                    return Err(self.fail(
                        cast.as_token.span(),
                        format!(
                            "cannot cast `{}` as `{}`",
                            self.vars.show(&from),
                            self.vars.show(&to)
                        ),
                    ));
                }
                Ok(to)
            }
            Expr::Call(call) => self.call(call, expected),
            Expr::MethodCall(call) => self.method_call(call),
            Expr::Field(field) => {
                let base = self.infer(&field.base, None)?;
                let base = self.vars.resolve(&base);
                match &field.member {
                    syn::Member::Named(name) => self.field(&base, name),
                    syn::Member::Unnamed(index) => Ok(match base {
                        Ty::Tuple(items) => {
                            items.get(index.index as usize).cloned().unwrap_or(Ty::Any)
                        }
                        _ => Ty::Any,
                    }),
                }
            }
            Expr::Index(index) => {
                let base = self.infer(&index.expr, None)?;
                let base = self.vars.resolve(&base);
                let position = self.infer(&index.index, None)?;
                match base {
                    Ty::Array(item) => {
                        if matches!(self.vars.resolve(&position), Ty::Range(_)) {
                            return Ok(Ty::Array(item));
                        }
                        self.coerce(&Ty::Int(Int::Usize), &position, index.index.span())?;
                        Ok(*item)
                    }
                    _ => Ok(Ty::Any),
                }
            }
            Expr::If(branch) => self.branch(branch, expected),
            Expr::Match(select) => {
                let scrutinee = self.infer(&select.expr, None)?;
                let mut result = Ty::Never;
                for arm in &select.arms {
                    let scope = self.scope();
                    self.pattern(&arm.pat, &scrutinee)?;
                    if let Some((_, guard)) = &arm.guard {
                        self.expect(guard, &Ty::Bool)?;
                    }
                    let body = self.infer(&arm.body, expected)?;
                    let body = match expected {
                        Some(expected) => self.coerce(expected, &body, arm.body.span())?,
                        None => body,
                    };
                    result = self.join(&result, &body, arm.body.span(), "`match` arms")?;
                    self.close(scope);
                }
                Ok(result)
            }
            Expr::Let(binding) => {
                let value = self.infer(&binding.expr, None)?;
                self.pattern(&binding.pat, &value)?;
                Ok(Ty::Bool)
            }
            Expr::Block(block) => self.block(&block.block, expected),
            Expr::Unsafe(block) => self.block(&block.block, expected),
            Expr::While(repeat) => {
                let scope = self.scope();
                self.expect(&repeat.cond, &Ty::Bool)?;
                self.unit_block(&repeat.body)?;
                self.close(scope);
                Ok(Ty::Unit)
            }
            Expr::ForLoop(repeat) => {
                let source = self.infer(&repeat.expr, None)?;
                let scope = self.scope();
                let item = self.element(&source);
                // A one-item query row binds with or without parentheses.
                let pattern = match (&*repeat.pat, self.vars.resolve(&source)) {
                    (Pat::Tuple(tuple), Ty::Query(_))
                        if tuple.elems.len() == 1 && !matches!(item, Ty::Tuple(_)) =>
                    {
                        &tuple.elems[0]
                    }
                    (pattern, _) => pattern,
                };
                self.pattern(pattern, &item)?;
                self.unit_block(&repeat.body)?;
                self.close(scope);
                Ok(Ty::Unit)
            }
            Expr::Loop(repeat) => {
                self.unit_block(&repeat.body)?;
                Ok(Ty::Any)
            }
            Expr::Break(stop) => {
                if let Some(value) = &stop.expr {
                    self.infer(value, None)?;
                }
                Ok(Ty::Never)
            }
            Expr::Continue(_) => Ok(Ty::Never),
            Expr::Return(exit) => {
                let result = self.result.clone();
                match &exit.expr {
                    Some(value) => {
                        self.expect(value, &result)?;
                    }
                    None => {
                        self.coerce(&result, &Ty::Unit, exit.span())?;
                    }
                }
                Ok(Ty::Never)
            }
            Expr::Try(attempt) => {
                let value = self.infer(&attempt.expr, None)?;
                match self.vars.resolve(&value) {
                    Ty::Option(inner) => Ok(*inner),
                    Ty::Result(ok, _) => Ok(*ok),
                    ty if unseen(&ty) => Ok(Ty::Any),
                    ty => Err(self.fail(
                        attempt.question_token.span(),
                        format!("`?` cannot be applied to `{}`", self.vars.show(&ty)),
                    )),
                }
            }
            Expr::Range(range) => {
                let mut item = Ty::Any;
                if let Some(start) = &range.start {
                    item = self.infer(start, None)?;
                }
                if let Some(end) = &range.end {
                    let found = self.infer(end, None)?;
                    item = self.join(&item, &found, end.span(), "range bounds")?;
                }
                Ok(Ty::Range(Box::new(item)))
            }
            Expr::Tuple(tuple) if tuple.elems.is_empty() => Ok(Ty::Unit),
            Expr::Tuple(tuple) => {
                let wanted = match expected {
                    Some(Ty::Tuple(items)) if items.len() == tuple.elems.len() => {
                        Some(items.clone())
                    }
                    _ => None,
                };
                let mut items = Vec::with_capacity(tuple.elems.len());
                for (index, item) in tuple.elems.iter().enumerate() {
                    items.push(match &wanted {
                        Some(wanted) => self.expect(item, &wanted[index])?,
                        None => self.infer(item, None)?,
                    });
                }
                Ok(Ty::Tuple(items))
            }
            Expr::Array(array) => {
                let mut item = match expected {
                    Some(Ty::Array(item)) => (**item).clone(),
                    _ => Ty::Any,
                };
                for value in &array.elems {
                    let found = self.infer(value, Some(&item))?;
                    item = self.join(&item, &found, value.span(), "array elements")?;
                }
                Ok(Ty::Array(Box::new(item)))
            }
            Expr::Repeat(repeat) => {
                let item = match expected {
                    Some(Ty::Array(item)) => self.expect(&repeat.expr, item)?,
                    _ => self.infer(&repeat.expr, None)?,
                };
                self.expect(&repeat.len, &Ty::Int(Int::Usize))?;
                Ok(Ty::Array(Box::new(item)))
            }
            Expr::Struct(literal) => {
                let name = literal.path.segments.last().map(|s| s.ident.to_string());
                let name = name.filter(|name| self.items.structs.contains_key(name));
                for field in &literal.fields {
                    let declared = name.as_ref().and_then(|name| {
                        let syn::Member::Named(member) = &field.member else {
                            return None;
                        };
                        self.items.struct_field(name, &member.to_string())
                    });
                    match declared {
                        Some(ty) => self.expect(&field.expr, &ty)?,
                        None => self.infer(&field.expr, None)?,
                    };
                }
                if let Some(rest) = &literal.rest {
                    self.infer(rest, None)?;
                }
                Ok(name.map_or(Ty::Any, Ty::User))
            }
            Expr::Closure(closure) => {
                let scope = self.scope();
                for input in &closure.inputs {
                    self.pattern(input, &Ty::Any)?;
                }
                let result = std::mem::replace(&mut self.result, Ty::Any);
                self.infer(&closure.body, None)?;
                self.result = result;
                self.close(scope);
                Ok(Ty::Any)
            }
            Expr::Macro(call) => self.macro_call(&call.mac),
            _ => Ok(Ty::Any),
        }
    }

    fn literal(&mut self, literal: &Lit) -> Ty {
        match literal {
            Lit::Bool(_) => Ty::Bool,
            Lit::Str(_) => Ty::Str,
            Lit::Byte(_) => Ty::Int(Int::U8),
            Lit::Int(int) => {
                let ty = match int.suffix() {
                    "" => self.vars.int(),
                    "f32" => Ty::F32,
                    "f64" => Ty::F64,
                    suffix => Int::named(suffix).map_or(Ty::Any, Ty::Int),
                };
                if let Ok(value) = int.base10_parse::<u128>() {
                    self.pending.push(Pending::Literal {
                        span: int.span(),
                        ty: ty.clone(),
                        value,
                    });
                }
                ty
            }
            Lit::Float(float) => match float.suffix() {
                "" => self.vars.float(),
                "f32" => Ty::F32,
                "f64" => Ty::F64,
                _ => Ty::Any,
            },
            _ => Ty::Any,
        }
    }

    fn path(&mut self, path: &syn::Path) -> Ty {
        let names: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
        let Some(last) = names.last() else {
            return Ty::Any;
        };
        if names.len() == 1 {
            if let Some(ty) = self.local(last) {
                return ty;
            }
            if last == "None" {
                return Ty::Option(Box::new(Ty::Any));
            }
        }
        if names.len() >= 2 {
            let owner = &names[names.len() - 2];
            if let Some(variants) = self.items.enums.get(owner) {
                return match variants.get(last) {
                    Some(None) => Ty::User(owner.clone()),
                    _ => Ty::Any,
                };
            }
            match (owner.as_str(), last.as_str()) {
                ("Fixed", "ZERO" | "ONE" | "MAX" | "MIN") => return Ty::Fixed,
                ("ColorToken", name) if name.starts_with(char::is_uppercase) => {
                    return Ty::ColorToken;
                }
                (owner, "MAX" | "MIN") => {
                    if let Some(kind) = Int::named(owner) {
                        return Ty::Int(kind);
                    }
                }
                _ => {}
            }
        }
        if !module_path(&names) {
            return Ty::Any;
        }
        self.items.consts.get(last).cloned().unwrap_or(Ty::Any)
    }

    fn binary(&mut self, binary: &syn::ExprBinary) -> Check {
        let span = binary.op.span();
        if matches!(binary.op, BinOp::And(_) | BinOp::Or(_)) {
            self.expect(&binary.left, &Ty::Bool)?;
            self.expect(&binary.right, &Ty::Bool)?;
            return Ok(Ty::Bool);
        }
        let left = self.infer(&binary.left, None)?;
        let right = self.infer(&binary.right, None)?;
        let (a, b) = (self.vars.resolve(&left), self.vars.resolve(&right));
        let required = match binary.op {
            BinOp::Eq(_) | BinOp::Ne(_) => Some("PartialEq"),
            BinOp::Lt(_) | BinOp::Le(_) | BinOp::Gt(_) | BinOp::Ge(_) => Some("PartialOrd"),
            _ => None,
        };
        if let Some(required) = required
            && let Ty::User(name) = &a
            && a == b
            && !self.items.derives(name, required)
        {
            return Err(self.fail(
                span,
                format!(
                    "`{}` on `{name}` requires `#[derive({required})]`; help: add the derive, or \
                     test the variant with `matches!`",
                    operator(&binary.op)
                ),
            ));
        }
        let result = match binary.op {
            BinOp::Eq(_) | BinOp::Ne(_) => self.comparable(&a, &b).then_some(Ty::Bool),
            BinOp::Lt(_) | BinOp::Le(_) | BinOp::Gt(_) | BinOp::Ge(_) => {
                let unordered = |ty: &Ty| {
                    matches!(
                        ty,
                        Ty::Color | Ty::ColorToken | Ty::Dimension | Ty::Model(_)
                    )
                };
                (!unordered(&a) && !unordered(&b) && self.comparable(&a, &b)).then_some(Ty::Bool)
            }
            BinOp::Add(_) | BinOp::Sub(_) | BinOp::Mul(_) | BinOp::Div(_) | BinOp::Rem(_) => {
                let result = self.arithmetic(&binary.op, &a, &b);
                if let Some(ty) = &result {
                    self.narrow_result(span, ty, format!("`{}`", operator(&binary.op)));
                }
                result
            }
            BinOp::BitAnd(_) | BinOp::BitOr(_) | BinOp::BitXor(_) => self.bitwise(&a, &b),
            BinOp::Shl(_) | BinOp::Shr(_) => {
                let result = self.shift(&a, &b);
                if let Some(ty) = &result {
                    self.narrow_result(span, ty, format!("`{}`", operator(&binary.op)));
                }
                result
            }
            _ => return self.compound(binary, &a, &b),
        };
        result.ok_or_else(|| {
            self.fail(
                span,
                format!(
                    "`{}` cannot be applied to `{}` and `{}`",
                    operator(&binary.op),
                    self.vars.show(&a),
                    self.vars.show(&b)
                ),
            )
        })
    }

    fn compound(&mut self, binary: &syn::ExprBinary, a: &Ty, b: &Ty) -> Check {
        let a = match a {
            Ty::Prop(_) => Ty::Any,
            other => other.clone(),
        };
        let arithmetic = matches!(
            binary.op,
            BinOp::AddAssign(_)
                | BinOp::SubAssign(_)
                | BinOp::MulAssign(_)
                | BinOp::DivAssign(_)
                | BinOp::RemAssign(_)
        );
        let add = matches!(binary.op, BinOp::AddAssign(_));
        let shift = matches!(binary.op, BinOp::ShlAssign(_) | BinOp::ShrAssign(_));
        let allowed = if unseen(&a) {
            unseen(b) || !never_arithmetic(b) || (!arithmetic && !shift && *b == Ty::Bool)
        } else if shift {
            self.vars.is_integer(&a) && (unseen(b) || self.vars.is_integer(b))
        } else if !arithmetic {
            (a == Ty::Bool || self.vars.is_integer(&a)) && self.vars.unify(&a, b).is_some()
        } else {
            match a {
                Ty::Fixed | Ty::Fixed64 => {
                    matches!(binary.op, BinOp::AddAssign(_) | BinOp::SubAssign(_))
                        && self.vars.unify(&a, b).is_some()
                }
                Ty::String => add && matches!(b, Ty::Str | Ty::Any | Ty::Never),
                _ => {
                    (self.vars.is_integer(&a) || self.vars.is_float(&a))
                        && self.vars.unify(&a, b).is_some()
                }
            }
        };
        if !allowed {
            return Err(self.fail(
                binary.op.span(),
                format!(
                    "`{}` cannot be applied to `{}` and `{}`",
                    operator(&binary.op),
                    self.vars.show(&a),
                    self.vars.show(b)
                ),
            ));
        }
        if arithmetic || shift {
            self.narrow_result(binary.op.span(), &a, format!("`{}`", operator(&binary.op)));
        }
        Ok(Ty::Unit)
    }

    fn comparable(&mut self, a: &Ty, b: &Ty) -> bool {
        // `Fixed` compares with `i32` in both directions.
        let fixed_int = |checker: &mut Self, other: &Ty| {
            checker.vars.unify(other, &Ty::Int(Int::I32)).is_some()
        };
        match (a, b) {
            (Ty::Fixed, other) | (other, Ty::Fixed) if self.vars.is_integer(other) => {
                fixed_int(self, other)
            }
            _ => self.vars.unify(a, b).is_some(),
        }
    }

    fn arithmetic(&mut self, op: &BinOp, a: &Ty, b: &Ty) -> Option<Ty> {
        if unseen(a) || unseen(b) {
            let never = never_arithmetic(a) || never_arithmetic(b);
            return (!never).then_some(Ty::Any);
        }
        let additive = matches!(op, BinOp::Add(_) | BinOp::Sub(_));
        let scaling = matches!(op, BinOp::Mul(_) | BinOp::Div(_));
        let remainder = matches!(op, BinOp::Rem(_));
        match (a, b) {
            (Ty::Fixed, Ty::Fixed) | (Ty::Fixed64, Ty::Fixed64) => (!remainder).then(|| a.clone()),
            (Ty::Fixed, other) if self.vars.is_integer(other) => (scaling
                && self.vars.unify(other, &Ty::Int(Int::I32)).is_some())
            .then_some(Ty::Fixed),
            (Ty::Fixed64, other) if self.vars.is_integer(other) => (scaling
                && self.vars.unify(other, &Ty::Int(Int::I64)).is_some())
            .then_some(Ty::Fixed64),
            (Ty::Dimension, Ty::Dimension) => additive.then_some(Ty::Dimension),
            (Ty::Dimension, Ty::Fixed) => scaling.then_some(Ty::Dimension),
            (Ty::String, Ty::Str) => matches!(op, BinOp::Add(_)).then_some(Ty::String),
            _ => {
                let numeric = |checker: &Self, ty: &Ty| {
                    checker.vars.is_integer(ty) || checker.vars.is_float(ty)
                };
                (numeric(self, a) && numeric(self, b))
                    .then(|| self.vars.unify(a, b))
                    .flatten()
            }
        }
    }

    fn bitwise(&mut self, a: &Ty, b: &Ty) -> Option<Ty> {
        let fits =
            |checker: &Self, ty: &Ty| unseen(ty) || *ty == Ty::Bool || checker.vars.is_integer(ty);
        if !fits(self, a) || !fits(self, b) {
            return None;
        }
        self.vars.unify(a, b)
    }

    fn shift(&mut self, a: &Ty, b: &Ty) -> Option<Ty> {
        let fits = |ty: &Ty| unseen(ty) || self.vars.is_integer(ty);
        (fits(a) && fits(b)).then(|| a.clone())
    }

    fn unary(&mut self, unary: &syn::ExprUnary, expected: Option<&Ty>) -> Check {
        let operand = self.infer(&unary.expr, expected)?;
        let ty = self.vars.resolve(&operand);
        let allowed = match unary.op {
            UnOp::Neg(_) => {
                unseen(&ty)
                    || matches!(ty, Ty::Fixed | Ty::Fixed64)
                    || self.vars.is_float(&ty)
                    || self.vars.require_signed(&ty)
            }
            UnOp::Not(_) => unseen(&ty) || ty == Ty::Bool || self.vars.is_integer(&ty),
            _ => return Ok(if unseen(&ty) { Ty::Any } else { ty }),
        };
        let literal = matches!(unary.expr.as_ref(), Expr::Lit(_));
        if allowed && !literal && self.vars.is_integer(&ty) {
            let op = if matches!(unary.op, UnOp::Neg(_)) {
                "`-`"
            } else {
                "`!`"
            };
            self.narrow_result(unary.op.span(), &ty, op);
        }
        if !allowed {
            let op = if matches!(unary.op, UnOp::Neg(_)) {
                "-"
            } else {
                "!"
            };
            return Err(self.fail(
                unary.op.span(),
                format!("`{op}` cannot be applied to `{}`", self.vars.show(&ty)),
            ));
        }
        Ok(ty)
    }

    fn branch(&mut self, branch: &syn::ExprIf, expected: Option<&Ty>) -> Check {
        let scope = self.scope();
        self.expect(&branch.cond, &Ty::Bool)?;
        let then = self.block(&branch.then_branch, expected)?;
        self.close(scope);
        let then_span = branch
            .then_branch
            .stmts
            .last()
            .map_or_else(|| branch.then_branch.span(), Spanned::span);
        let Some((_, otherwise)) = &branch.else_branch else {
            self.coerce(&Ty::Unit, &then, then_span)?;
            return Ok(Ty::Unit);
        };
        let then = match expected {
            Some(expected) => self.coerce(expected, &then, then_span)?,
            None => then,
        };
        let other = self.infer(otherwise, expected)?;
        let span = match otherwise.as_ref() {
            Expr::Block(block) => block
                .block
                .stmts
                .last()
                .map_or_else(|| otherwise.span(), Spanned::span),
            _ => otherwise.span(),
        };
        let other = match expected {
            Some(expected) => self.coerce(expected, &other, span)?,
            None => other,
        };
        self.join(&then, &other, span, "`if` and `else`")
    }

    pub(super) fn unit_block(&mut self, block: &Block) -> Result<(), CompileError> {
        let ty = self.block(block, Some(&Ty::Unit))?;
        let span = block
            .stmts
            .last()
            .map_or_else(|| block.span(), Spanned::span);
        self.coerce(&Ty::Unit, &ty, span)?;
        Ok(())
    }

    pub(super) fn block(&mut self, block: &Block, expected: Option<&Ty>) -> Check {
        let scope = self.scope();
        let mut result = Ty::Unit;
        let mut diverges = false;
        for (index, stmt) in block.stmts.iter().enumerate() {
            let last = index + 1 == block.stmts.len();
            match stmt {
                Stmt::Local(local) => self.let_binding(local)?,
                Stmt::Expr(expr, semi) => {
                    let tail = last && semi.is_none();
                    let ty = self.infer(expr, expected.filter(|_| tail))?;
                    // A `loop` that never breaks does not complete either.
                    diverges |= self.vars.resolve(&ty) == Ty::Never
                        || matches!(expr, Expr::Loop(_) if !tail);
                    if tail {
                        result = ty;
                    } else if semi.is_none() {
                        self.coerce(&Ty::Unit, &ty, expr.span())?;
                    }
                }
                Stmt::Macro(call) => {
                    let ty = self.macro_call(&call.mac)?;
                    diverges |= ty == Ty::Never;
                    if last && call.semi_token.is_none() {
                        result = ty;
                    }
                }
                Stmt::Item(_) => {}
            }
        }
        self.close(scope);
        Ok(if diverges && result == Ty::Unit {
            Ty::Never
        } else {
            result
        })
    }

    pub(super) fn let_binding(&mut self, local: &syn::Local) -> Result<(), CompileError> {
        let (pattern, annotated) = match &local.pat {
            Pat::Type(typed) => (typed.pat.as_ref(), Some(self.written(&typed.ty))),
            pattern => (pattern, None),
        };
        let mut ty = annotated.clone().unwrap_or(Ty::Any);
        if let Some(init) = &local.init {
            ty = match &annotated {
                Some(annotated) => self.expect(&init.expr, annotated)?,
                None => self.infer(&init.expr, None)?,
            };
            if let Some((_, otherwise)) = &init.diverge {
                self.infer(otherwise, None)?;
            }
        }
        self.pattern(pattern, &ty)
    }

    pub(super) fn pattern(&mut self, pattern: &Pat, ty: &Ty) -> Result<(), CompileError> {
        let ty = self.vars.resolve(ty);
        let found = match pattern {
            Pat::Ident(binding) => {
                let name = binding.ident.to_string();
                if let Some((_, sub)) = &binding.subpat {
                    self.pattern(sub, &ty)?;
                }
                // An uppercase name that matches the scrutinee is a variant or constant.
                if !(name == "None" || self.items.consts.contains_key(&name)) {
                    self.bind(name, ty);
                    return Ok(());
                }
                if name == "None" {
                    Ty::Option(Box::new(Ty::Any))
                } else {
                    self.items.consts[&name].clone()
                }
            }
            Pat::Type(typed) => {
                let written = self.written(&typed.ty);
                self.coerce(&written, &ty, typed.span())?;
                return self.pattern(&typed.pat, &written);
            }
            Pat::Paren(paren) => return self.pattern(&paren.pat, &ty),
            Pat::Reference(reference) => return self.pattern(&reference.pat, &ty),
            Pat::Or(or) => {
                for case in &or.cases {
                    self.pattern(case, &ty)?;
                }
                return Ok(());
            }
            Pat::Lit(lit) => self.literal(&lit.lit),
            Pat::Range(range) => {
                for end in [&range.start, &range.end].into_iter().flatten() {
                    let found = self.infer(end, None)?;
                    self.matches(pattern, &found, &ty)?;
                }
                return Ok(());
            }
            Pat::Tuple(tuple) => {
                let items = match &ty {
                    Ty::Tuple(items) if items.len() == tuple.elems.len() => items.clone(),
                    other if unseen(other) => vec![Ty::Any; tuple.elems.len()],
                    _ => {
                        let found = Ty::Tuple(vec![Ty::Any; tuple.elems.len()]);
                        return self.matches(pattern, &found, &ty);
                    }
                };
                for (item, ty) in tuple.elems.iter().zip(&items) {
                    self.pattern(item, ty)?;
                }
                return Ok(());
            }
            Pat::Path(path) => self.path(&path.path),
            Pat::TupleStruct(variant) => {
                let names: Vec<String> = variant
                    .path
                    .segments
                    .iter()
                    .map(|s| s.ident.to_string())
                    .collect();
                let (found, inner) = self.variant_pattern(&names, &ty);
                self.matches(pattern, &found, &ty)?;
                for item in &variant.elems {
                    let inner = if variant.elems.len() == 1 {
                        inner.clone()
                    } else {
                        Ty::Any
                    };
                    self.pattern(item, &inner)?;
                }
                return Ok(());
            }
            Pat::Struct(literal) => {
                for field in &literal.fields {
                    self.pattern(&field.pat, &Ty::Any)?;
                }
                return Ok(());
            }
            Pat::Slice(slice) => {
                for item in &slice.elems {
                    self.pattern(item, &Ty::Any)?;
                }
                return Ok(());
            }
            _ => return Ok(()),
        };
        self.matches(pattern, &found, &ty)
    }

    fn matches(&mut self, pattern: &Pat, found: &Ty, scrutinee: &Ty) -> Result<(), CompileError> {
        // A string literal does not match an owned `String`.
        let owned = self.vars.resolve(scrutinee) == Ty::String && *found == Ty::Str;
        match self.vars.unify(scrutinee, found) {
            Some(_) if !owned => Ok(()),
            _ => Err(self.fail(
                pattern.span(),
                format!(
                    "pattern of type `{}` cannot match `{}`",
                    self.vars.show(found),
                    self.vars.show(scrutinee)
                ),
            )),
        }
    }

    /// The type a tuple-variant pattern matches and the type of its field.
    fn variant_pattern(&mut self, names: &[String], scrutinee: &Ty) -> (Ty, Ty) {
        let Some(last) = names.last() else {
            return (Ty::Any, Ty::Any);
        };
        if names.len() >= 2 {
            let owner = &names[names.len() - 2];
            if let Some(variants) = self.items.enums.get(owner) {
                let payload = variants.get(last).cloned().flatten().unwrap_or(Ty::Any);
                return (Ty::User(owner.clone()), payload);
            }
        }
        let any = || Box::new(Ty::Any);
        match (last.as_str(), scrutinee) {
            ("Some", Ty::Option(inner)) => (scrutinee.clone(), (**inner).clone()),
            ("Some", _) => (Ty::Option(any()), Ty::Any),
            ("Ok", Ty::Result(ok, _)) => (scrutinee.clone(), (**ok).clone()),
            ("Err", Ty::Result(_, err)) => (scrutinee.clone(), (**err).clone()),
            ("Ok" | "Err", _) => (Ty::Result(any(), any()), Ty::Any),
            _ => (Ty::Any, Ty::Any),
        }
    }

    pub(super) fn element(&mut self, source: &Ty) -> Ty {
        match self.vars.resolve(source) {
            Ty::Range(item) | Ty::Array(item) | Ty::Query(item) => *item,
            _ => Ty::Any,
        }
    }

    pub(super) fn arguments<'a>(
        &mut self,
        what: &str,
        params: &[Ty],
        args: impl ExactSizeIterator<Item = &'a Expr>,
        span: Span,
    ) -> Result<(), CompileError> {
        if params.len() != args.len() {
            return Err(self.fail(
                span,
                format!(
                    "{what} takes {} argument(s), {} were supplied",
                    params.len(),
                    args.len()
                ),
            ));
        }
        for (arg, param) in args.zip(params) {
            self.expect(arg, param)?;
        }
        Ok(())
    }

    fn call(&mut self, call: &syn::ExprCall, expected: Option<&Ty>) -> Check {
        let Expr::Path(path) = call.func.as_ref() else {
            self.infer(&call.func, None)?;
            for arg in &call.args {
                self.infer(arg, None)?;
            }
            return Ok(Ty::Any);
        };
        let names: Vec<String> = path
            .path
            .segments
            .iter()
            .map(|s| s.ident.to_string())
            .collect();
        let span = call.paren_token.span.join();
        let last = names.last().cloned().unwrap_or_default();
        let owner = names.len().checked_sub(2).map(|i| names[i].clone());
        let shadowed = names.len() == 1 && self.local(&last).is_some();

        if !shadowed && call.args.len() == 1 && matches!(last.as_str(), "Some" | "Ok" | "Err") {
            let wanted = match (last.as_str(), expected) {
                ("Some", Some(Ty::Option(inner))) => Some((**inner).clone()),
                ("Ok", Some(Ty::Result(ok, _))) => Some((**ok).clone()),
                ("Err", Some(Ty::Result(_, err))) => Some((**err).clone()),
                _ => None,
            };
            let value = match wanted {
                Some(wanted) => self.expect(&call.args[0], &wanted)?,
                None => self.infer(&call.args[0], None)?,
            };
            let value = Box::new(value);
            let any = || Box::new(Ty::Any);
            return Ok(match last.as_str() {
                "Some" => Ty::Option(value),
                "Ok" => Ty::Result(value, any()),
                _ => Ty::Result(any(), value),
            });
        }

        if owner.as_deref() == Some("Fixed") && last == "from_f32" && call.args.len() == 1 {
            let outer = std::mem::replace(&mut self.float_argument, true);
            let result = self.infer(&call.args[0], None);
            self.float_argument = outer;
            result?;
            return Ok(Ty::Fixed);
        }
        if let Some(owner) = &owner {
            if let Some(variants) = self.items.enums.get(owner) {
                if let Some(Some(payload)) = variants.get(&last).cloned() {
                    self.arguments(
                        &format!("`{owner}::{last}`"),
                        &[payload],
                        call.args.iter(),
                        span,
                    )?;
                    return Ok(Ty::User(owner.clone()));
                }
            } else if let Some((params, result)) = builtin_function(owner, &last) {
                self.arguments(
                    &format!("`{owner}::{last}`"),
                    &params,
                    call.args.iter(),
                    span,
                )?;
                return Ok(result);
            }
            // `name::system(..)` and its siblings pass a role's installation arguments.
            if matches!(last.as_str(), "system" | "callback" | "timer")
                && let Some(params) = self.items.factories.get(owner).cloned()
                && params.len() == call.args.len()
            {
                self.arguments(&format!("`{owner}`"), &params, call.args.iter(), span)?;
                return Ok(Ty::Any);
            }
        }

        if !shadowed
            && module_path(&names)
            && let Some((params, result)) = self.items.functions.get(&last).cloned()
        {
            self.arguments(&format!("`{last}`"), &params, call.args.iter(), span)?;
            return Ok(result);
        }

        for arg in &call.args {
            self.infer(arg, None)?;
        }
        Ok(Ty::Any)
    }

    fn method_call(&mut self, call: &syn::ExprMethodCall) -> Check {
        let receiver = self.infer(&call.receiver, None)?;
        let receiver = self.vars.resolve(&receiver);
        let name = call.method.to_string();
        let span = call.paren_token.span.join();
        let arity = call.args.len();

        if let Ty::Model(model) = &receiver {
            if let Some((params, result)) = self.items.method(model, &name) {
                self.arguments(
                    &format!("`{model}::{name}`"),
                    &params,
                    call.args.iter(),
                    span,
                )?;
                return Ok(result);
            }
            if arity == 0
                && let Some(ty) = self
                    .items
                    .model_field(model, &syn::ext::IdentExt::unraw(&call.method).to_string())
            {
                return Ok(ty);
            }
        }
        if let Ty::Prop(value) = &receiver
            && name == "get"
            && arity == 0
        {
            return Ok((**value).clone());
        }
        if self.vars.is_integer(&receiver) && width_dependent_method(&name) {
            self.narrow_result(call.method.span(), &receiver, format!("`.{name}()`"));
        }
        if self.vars.is_integer(&receiver)
            && ((matches!(
                name.as_str(),
                "min" | "max" | "saturating_add" | "saturating_sub" | "saturating_mul"
            ) && arity == 1)
                || (name == "clamp" && arity == 2))
        {
            for arg in &call.args {
                self.expect(arg, &receiver)?;
            }
            return Ok(receiver);
        }
        if let Ty::Option(inner) = &receiver
            && name == "unwrap_or"
            && arity == 1
        {
            return self.expect(&call.args[0], inner);
        }

        for arg in &call.args {
            self.infer(arg, None)?;
        }
        Ok(match (&receiver, name.as_str(), arity) {
            (Ty::Any, _, _) => Ty::Any,
            (_, "clone", 0) => receiver.clone(),
            (Ty::Str | Ty::String, "len", 0) | (Ty::Array(_), "len", 0) => Ty::Int(Int::Usize),
            (Ty::Str | Ty::String | Ty::Array(_), "is_empty", 0) => Ty::Bool,
            (Ty::Str | Ty::String, "to_string" | "to_owned", 0) => Ty::String,
            (Ty::String, "as_str", 0) => Ty::Str,
            (Ty::Fixed, "to_int", 0) => Ty::Int(Int::I32),
            (Ty::Option(_), "is_some" | "is_none", 0) => Ty::Bool,
            (Ty::Option(inner), "unwrap", 0) => (**inner).clone(),
            _ => Ty::Any,
        })
    }

    fn field(&mut self, base: &Ty, name: &syn::Ident) -> Check {
        let field = name.to_string();
        Ok(match base {
            Ty::Model(model) => {
                let field = syn::ext::IdentExt::unraw(name).to_string();
                self.items.model_field(model, &field).unwrap_or(Ty::Any)
            }
            Ty::User(owner) => self.items.struct_field(owner, &field).unwrap_or(Ty::Any),
            ty if *ty == Ty::Bool || *ty == Ty::Unit || self.vars.is_integer(ty) => {
                return Err(self.fail(
                    name.span(),
                    format!("`{}` has no field `{field}`", self.vars.show(ty)),
                ));
            }
            _ => Ty::Any,
        })
    }

    pub(super) fn macro_call(&mut self, mac: &syn::Macro) -> Check {
        if mac
            .path
            .segments
            .last()
            .is_some_and(|s| s.ident == "animated")
            && let Ok(animated) = miril::expr_macro::parse_animated(mac)
        {
            self.infer(&animated.transition, None)?;
            let value = self.infer(&animated.value, None)?;
            return Ok(Ty::Prop(Box::new(value)));
        }
        let name = mac
            .path
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_default();
        if name == "ui" {
            self.ui_macro(mac)?;
            return Ok(Ty::Any);
        }
        if name == "matches" {
            return Ok(Ty::Bool);
        }
        let arguments = mac
            .parse_body_with(syn::punctuated::Punctuated::<Expr, syn::Token![,]>::parse_terminated);
        if let Ok(arguments) = arguments {
            for argument in &arguments {
                match argument {
                    // A named format argument.
                    Expr::Assign(named) => self.infer(&named.right, None)?,
                    argument => self.infer(argument, None)?,
                };
            }
        }
        Ok(match name.as_str() {
            "format" => Ty::String,
            "panic" | "unreachable" | "todo" | "unimplemented" => Ty::Never,
            "assert" | "assert_eq" | "assert_ne" | "debug_assert" => Ty::Unit,
            _ => Ty::Any,
        })
    }
}

/// Whether every segment before the last one names a module, not a type.
fn module_path(names: &[String]) -> bool {
    names[..names.len().saturating_sub(1)]
        .iter()
        .all(|name| !name.starts_with(char::is_uppercase))
}

/// Associated functions of mirui types with their exact parameter types.
fn builtin_function(owner: &str, name: &str) -> Option<(Vec<Ty>, Ty)> {
    let i32 = || Ty::Int(Int::I32);
    let u8 = || Ty::Int(Int::U8);
    Some(match (owner, name) {
        ("Fixed", "from_int") => (vec![i32()], Ty::Fixed),
        ("Fixed", "from_ratio") => (vec![i32(), i32()], Ty::Fixed),
        ("Color", "rgb") => (vec![u8(), u8(), u8()], Ty::Color),
        ("Color", "rgba") => (vec![u8(), u8(), u8(), u8()], Ty::Color),
        ("Dimension", "px" | "percent") => (vec![i32()], Ty::Dimension),
        _ => return None,
    })
}

fn operator(op: &BinOp) -> &'static str {
    match op {
        BinOp::Add(_) => "+",
        BinOp::Sub(_) => "-",
        BinOp::Mul(_) => "*",
        BinOp::Div(_) => "/",
        BinOp::Rem(_) => "%",
        BinOp::BitXor(_) => "^",
        BinOp::BitAnd(_) => "&",
        BinOp::BitOr(_) => "|",
        BinOp::Shl(_) => "<<",
        BinOp::Shr(_) => ">>",
        BinOp::Eq(_) => "==",
        BinOp::Lt(_) => "<",
        BinOp::Le(_) => "<=",
        BinOp::Ne(_) => "!=",
        BinOp::Ge(_) => ">=",
        BinOp::Gt(_) => ">",
        BinOp::AddAssign(_) => "+=",
        BinOp::SubAssign(_) => "-=",
        BinOp::MulAssign(_) => "*=",
        BinOp::DivAssign(_) => "/=",
        BinOp::RemAssign(_) => "%=",
        BinOp::BitXorAssign(_) => "^=",
        BinOp::BitAndAssign(_) => "&=",
        BinOp::BitOrAssign(_) => "|=",
        BinOp::ShlAssign(_) => "<<=",
        BinOp::ShrAssign(_) => ">>=",
        _ => "operator",
    }
}
