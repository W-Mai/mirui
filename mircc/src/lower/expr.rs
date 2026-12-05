//! Bytecode expression, statement, pattern, loop, and format_args! compiler.

use std::collections::{BTreeMap, BTreeSet};

use mirui::types::Fixed;
use mirui_schema::anim::PlayMode;
use mirvm::format::{CapabilityMask, DocumentOpKind, FormatPart, Inst, Op};
use mirvm::val::Val;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{
    BinOp, Block, Expr, ExprAssign, ExprBinary, ExprCall, ExprIf, ExprLit, ExprMacro, ExprMatch,
    ExprMethodCall, ExprPath, ExprUnary, Lit, Local, Pat, Stmt, Token, UnOp,
};

use syn::spanned::Spanned;

use super::Lowerer;
use super::ecs::EcsBindings;
use super::types::{
    ComposeEnv, ConstValue, ExprTy, LoopTarget, ModelBinding, SignalElem, host_field_slot_hint,
    ident_name, parse_format_spec_flags, path_to_string, type_short_name, unwrap_expr_wrappers,
};
use crate::error::CompileError;

pub(super) struct FnCompiler<'a> {
    pub(super) lowerer: &'a mut Lowerer,
    pub(super) ecs: EcsBindings,
    pub(super) module_path: String,
    pub(super) self_model: Option<(String, u8)>,
    pub(super) mut_self: bool,
    pub(super) ret_ty: ExprTy,
    pub(super) compose_env: Option<ComposeEnv>,
    /// Compiling the `let` statements of a `#[compose]` body, where `com!` reads.
    pub(super) composing: bool,
    pub(super) event_param: Option<String>,
    pub(super) named_event: Option<mirui_schema::event::EventId>,
    /// The payload of the module or described event this handler is bound to.
    pub(super) event_payload: Option<super::module_events::EventPayloadSource>,
    pub(super) layout_dep_keys: Vec<(String, u8)>,
    pub(super) locals: BTreeMap<String, (u8, ExprTy)>,
    pub(super) next_local: u8,
    max_local_count: u8,
    pub(super) code: Vec<Inst>,
    pub(super) loops: Vec<LoopTarget>,
    /// Jump patch lists for `return` inside an inlined body that must yield to its caller.
    pub(super) animation_returns: Vec<(u8, Vec<(usize, ExprTy)>)>,
    /// Local slots standing in for a `&mut T` binding: written through `*name` only.
    by_ref_locals: BTreeSet<u8>,
}

impl<'a> FnCompiler<'a> {
    pub(super) fn new(
        lowerer: &'a mut Lowerer,
        self_model: Option<(String, u8)>,
        mut_self: bool,
        ret_ty: ExprTy,
    ) -> Self {
        Self {
            lowerer,
            ecs: EcsBindings::default(),
            module_path: String::new(),
            self_model,
            mut_self,
            ret_ty,
            compose_env: None,
            composing: false,
            event_param: None,
            named_event: None,
            event_payload: None,
            layout_dep_keys: Vec::new(),
            locals: BTreeMap::new(),
            next_local: 0,
            max_local_count: 0,
            code: Vec::new(),
            loops: Vec::new(),
            animation_returns: Vec::new(),
            by_ref_locals: BTreeSet::new(),
        }
    }

    /// The `ModelCommit` immediate for a returned value of type `ty`.
    pub(super) fn commit_imm(&self, ty: ExprTy) -> u16 {
        if ty == ExprTy::Result && self.ret_ty == ExprTy::Result {
            Inst::COMMIT_RESULT
        } else {
            0
        }
    }

    pub(super) fn alloc_local(&mut self, name: String, ty: ExprTy) -> Result<u8, CompileError> {
        let idx = self.reserve_local()?;
        self.shadow_ecs_binding(&name);
        self.locals.insert(name, (idx, ty));
        Ok(idx)
    }

    pub(super) fn reserve_local(&mut self) -> Result<u8, CompileError> {
        let idx = self.next_local;
        if usize::from(idx) >= mirvm::format::MAX_LOCALS {
            return Err(CompileError::Unsupported {
                detail: "function exceeds 32 local variable slots".into(),
            });
        }
        self.next_local += 1;
        self.max_local_count = self.max_local_count.max(self.next_local);
        Ok(idx)
    }

    pub(super) fn local_count(&self) -> u8 {
        self.max_local_count.max(self.next_local)
    }

    pub(super) fn emit(&mut self, inst: Inst) -> usize {
        let pc = self.code.len();
        self.code.push(inst);
        pc
    }

    pub(super) fn patch_jump(&mut self, jump_pc: usize, target_pc: usize) {
        self.code[jump_pc].imm = target_pc as u16;
    }

    pub(super) fn finish(self) -> Vec<Inst> {
        self.code
    }

    pub(super) fn compile_expr_as_val(&mut self, expr: &Expr) -> Result<ExprTy, CompileError> {
        let ty = self.compile_expr(expr)?;
        if ty == ExprTy::Unit {
            self.emit(Inst::op(Op::PushUnit));
        }
        Ok(ty)
    }

    pub(super) fn coerce_top_to(&mut self, actual: ExprTy, target: ExprTy) -> ExprTy {
        match (actual, target) {
            (ExprTy::I32, ExprTy::U32) => {
                self.emit(Inst::op(Op::I32ToU32));
                ExprTy::U32
            }
            (ExprTy::U32, ExprTy::I32) => {
                self.emit(Inst::op(Op::U32ToI32));
                ExprTy::I32
            }
            (ExprTy::I32, ExprTy::Fixed) => {
                self.emit(Inst::op(Op::FixedFromInt));
                ExprTy::Fixed
            }
            (ExprTy::U32, ExprTy::Fixed) => {
                self.emit(Inst::op(Op::U32ToI32));
                self.emit(Inst::op(Op::FixedFromInt));
                ExprTy::Fixed
            }
            _ => actual,
        }
    }

    pub(super) fn compile_block_value(&mut self, block: &Block) -> Result<ExprTy, CompileError> {
        let saved_locals = self.locals.clone();
        let saved_ecs = self.ecs.clone();
        let len = block.stmts.len();
        let mut last_ty = ExprTy::Unit;
        let res: Result<ExprTy, CompileError> = (|| {
            for (i, stmt) in block.stmts.iter().enumerate() {
                let is_last = i + 1 == len;
                match stmt {
                    Stmt::Local(local) => {
                        self.compile_local(local)?;
                        last_ty = ExprTy::Unit;
                    }
                    Stmt::Expr(expr, semi) => {
                        let ty = self.compile_expr(expr)?;
                        if semi.is_some() || !is_last {
                            if ty != ExprTy::Unit {
                                self.emit(Inst::op(Op::Pop));
                            }
                            last_ty = ExprTy::Unit;
                        } else {
                            last_ty = ty;
                        }
                    }
                    Stmt::Macro(m) => {
                        let expr = Expr::Macro(ExprMacro {
                            attrs: m.attrs.clone(),
                            mac: m.mac.clone(),
                        });
                        let ty = self.compile_expr(&expr)?;
                        if m.semi_token.is_some() || !is_last {
                            if ty != ExprTy::Unit {
                                self.emit(Inst::op(Op::Pop));
                            }
                            last_ty = ExprTy::Unit;
                        } else {
                            last_ty = ty;
                        }
                    }
                    Stmt::Item(_) => {}
                }
            }
            Ok(last_ty)
        })();
        self.locals = saved_locals;
        self.ecs = saved_ecs;
        res
    }

    pub(super) fn compile_local(&mut self, local: &Local) -> Result<(), CompileError> {
        let Some(init) = &local.init else {
            return Err(CompileError::Unsupported {
                detail: "uninitialized `let` binding".into(),
            });
        };
        let (pat, annotated_ty) = match &local.pat {
            Pat::Type(pt) => (pt.pat.as_ref(), Some(type_short_name(&pt.ty))),
            other => (other, None),
        };
        match pat {
            Pat::Wild(_) => {
                // Skip synthetic `let _ = event;` emitted by block-form `on Event { ... }` handlers.
                if let Expr::Path(p) = init.expr.as_ref()
                    && self.event_param.as_deref() == Some(path_to_string(&p.path).as_str())
                {
                    return Ok(());
                }
                let ty = self.compile_expr(&init.expr)?;
                if ty != ExprTy::Unit {
                    self.emit(Inst::op(Op::Pop));
                }
                Ok(())
            }
            Pat::Ident(pi) => {
                if let Some(value) = self.compile_query_value(&init.expr)? {
                    self.bind_query_value(pi.ident.to_string(), value);
                    return Ok(());
                }
                let expr_ty = if self.is_style_sheet_initializer(&init.expr) {
                    self.compile_style_sheet(&init.expr)?;
                    ExprTy::StyleSheet
                } else {
                    self.compile_expr_as_val(&init.expr)?
                };
                let ty = if let Some(t) = annotated_ty.as_deref() {
                    let target = self.lowerer.resolve_expr_ty(t);
                    if target != ExprTy::Unknown {
                        self.coerce_top_to(expr_ty, target)
                    } else {
                        expr_ty
                    }
                } else {
                    expr_ty
                };
                let slot = self.alloc_local(pi.ident.to_string(), ty)?;
                self.emit(Inst::new(Op::StoreLocal, slot, 0));
                Ok(())
            }
            Pat::Tuple(pat_tuple) => {
                let Expr::Tuple(expr_tuple) = init.expr.as_ref() else {
                    return Err(CompileError::Unsupported {
                        detail: "tuple destructuring requires a tuple literal initializer".into(),
                    });
                };
                if pat_tuple.elems.len() != expr_tuple.elems.len() {
                    return Err(CompileError::TypeMismatch {
                        detail: format!(
                            "tuple pattern has {} elements but the initializer has {}",
                            pat_tuple.elems.len(),
                            expr_tuple.elems.len()
                        ),
                    });
                }
                for p in &pat_tuple.elems {
                    if !matches!(p, Pat::Wild(_))
                        && !matches!(p, Pat::Ident(pi) if pi.subpat.is_none() && pi.by_ref.is_none())
                    {
                        return Err(CompileError::Unsupported {
                            detail: format!(
                                "tuple element pattern `{}` is not supported; help: bind a name \
                                 and destructure it in a separate `let` or `match`",
                                quote::quote!(#p)
                            ),
                        }
                        .at(p.span(), &self.module_path));
                    }
                }
                // Evaluate every element, including `_` ones, before binding any name,
                // so an element can still read a binding the pattern shadows.
                let mut types = Vec::with_capacity(expr_tuple.elems.len());
                for e in &expr_tuple.elems {
                    types.push(self.compile_expr_as_val(e)?);
                }
                for (p, ty) in pat_tuple.elems.iter().zip(types).rev() {
                    match p {
                        Pat::Ident(pi) => {
                            let slot = self.alloc_local(pi.ident.to_string(), ty)?;
                            self.emit(Inst::new(Op::StoreLocal, slot, 0));
                        }
                        _ => {
                            self.emit(Inst::op(Op::Pop));
                        }
                    }
                }
                Ok(())
            }
            _ => Err(CompileError::Unsupported {
                detail: "unsupported `let` pattern".into(),
            }),
        }
    }

    pub(super) fn compile_expr(&mut self, expr: &Expr) -> Result<ExprTy, CompileError> {
        self.compile_expr_kind(expr)
            .map_err(|error| error.at(expr.span(), &self.module_path))
    }

    fn compile_expr_kind(&mut self, expr: &Expr) -> Result<ExprTy, CompileError> {
        if let Some(parts) = super::const_eval::transition_parts(expr) {
            if let Ok(val) = self.lowerer.eval_transition(expr) {
                return self.emit_const_value(&ConstValue::Scalar(val, ExprTy::Transition));
            }
            let duration = self.compile_expr(parts.duration)?;
            self.coerce_top_to(duration, ExprTy::U32);
            if let Some(bounce) = parts.bounce {
                let ty = self.compile_expr(bounce)?;
                self.coerce_top_to(ty, ExprTy::Fixed);
            }
            self.emit(Inst::new(Op::MakeTransition, parts.kind, 0));
            return Ok(ExprTy::Transition);
        }
        match expr {
            Expr::Lit(lit) => self.compile_lit(lit),
            Expr::Path(p) => self.compile_path(p),
            Expr::Field(f) => self.compile_field_access(f),
            Expr::Binary(b) => self.compile_binary(b),
            Expr::Unary(u) => self.compile_unary(u),
            Expr::Assign(a) => self.compile_assign(a),
            Expr::Call(c) => self.compile_call(c),
            Expr::MethodCall(mc) => self.compile_method_call(mc),
            Expr::Block(b) => self.compile_block_value(&b.block),
            Expr::If(i) => self.compile_if(i),
            Expr::Match(m) => self.compile_match(m),
            Expr::While(w) => self.compile_while(w),
            Expr::ForLoop(fl) => self.compile_for_loop(fl),
            Expr::Break(b) => {
                if b.label.is_some() {
                    return Err(CompileError::Unsupported {
                        detail: "labeled `break` is not supported in the dynamic subset".into(),
                    });
                }
                if b.expr.is_some() {
                    return Err(CompileError::Unsupported {
                        detail: "`break` with value is not supported in the dynamic subset".into(),
                    });
                }
                if self.loops.is_empty() {
                    return Err(CompileError::Unsupported {
                        detail: "`break` outside of a loop".into(),
                    });
                }
                let jmp = self.emit(Inst::new(Op::Jump, 0, 0));
                if let Some(loop_ctx) = self.loops.last_mut() {
                    loop_ctx.break_jumps.push(jmp);
                }
                Ok(ExprTy::Unit)
            }
            Expr::Continue(c) => {
                if c.label.is_some() {
                    return Err(CompileError::Unsupported {
                        detail: "labeled `continue` is not supported in the dynamic subset".into(),
                    });
                }
                let Some(continue_pc) = self.loops.last().map(|l| l.continue_pc) else {
                    return Err(CompileError::Unsupported {
                        detail: "`continue` outside of a loop".into(),
                    });
                };
                if let Some(target) = continue_pc {
                    self.emit(Inst::new(Op::Jump, 0, target as u16));
                } else {
                    let jmp = self.emit(Inst::new(Op::Jump, 0, 0));
                    if let Some(loop_ctx) = self.loops.last_mut() {
                        loop_ctx.continue_jumps.push(jmp);
                    }
                }
                Ok(ExprTy::Unit)
            }
            Expr::Return(ret) => {
                if !self.animation_returns.is_empty() {
                    let ty = match &ret.expr {
                        Some(value) => self.compile_expr(value)?,
                        None => ExprTy::Unit,
                    };
                    let entry_depth = self.animation_returns.last().unwrap().0;
                    self.close_queries_from(entry_depth);
                    let jump = self.emit(Inst::new(Op::Jump, 0, 0));
                    self.animation_returns
                        .last_mut()
                        .unwrap()
                        .1
                        .push((jump, ty));
                    return Ok(ExprTy::Unit);
                }
                let self_slot = self.self_model.as_ref().map_or(0xff, |&(_, slot)| slot);
                if let Some(val_expr) = &ret.expr {
                    let ty = self.compile_expr(val_expr)?;
                    self.close_queries_from(0);
                    if self.mut_self {
                        let imm = self.commit_imm(ty);
                        self.emit(Inst::new(Op::ModelCommit, self_slot, imm));
                    }
                    if ty == ExprTy::Unit {
                        self.emit(Inst::op(Op::Return));
                    } else {
                        self.coerce_top_to(ty, self.ret_ty);
                        self.emit(Inst::op(Op::ReturnVal));
                    }
                } else {
                    self.close_queries_from(0);
                    if self.mut_self {
                        self.emit(Inst::new(Op::ModelCommit, self_slot, 0));
                    }
                    self.emit(Inst::op(Op::Return));
                }
                Ok(ExprTy::Unit)
            }
            Expr::Macro(m) => self.compile_macro(m),
            Expr::Cast(c) => {
                let src = self.compile_expr(&c.expr)?;
                let dst_name = type_short_name(&c.ty);
                let dst = self.lowerer.resolve_expr_ty(&dst_name);
                let integer = matches!(dst, ExprTy::I32 | ExprTy::U32);
                let src = match src {
                    ExprTy::Bool if integer => {
                        let j_false = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
                        self.emit(Inst::new(Op::PushSmallI32, 0, 1));
                        let j_end = self.emit(Inst::new(Op::Jump, 0, 0));
                        let false_pc = self.code.len();
                        self.patch_jump(j_false, false_pc);
                        self.emit(Inst::new(Op::PushSmallI32, 0, 0));
                        let end_pc = self.code.len();
                        self.patch_jump(j_end, end_pc);
                        ExprTy::I32
                    }
                    // Explicit discriminants other than the declaration index are
                    // rejected when the enum is registered.
                    ExprTy::Enum(_) if integer => {
                        self.emit(Inst::op(Op::EnumDiscriminant));
                        ExprTy::U32
                    }
                    other => other,
                };
                match (src, dst) {
                    (ExprTy::Fixed, ExprTy::I32) => {
                        self.emit(Inst::op(Op::FixedToInt));
                    }
                    (ExprTy::Fixed, ExprTy::U32) => {
                        self.emit(Inst::op(Op::FixedToInt));
                        self.emit(Inst::op(Op::I32ToU32));
                    }
                    (ExprTy::I32, ExprTy::Fixed) => {
                        self.emit(Inst::op(Op::FixedFromInt));
                    }
                    (ExprTy::U32, ExprTy::Fixed) => {
                        self.emit(Inst::op(Op::U32ToI32));
                        self.emit(Inst::op(Op::FixedFromInt));
                    }
                    (ExprTy::I32, ExprTy::U32) => {
                        self.emit(Inst::op(Op::I32ToU32));
                    }
                    (ExprTy::U32, ExprTy::I32) => {
                        self.emit(Inst::op(Op::U32ToI32));
                    }
                    _ => {}
                }
                // Narrow integers live in 32-bit values; truncate like native `as`.
                match (dst_name.as_str(), dst) {
                    ("u8" | "u16", ExprTy::U32) => {
                        let mask = if dst_name == "u8" { 0xff } else { 0xffff };
                        let c = self.lowerer.builder.add_const(Val::u32(mask));
                        self.emit(Inst::new(Op::PushConst, 0, c));
                        self.emit(Inst::op(Op::BitAnd));
                    }
                    ("i8" | "i16", ExprTy::I32) => {
                        let shift = if dst_name == "i8" { 24 } else { 16 };
                        self.emit(Inst::new(Op::PushSmallI32, 0, shift));
                        self.emit(Inst::op(Op::Shl));
                        self.emit(Inst::new(Op::PushSmallI32, 0, shift));
                        self.emit(Inst::op(Op::Shr));
                    }
                    _ => {}
                }
                Ok(dst)
            }
            Expr::Paren(p) => self.compile_expr(&p.expr),
            Expr::Group(g) => self.compile_expr(&g.expr),
            Expr::Reference(r) => self.compile_expr(&r.expr),
            Expr::Tuple(t) if t.elems.is_empty() => Ok(ExprTy::Unit),
            Expr::Index(idx) => self.compile_const_array_index(&idx.expr, &idx.index),
            _ => Err(CompileError::Unsupported {
                detail: format!("unsupported expression `{}`", quote::quote!(#expr)),
            }),
        }
    }

    pub(super) fn compile_lit(&mut self, lit: &ExprLit) -> Result<ExprTy, CompileError> {
        match &lit.lit {
            Lit::Bool(b) => {
                self.emit(Inst::op(if b.value { Op::PushTrue } else { Op::PushFalse }));
                Ok(ExprTy::Bool)
            }
            Lit::Int(i) => {
                let suffix = i.suffix();
                if matches!(suffix, "u8" | "u16" | "u32" | "usize") {
                    let v = i
                        .base10_parse::<u32>()
                        .map_err(|e| CompileError::Unsupported {
                            detail: e.to_string(),
                        })?;
                    let c = self.lowerer.builder.add_const(Val::u32(v));
                    self.emit(Inst::new(Op::PushConst, 0, c));
                    return Ok(ExprTy::U32);
                }
                let v = i
                    .base10_parse::<i32>()
                    .map_err(|e| CompileError::Unsupported {
                        detail: e.to_string(),
                    })?;
                if let Ok(small) = i16::try_from(v) {
                    self.emit(Inst::new(Op::PushSmallI32, 0, small as u16));
                } else {
                    let c = self.lowerer.builder.add_const(Val::i32(v));
                    self.emit(Inst::new(Op::PushConst, 0, c));
                }
                Ok(ExprTy::I32)
            }
            Lit::Float(f) => {
                let v = f
                    .base10_parse::<f32>()
                    .map_err(|e| CompileError::Unsupported {
                        detail: e.to_string(),
                    })?;
                let c = self
                    .lowerer
                    .builder
                    .add_const(Val::fixed(Fixed::from_f32(v)));
                self.emit(Inst::new(Op::PushConst, 0, c));
                Ok(ExprTy::Fixed)
            }
            Lit::Str(s) => {
                let sidx = self.lowerer.builder.add_str(&s.value());
                let c = self.lowerer.builder.add_const(Val::const_str(sidx));
                self.emit(Inst::new(Op::PushConst, 0, c));
                Ok(ExprTy::Str)
            }
            _ => Err(CompileError::Unsupported {
                detail: "unsupported literal".into(),
            }),
        }
    }

    /// A `prop!` parameter of this composition, unless a local shadows it.
    fn is_prop_param(&self, name: &str) -> bool {
        self.compose_env
            .as_ref()
            .is_some_and(|env| env.prop_params.contains(name))
            && (self.composing || !self.locals.contains_key(name))
    }

    fn load_prop_param(&mut self, name: &str) -> Result<ExprTy, CompileError> {
        if let Some(value) = self
            .compose_env
            .as_ref()
            .and_then(|env| env.const_overrides.get(name))
            .cloned()
        {
            return self.emit_const_value(&value);
        }
        if let Some(&(slot, ty)) = self.locals.get(name) {
            self.emit(Inst::new(Op::LoadLocal, slot, 0));
            return Ok(ty);
        }
        let (index, ty) = self
            .compose_env
            .as_ref()
            .and_then(|env| {
                env.plain_params
                    .iter()
                    .enumerate()
                    .find(|(_, (param, _))| param == name)
                    .map(|(index, (_, ty))| (index, *ty))
            })
            .filter(|(index, _)| *index < 8)
            .ok_or_else(|| CompileError::UndefinedSymbol { name: name.into() })?;
        self.emit(Inst::new(Op::LoadComposeArg, index as u8, 0));
        Ok(ty)
    }

    pub(super) fn compile_path(&mut self, path: &ExprPath) -> Result<ExprTy, CompileError> {
        let name = path_to_string(&path.path);
        if let Some(ty) = self.compile_ecs_path(&name)? {
            return Ok(ty);
        }

        // 1. Check layout dependency placeholder (rewritten from `@(width)` / `@(id(x).width)`)
        if let Some(&(_, dep_idx)) = self.layout_dep_keys.iter().find(|(k, _)| k == &name) {
            self.emit(Inst::new(Op::LoadLayoutValue, dep_idx, 0));
            return Ok(ExprTy::Fixed);
        }

        // 2. Check compose const overrides (walk loop variable / inlined props)
        if let Some(val) = self
            .compose_env
            .as_ref()
            .and_then(|e| e.const_overrides.get(&name))
            .cloned()
        {
            return self.emit_const_value(&val);
        }

        if self.is_prop_param(&name) {
            return Err(CompileError::Unsupported {
                detail: format!(
                    "`{name}` is a `prop!` value; read it with `{name}.get()` or `${{{{ {name} }}}}`"
                ),
            });
        }

        // 3. Local variables (takes precedence over captured compose args for prologue & shadowing)
        if let Some(&(slot, ty)) = self.locals.get(&name) {
            self.emit(Inst::new(Op::LoadLocal, slot, 0));
            return Ok(ty);
        }

        // 3b. Check runtime compose plain parameters & prologue bindings (up to 8 slots)
        if let Some((arg_idx, ty)) = self.compose_env.as_ref().and_then(|e| {
            e.plain_params
                .iter()
                .enumerate()
                .find(|(_, (p, _))| p == &name)
                .map(|(idx, (_, ty))| (idx, *ty))
        }) && arg_idx < 8
        {
            self.emit(Inst::new(Op::LoadComposeArg, arg_idx as u8, 0));
            return Ok(ty);
        }

        if let Some(binding) = self
            .compose_env
            .as_ref()
            .and_then(|env| env.niche_params.get(&name))
            .cloned()
        {
            if binding.prop {
                return Err(CompileError::Unsupported {
                    detail: format!(
                        "`{name}` is a `prop!` value; read it with `{name}.get()` or `${{ {name} }}`"
                    ),
                });
            }
            return self.compile_niche_source(&binding);
        }

        let identity_ty = if name.ends_with("Transform3D::IDENTITY") {
            Some(ExprTy::Transform3D)
        } else if name.ends_with("Transform::IDENTITY") {
            Some(ExprTy::Transform)
        } else {
            None
        };
        if let Some(ty) = identity_ty {
            let value = Val::encode_transform_3d(mirui::types::Transform3D::IDENTITY);
            let val = self.lowerer.builder.add_const_blob(value);
            let index = self.lowerer.builder.add_const(val);
            self.emit(Inst::new(Op::PushConst, 0, index));
            return Ok(ty);
        }
        if name.ends_with("TransformOrigin::CENTRE") || name.ends_with("TransformOrigin::TOP_LEFT")
        {
            let half = name.ends_with("::CENTRE");
            let constant = self.lowerer.builder.add_const(Val::fixed(if half {
                Fixed::HALF
            } else {
                Fixed::ZERO
            }));
            self.emit(Inst::new(Op::PushConst, 0, constant));
            self.emit(Inst::new(Op::PushConst, 0, constant));
            self.emit(Inst::op(Op::MakeOrigin));
            return Ok(ExprTy::Unknown);
        }
        // 4. Module consts / enums / builtins
        if let Ok(c) = self.lowerer.eval_const_path(path) {
            return self.emit_const_value(&c);
        }
        if let Some(ty) = self.compile_ecs_enum(&name) {
            return Ok(ty);
        }

        Err(CompileError::UndefinedSymbol { name })
    }

    pub(super) fn emit_const_value(&mut self, val: &ConstValue) -> Result<ExprTy, CompileError> {
        match val {
            ConstValue::Scalar(v, ty) => {
                let c = self.lowerer.builder.add_const(*v);
                self.emit(Inst::new(Op::PushConst, 0, c));
                Ok(*ty)
            }
            ConstValue::Str(s) => {
                let sidx = self.lowerer.builder.add_str(s);
                let c = self.lowerer.builder.add_const(Val::const_str(sidx));
                self.emit(Inst::new(Op::PushConst, 0, c));
                Ok(ExprTy::Str)
            }
            _ => Err(CompileError::Unsupported {
                detail: "non-scalar const cannot be pushed directly".into(),
            }),
        }
    }

    pub(super) fn compile_field_access(
        &mut self,
        f: &syn::ExprField,
    ) -> Result<ExprTy, CompileError> {
        if let Some(ty) = self.compile_ecs_field(f)? {
            return Ok(ty);
        }
        let syn::Member::Named(field_ident) = &f.member else {
            return Err(CompileError::Unsupported {
                detail: "tuple index access not yet supported".into(),
            });
        };
        let fname = ident_name(field_ident);

        if fname == "item"
            && let Expr::Path(base) = f.base.as_ref()
            && let Some(env) = &self.compose_env
            && env
                .plain_params
                .iter()
                .any(|(name, ty)| *ty == ExprTy::CellEvent && *name == path_to_string(&base.path))
        {
            self.compile_expr(&f.base)?;
            return Ok(ExprTy::CellItem);
        }

        // Nested scroll event fields: `ev.new.x`, `ev.new.y`, `ev.old.x`, `ev.old.y`, `ev.offset.x`, `ev.offset.y`
        if let Expr::Field(inner) = f.base.as_ref()
            && let Expr::Path(p) = inner.base.as_ref()
            && self.event_param.as_deref() == Some(path_to_string(&p.path).as_str())
            && let syn::Member::Named(mid_ident) = &inner.member
        {
            use mirui_schema::event::EventId;
            let mid = mid_ident.to_string();
            let known = match self.named_event {
                None => true,
                Some(EventId::ScrollChanged) => matches!(mid.as_str(), "new" | "old"),
                Some(EventId::ScrollStarted | EventId::ScrollEnded) => mid == "offset",
                Some(_) => false,
            };
            let ev_idx = match (mid.as_str(), fname.as_str()) {
                ("new" | "offset", "x") => Some(0u8),
                ("new" | "offset", "y") => Some(1u8),
                ("old", "x") => Some(2u8),
                ("old", "y") => Some(3u8),
                _ => None,
            };
            if known && let Some(ev_idx) = ev_idx {
                self.emit(Inst::new(Op::LoadEventField, ev_idx, 0));
                return Ok(ExprTy::Fixed);
            }
        }

        if let Some((model_name, is_self_chain)) = self.resolve_local_model_receiver(&f.base)
            && let Some((slot_idx, (fidx, fty))) = self
                .lowerer
                .models
                .get(&model_name)
                .and_then(|m| m.fields.get(&fname).copied().map(|f| (m.slot_index, f)))
        {
            let op = if is_self_chain && self.mut_self {
                Op::ModelLoadFieldUntracked
            } else {
                Op::ModelLoadField
            };
            self.emit(Inst::new(op, slot_idx, fidx));
            return Ok(fty);
        }

        // `self.field` inside #[model] impl
        if let Expr::Path(p) = f.base.as_ref() {
            let base = path_to_string(&p.path);
            if base == "self"
                && let Some((ref mname, slot_idx)) = self.self_model
            {
                let (fidx, fty) = self
                    .lowerer
                    .models
                    .get(mname)
                    .and_then(|m| m.fields.get(&fname).copied())
                    .ok_or_else(|| CompileError::UndefinedSymbol {
                        name: format!("{mname}.{fname}"),
                    })?;
                let op = if self.mut_self {
                    Op::ModelLoadFieldUntracked
                } else {
                    Op::ModelLoadField
                };
                self.emit(Inst::new(op, slot_idx, fidx));
                return Ok(fty);
            }

            // Payload fields of the bound event. Extension event payloads are not
            // described by the extension schema, so their fields cannot be read.
            if self.event_param.as_deref() == Some(base.as_str()) {
                if let Some(ty) = self.compile_event_payload_field(&fname)? {
                    return Ok(ty);
                }
                let Some(event) = self.named_event else {
                    return Err(CompileError::Unsupported {
                        detail: format!(
                            "`{base}.{fname}`: payload fields of extension events are not \
                             described by the extension schema and cannot be read in a dynamic \
                             module; help: have the extension store the value in a model or \
                             resource and read it from there"
                        ),
                    });
                };
                let slot = event_field(event, &fname);
                let Some((ev_idx, ev_ty)) = slot else {
                    return Err(CompileError::UndefinedSymbol {
                        name: format!("event.{fname}"),
                    });
                };
                self.emit(Inst::new(Op::LoadEventField, ev_idx, 0));
                return Ok(ev_ty);
            }

            // `model_param.field` inside #[compose]
            if let Some(binding) = self
                .compose_env
                .as_ref()
                .and_then(|e| e.model_params.get(&base))
                .cloned()
            {
                match binding {
                    ModelBinding::Local(mname) => {
                        let (slot_idx, (fidx, fty)) = self
                            .lowerer
                            .models
                            .get(&mname)
                            .and_then(|m| m.fields.get(&fname).copied().map(|f| (m.slot_index, f)))
                            .ok_or_else(|| CompileError::UndefinedSymbol {
                                name: format!("{mname}.{fname}"),
                            })?;
                        self.emit(Inst::new(Op::ModelLoadField, slot_idx, fidx));
                        return Ok(fty);
                    }
                    ModelBinding::Host(_mname, imp_idx) => {
                        // Host field index resolved by stable field index (0..N) via FNV hash or slot
                        let field_slot = host_field_slot_hint(&fname);
                        self.emit(Inst::new(Op::HostModelGetField, imp_idx as u8, field_slot));
                        return Ok(ExprTy::Unknown);
                    }
                }
            }
        }

        Err(CompileError::Unsupported {
            detail: format!("unsupported field access `{}`", quote::quote!(#f)),
        })
    }

    pub(super) fn compile_binary(&mut self, bin: &ExprBinary) -> Result<ExprTy, CompileError> {
        // Compound assignment (`+=`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`, `<<=`, `>>=`)
        if matches!(
            bin.op,
            BinOp::AddAssign(_)
                | BinOp::SubAssign(_)
                | BinOp::MulAssign(_)
                | BinOp::DivAssign(_)
                | BinOp::RemAssign(_)
                | BinOp::BitAndAssign(_)
                | BinOp::BitOrAssign(_)
                | BinOp::BitXorAssign(_)
                | BinOp::ShlAssign(_)
                | BinOp::ShrAssign(_)
        ) {
            return self.compile_compound_assign(bin);
        }

        // Short-circuit `&&` and `||`
        if matches!(bin.op, BinOp::And(_)) {
            self.compile_expr(&bin.left)?;
            self.emit(Inst::op(Op::Dup));
            let jmp_false = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
            self.emit(Inst::op(Op::Pop));
            self.compile_expr(&bin.right)?;
            let end = self.code.len();
            self.patch_jump(jmp_false, end);
            return Ok(ExprTy::Bool);
        }
        if matches!(bin.op, BinOp::Or(_)) {
            self.compile_expr(&bin.left)?;
            self.emit(Inst::op(Op::Dup));
            let jmp_true = self.emit(Inst::new(Op::JumpIfTrue, 0, 0));
            self.emit(Inst::op(Op::Pop));
            self.compile_expr(&bin.right)?;
            let end = self.code.len();
            self.patch_jump(jmp_true, end);
            return Ok(ExprTy::Bool);
        }

        let mut lt = self.compile_expr(&bin.left)?;
        let mut rt = self.compile_expr(&bin.right)?;
        if (lt == ExprTy::Str || rt == ExprTy::Str)
            && !matches!(bin.op, BinOp::Eq(_) | BinOp::Ne(_))
        {
            let help = if matches!(bin.op, BinOp::Add(_)) {
                "help: build the text with `format!(\"{}{}\", a, b)` or `push_str`"
            } else {
                "help: compare strings with `==` or `!=`"
            };
            return Err(CompileError::Unsupported {
                detail: format!(
                    "`{}` on strings is not supported in dynamic modules; {help}",
                    quote::quote!(#bin)
                ),
            });
        }
        let is_fixed = lt == ExprTy::Fixed || rt == ExprTy::Fixed;
        if is_fixed && lt != ExprTy::Fixed && matches!(lt, ExprTy::I32 | ExprTy::U32) {
            // Stack has [left: int, right: Fixed]; spill right, widen left, reload right.
            let tmp_r = self.alloc_local(format!("__fix_r_{}", self.next_local), rt)?;
            self.emit(Inst::new(Op::StoreLocal, tmp_r, 0));
            if lt == ExprTy::U32 {
                self.emit(Inst::op(Op::U32ToI32));
            }
            self.emit(Inst::op(Op::FixedFromInt));
            self.emit(Inst::new(Op::LoadLocal, tmp_r, 0));
            lt = ExprTy::Fixed;
        }
        if is_fixed && rt != ExprTy::Fixed && matches!(rt, ExprTy::I32 | ExprTy::U32) {
            if rt == ExprTy::U32 {
                self.emit(Inst::op(Op::U32ToI32));
            }
            self.emit(Inst::op(Op::FixedFromInt));
            rt = ExprTy::Fixed;
        }
        if !is_fixed && lt == ExprTy::U32 && rt == ExprTy::I32 {
            self.emit(Inst::op(Op::I32ToU32));
            rt = ExprTy::U32;
        } else if !is_fixed && lt == ExprTy::I32 && rt == ExprTy::U32 {
            let tmp_r = self.alloc_local(format!("__u32_r_{}", self.next_local), rt)?;
            self.emit(Inst::new(Op::StoreLocal, tmp_r, 0));
            self.emit(Inst::op(Op::I32ToU32));
            self.emit(Inst::new(Op::LoadLocal, tmp_r, 0));
            lt = ExprTy::U32;
        }

        let (op, out_ty) = match bin.op {
            BinOp::Add(_) => (
                if is_fixed { Op::FixedAdd } else { Op::Add },
                if is_fixed { ExprTy::Fixed } else { lt },
            ),
            BinOp::Sub(_) => (
                if is_fixed { Op::FixedSub } else { Op::Sub },
                if is_fixed { ExprTy::Fixed } else { lt },
            ),
            BinOp::Mul(_) => (
                if is_fixed { Op::FixedMul } else { Op::Mul },
                if is_fixed { ExprTy::Fixed } else { lt },
            ),
            BinOp::Div(_) => (
                if is_fixed { Op::FixedDiv } else { Op::Div },
                if is_fixed { ExprTy::Fixed } else { lt },
            ),
            BinOp::Rem(_) => (Op::Mod, lt),
            BinOp::BitAnd(_) => (Op::BitAnd, lt),
            BinOp::BitOr(_) => (Op::BitOr, lt),
            BinOp::BitXor(_) => (Op::BitXor, lt),
            BinOp::Shl(_) => (Op::Shl, lt),
            BinOp::Shr(_) => (Op::Shr, lt),
            BinOp::Eq(_) if lt == ExprTy::Str || rt == ExprTy::Str => {
                self.emit(Inst::op(Op::StrEq));
                return Ok(ExprTy::Bool);
            }
            BinOp::Ne(_) if lt == ExprTy::Str || rt == ExprTy::Str => {
                self.emit(Inst::op(Op::StrEq));
                self.emit(Inst::op(Op::Not));
                return Ok(ExprTy::Bool);
            }
            BinOp::Eq(_) => (Op::Eq, ExprTy::Bool),
            BinOp::Ne(_) => (Op::Ne, ExprTy::Bool),
            BinOp::Lt(_) => (Op::Lt, ExprTy::Bool),
            BinOp::Le(_) => (Op::Le, ExprTy::Bool),
            BinOp::Gt(_) => (Op::Gt, ExprTy::Bool),
            BinOp::Ge(_) => (Op::Ge, ExprTy::Bool),
            _ => {
                return Err(CompileError::Unsupported {
                    detail: "unsupported binary operator".into(),
                });
            }
        };
        self.emit(Inst::op(op));
        Ok(out_ty)
    }

    pub(super) fn compile_compound_assign(
        &mut self,
        bin: &ExprBinary,
    ) -> Result<ExprTy, CompileError> {
        let lhs_ty = self.compile_expr(&bin.left)?;
        let rhs_ty = self.compile_expr(&bin.right)?;
        // `*text += suffix` appends to the string slot in place.
        if lhs_ty == ExprTy::Str && matches!(bin.op, BinOp::AddAssign(_)) {
            self.emit(Inst::op(Op::StrPush));
            return Ok(ExprTy::Unit);
        }
        let is_fixed = lhs_ty == ExprTy::Fixed || rhs_ty == ExprTy::Fixed;
        if is_fixed && rhs_ty != ExprTy::Fixed {
            if rhs_ty == ExprTy::U32 {
                self.emit(Inst::op(Op::U32ToI32));
            }
            self.emit(Inst::op(Op::FixedFromInt));
        } else if !is_fixed && lhs_ty != ExprTy::Unknown {
            self.coerce_top_to(rhs_ty, lhs_ty);
        }
        let op = match bin.op {
            BinOp::AddAssign(_) => {
                if is_fixed {
                    Op::FixedAdd
                } else {
                    Op::Add
                }
            }
            BinOp::SubAssign(_) => {
                if is_fixed {
                    Op::FixedSub
                } else {
                    Op::Sub
                }
            }
            BinOp::MulAssign(_) => {
                if is_fixed {
                    Op::FixedMul
                } else {
                    Op::Mul
                }
            }
            BinOp::DivAssign(_) => {
                if is_fixed {
                    Op::FixedDiv
                } else {
                    Op::Div
                }
            }
            BinOp::RemAssign(_) => Op::Mod,
            BinOp::BitAndAssign(_) => Op::BitAnd,
            BinOp::BitOrAssign(_) => Op::BitOr,
            BinOp::BitXorAssign(_) => Op::BitXor,
            BinOp::ShlAssign(_) => Op::Shl,
            BinOp::ShrAssign(_) => Op::Shr,
            _ => unreachable!(),
        };
        self.emit(Inst::op(op));
        let out_ty = if is_fixed { ExprTy::Fixed } else { lhs_ty };
        self.store_lvalue(&bin.left, out_ty)?;
        Ok(ExprTy::Unit)
    }

    pub(super) fn compile_assign(&mut self, assign: &ExprAssign) -> Result<ExprTy, CompileError> {
        let rhs_ty = self.compile_expr_as_val(&assign.right)?;
        self.store_lvalue(&assign.left, rhs_ty)?;
        Ok(ExprTy::Unit)
    }

    pub(super) fn store_lvalue(
        &mut self,
        target: &Expr,
        rhs_ty: ExprTy,
    ) -> Result<(), CompileError> {
        if self.store_ecs_field(target, rhs_ty)? {
            return Ok(());
        }
        let target = unwrap_expr_wrappers(target);
        if let Expr::Unary(unary) = target
            && matches!(unary.op, UnOp::Deref(_))
            && let Some((slot, target_ty)) = self.by_ref_local(&unary.expr)
        {
            self.coerce_top_to(rhs_ty, target_ty);
            self.emit(Inst::new(Op::StoreLocal, slot, 0));
            return Ok(());
        }
        if self.by_ref_local(target).is_some()
            && let Expr::Path(p) = target
        {
            let name = path_to_string(&p.path);
            return Err(CompileError::TypeMismatch {
                detail: format!("`{name}` is a `&mut` binding; assign through `*{name}`"),
            });
        }
        match target {
            Expr::Path(p) => {
                let name = path_to_string(&p.path);
                let (slot, target_ty) = self
                    .locals
                    .get(&name)
                    .copied()
                    .ok_or(CompileError::UndefinedSymbol { name })?;
                self.coerce_top_to(rhs_ty, target_ty);
                self.emit(Inst::new(Op::StoreLocal, slot, 0));
                Ok(())
            }
            Expr::Field(f) => {
                let syn::Member::Named(field_ident) = &f.member else {
                    return Err(CompileError::Unsupported {
                        detail: "tuple field assignment".into(),
                    });
                };
                let fname = ident_name(field_ident);
                if let Some((mname, true)) = self.resolve_local_model_receiver(&f.base) {
                    if !self.mut_self {
                        return Err(CompileError::Unsupported {
                            detail: format!("cannot mutate `self.{fname}` in a `&self` method"),
                        });
                    }
                    let (slot_idx, fidx, fty) = self
                        .lowerer
                        .models
                        .get(&mname)
                        .and_then(|m| {
                            m.fields
                                .get(&fname)
                                .copied()
                                .map(|(fidx, fty)| (m.slot_index, fidx, fty))
                        })
                        .ok_or_else(|| CompileError::UndefinedSymbol {
                            name: format!("{mname}.{fname}"),
                        })?;
                    if fty == ExprTy::Document {
                        return Err(CompileError::Unsupported {
                            detail: format!(
                                "cannot replace the document `self.{fname}`; use `set_text`"
                            ),
                        });
                    }
                    self.coerce_top_to(rhs_ty, fty);
                    self.emit(Inst::new(Op::ModelStoreField, slot_idx, fidx));
                    return Ok(());
                }
                Err(CompileError::Unsupported {
                    detail: "can only assign to locals or `self.field`".into(),
                })
            }
            _ => Err(CompileError::Unsupported {
                detail: "unsupported assignment target".into(),
            }),
        }
    }

    /// The slot and type of `expr` when it names a `&mut` stand-in local.
    fn by_ref_local(&self, expr: &Expr) -> Option<(u8, ExprTy)> {
        let Expr::Path(path) = unwrap_expr_wrappers(expr) else {
            return None;
        };
        let (slot, ty) = *self.locals.get(&path_to_string(&path.path))?;
        self.by_ref_locals.contains(&slot).then_some((slot, ty))
    }

    /// A `TextDocument` method whose receiver is already on the stack.
    fn compile_document_method(&mut self, mc: &ExprMethodCall) -> Result<ExprTy, CompileError> {
        let method = ident_name(&mc.method);
        let (kind, ty) = match (method.as_str(), mc.args.len()) {
            ("read", 1) => (DocumentOpKind::Text, ExprTy::Str),
            ("len", 0) => (DocumentOpKind::Len, ExprTy::U32),
            ("is_empty", 0) => (DocumentOpKind::IsEmpty, ExprTy::Bool),
            ("revision", 0) => (DocumentOpKind::Revision, ExprTy::U32),
            ("capacity", 0) => (DocumentOpKind::Capacity, ExprTy::U32),
            ("set_text", 1) => (DocumentOpKind::SetText, ExprTy::Result),
            ("set_capacity", 1) => (DocumentOpKind::SetCapacity, ExprTy::Result),
            ("replace", 2) => (DocumentOpKind::Replace, ExprTy::Result),
            _ => {
                return Err(CompileError::Unsupported {
                    detail: format!("unsupported `TextDocument` method `{method}`"),
                });
            }
        };
        if ty == ExprTy::Result && !self.mut_self && is_rooted_at_self(&mc.receiver) {
            return Err(CompileError::Unsupported {
                detail: format!("cannot call `TextDocument::{method}` from a `&self` method"),
            });
        }
        let op = Inst::new(Op::DocumentOp, kind as u8, 0);
        match kind {
            DocumentOpKind::Text => {
                self.emit(op);
                return self.compile_text_reader(&mc.args[0]);
            }
            DocumentOpKind::Replace => {
                let Expr::Range(range) = unwrap_expr_wrappers(&mc.args[0]) else {
                    return Err(CompileError::Unsupported {
                        detail: "`TextDocument::replace` takes a byte range `start..end`".into(),
                    });
                };
                if matches!(range.limits, syn::RangeLimits::Closed(_)) {
                    return Err(CompileError::Unsupported {
                        detail: "`TextDocument::replace` takes a half-open range".into(),
                    });
                }
                match &range.start {
                    Some(start) => {
                        self.compile_expr_as_val(start)?;
                    }
                    None => {
                        self.emit(Inst::new(Op::PushSmallI32, 0, 0));
                    }
                }
                match &range.end {
                    Some(end) => {
                        self.compile_expr_as_val(end)?;
                    }
                    None => {
                        self.compile_expr(&mc.receiver)?;
                        self.emit(Inst::new(Op::DocumentOp, DocumentOpKind::Len as u8, 0));
                    }
                }
                self.compile_text_argument(&mc.args[1])?;
            }
            DocumentOpKind::SetText => self.compile_text_argument(&mc.args[0])?,
            DocumentOpKind::SetCapacity => {
                self.compile_expr_as_val(&mc.args[0])?;
            }
            _ => {}
        }
        self.emit(op);
        Ok(ty)
    }

    pub(super) fn compile_text_argument(&mut self, expr: &Expr) -> Result<(), CompileError> {
        if self.compile_expr(expr)? != ExprTy::Str {
            return Err(CompileError::TypeMismatch {
                detail: "expected text".into(),
            });
        }
        Ok(())
    }

    /// `read(FnOnce(&str) -> R)`: bind the text on the stack to the closure
    /// parameter and run the body in place.
    pub(super) fn compile_text_reader(&mut self, reader: &Expr) -> Result<ExprTy, CompileError> {
        let unsupported = || CompileError::Unsupported {
            detail: "`read` expects a closure `|text| ...`".into(),
        };
        let Expr::Closure(closure) = unwrap_expr_wrappers(reader) else {
            return Err(unsupported());
        };
        if closure.inputs.len() != 1 {
            return Err(unsupported());
        }
        let mut pat = &closure.inputs[0];
        if let Pat::Type(typed) = pat {
            pat = &typed.pat;
        }
        let saved_locals = self.locals.clone();
        let saved_ecs = self.ecs.clone();
        let slot = match pat {
            Pat::Ident(ident) if ident.by_ref.is_none() && ident.subpat.is_none() => {
                self.alloc_local(ident.ident.to_string(), ExprTy::Str)?
            }
            Pat::Wild(_) => self.reserve_local()?,
            _ => return Err(unsupported()),
        };
        self.emit(Inst::new(Op::StoreLocal, slot, 0));

        let outer_loops = core::mem::take(&mut self.loops);
        self.animation_returns
            .push((self.ecs.cursor_depth, Vec::new()));
        let body = self.compile_expr(&closure.body);
        let (_, returns) = self.animation_returns.pop().expect("reader body scope");
        self.loops = outer_loops;
        self.locals = saved_locals;
        self.ecs = saved_ecs;
        let body = body?;
        if returns.iter().any(|(_, ty)| *ty != body) {
            return Err(CompileError::TypeMismatch {
                detail: "`read` closure returns different types".into(),
            });
        }
        let end = self.code.len();
        for (jump, _) in returns {
            self.patch_jump(jump, end);
        }
        Ok(body)
    }

    /// `Signal::update(FnOnce(&mut T))`: copy the value into a local, run the closure
    /// body against it, then publish the local. Reading does not subscribe and
    /// publishing always notifies, as in the native signal.
    fn compile_signal_update(
        &mut self,
        elem: SignalElem,
        callback: &Expr,
    ) -> Result<ExprTy, CompileError> {
        let unsupported = |detail: &str| CompileError::Unsupported {
            detail: detail.into(),
        };
        let Expr::Closure(closure) = unwrap_expr_wrappers(callback) else {
            return Err(unsupported("`Signal::update` expects a closure `|v| ...`"));
        };
        if closure.inputs.len() != 1 {
            return Err(unsupported("`Signal::update` closure takes one parameter"));
        }
        let mut elem_ty = elem.ty();
        let mut pat = &closure.inputs[0];
        if let Pat::Type(typed) = pat {
            let syn::Type::Reference(reference) = typed.ty.as_ref() else {
                return Err(unsupported("`Signal::update` closure receives `&mut T`"));
            };
            if reference.mutability.is_none() {
                return Err(unsupported("`Signal::update` closure receives `&mut T`"));
            }
            if elem_ty == ExprTy::Unknown {
                elem_ty = self
                    .lowerer
                    .resolve_expr_ty(&type_short_name(&reference.elem));
            }
            pat = &typed.pat;
        }
        let name = match pat {
            Pat::Ident(ident) if ident.by_ref.is_none() && ident.subpat.is_none() => {
                Some(ident.ident.to_string())
            }
            Pat::Wild(_) => None,
            _ => {
                return Err(unsupported(
                    "`Signal::update` closure requires an identifier or `_` parameter",
                ));
            }
        };

        self.emit(Inst::op(Op::Dup));
        self.emit(Inst::new(Op::SignalGet, 1, 0));
        let saved_locals = self.locals.clone();
        let saved_ecs = self.ecs.clone();
        let slot = match name {
            Some(name) => self.alloc_local(name, elem_ty)?,
            None => self.reserve_local()?,
        };
        self.by_ref_locals.insert(slot);
        self.emit(Inst::new(Op::StoreLocal, slot, 0));

        let outer_loops = core::mem::take(&mut self.loops);
        self.animation_returns
            .push((self.ecs.cursor_depth, Vec::new()));
        let body = self.compile_expr(&closure.body);
        let (_, returns) = self
            .animation_returns
            .pop()
            .expect("signal update body scope");
        self.loops = outer_loops;
        self.locals = saved_locals;
        self.ecs = saved_ecs;
        if body? != ExprTy::Unit || returns.iter().any(|(_, ty)| *ty != ExprTy::Unit) {
            return Err(CompileError::TypeMismatch {
                detail: "`Signal::update` closure must return `()`; it receives `&mut T`, so write `*v = ...` or `*v += ...`".into(),
            });
        }
        let publish = self.code.len();
        for (jump, _) in returns {
            self.patch_jump(jump, publish);
        }
        self.emit(Inst::new(Op::LoadLocal, slot, 0));
        self.emit(Inst::new(Op::SignalSet, 1, 0));
        Ok(ExprTy::Unit)
    }

    pub(super) fn compile_unary(&mut self, u: &ExprUnary) -> Result<ExprTy, CompileError> {
        // Handle `-2147483648` (`i32::MIN`) directly before parsing positive literal as `i32`.
        if matches!(u.op, UnOp::Neg(_))
            && let Expr::Lit(ExprLit {
                lit: Lit::Int(i), ..
            }) = u.expr.as_ref()
            && matches!(i.suffix(), "" | "i8" | "i16" | "i32" | "isize")
            && let Ok(v) = format!("-{}", i.base10_digits()).parse::<i32>()
        {
            if let Ok(small) = i16::try_from(v) {
                self.emit(Inst::new(Op::PushSmallI32, 0, small as u16));
            } else {
                let c = self.lowerer.builder.add_const(Val::i32(v));
                self.emit(Inst::new(Op::PushConst, 0, c));
            }
            return Ok(ExprTy::I32);
        }

        let ty = self.compile_expr(&u.expr)?;
        match u.op {
            UnOp::Neg(_) => {
                self.emit(Inst::op(Op::Neg));
                Ok(ty)
            }
            UnOp::Not(_) => match ty {
                ExprTy::Bool | ExprTy::Unknown => {
                    self.emit(Inst::op(Op::Not));
                    Ok(ExprTy::Bool)
                }
                ExprTy::I32 | ExprTy::U32 => {
                    self.emit(Inst::op(Op::BitNot));
                    Ok(ty)
                }
                _ => Err(CompileError::Unsupported {
                    detail: "unary `!` is only supported on `bool`, `i32`, and `u32`".into(),
                }),
            },
            UnOp::Deref(_) => Ok(ty),
            _ => Err(CompileError::Unsupported {
                detail: "unsupported unary op".into(),
            }),
        }
    }

    pub(super) fn compile_call(&mut self, call: &ExprCall) -> Result<ExprTy, CompileError> {
        let Expr::Path(p) = call.func.as_ref() else {
            return Err(CompileError::Unsupported {
                detail: "indirect function calls not supported".into(),
            });
        };
        let name = path_to_string(&p.path);

        let mut constructor = name.rsplit("::");
        match (constructor.next(), constructor.next()) {
            (Some("preset"), Some(kind @ ("Tween" | "Spring"))) if call.args.len() == 3 => {
                let kind = if kind == "Tween" {
                    ExprTy::Tween
                } else {
                    ExprTy::Spring
                };
                return self.compile_motion(
                    &call.args[2],
                    &call.args[0],
                    &call.args[1],
                    PlayMode::Once.operand(),
                    kind,
                );
            }
            (Some("from"), Some("Motion")) if call.args.len() == 1 => {
                if !matches!(
                    self.compile_expr(&call.args[0])?,
                    ExprTy::Motion | ExprTy::Tween | ExprTy::Spring
                ) {
                    return Err(CompileError::TypeMismatch {
                        detail: "`Motion::from` takes a `Tween`, `Spring`, or `Motion`".into(),
                    });
                }
                return Ok(ExprTy::Motion);
            }
            (Some("ease_to"), Some("Tween")) if call.args.len() == 3 => {
                let duration = &call.args[2];
                let config = syn::parse_quote!(TweenConfig::new(#duration, &ease::OUT_QUAD));
                return self.compile_motion(
                    &config,
                    &call.args[0],
                    &call.args[1],
                    PlayMode::Once.operand(),
                    ExprTy::Tween,
                );
            }
            (Some("new"), Some("Tween")) => {
                if call.args.len() != 5 {
                    return Err(CompileError::Unsupported {
                        detail: "Tween::new requires five arguments, including PlayMode".into(),
                    });
                }
                let duration = &call.args[2];
                let ease = &call.args[3];
                let config: Expr = syn::parse_quote!(TweenConfig::new(#duration, #ease));
                let mode_variant = match &call.args[4] {
                    Expr::Path(path) => {
                        let mut segments = path.path.segments.iter().rev();
                        let variant = segments.next();
                        if segments
                            .next()
                            .is_some_and(|segment| segment.ident == "PlayMode")
                        {
                            variant.map(|segment| segment.ident.to_string())
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                let Some(mode) = mode_variant
                    .and_then(|variant| PlayMode::from_name(&variant))
                    .map(PlayMode::operand)
                else {
                    return Err(crate::error::CompileError::Unsupported {
                        detail: "expected a Tween PlayMode variant".into(),
                    });
                };
                return self.compile_motion(
                    &config,
                    &call.args[0],
                    &call.args[1],
                    mode,
                    ExprTy::Tween,
                );
            }
            _ => {}
        }

        let is_scope = matches!(
            p.path
                .segments
                .last()
                .map(|s| s.ident.to_string())
                .as_deref(),
            Some("without_animation" | "with_transition")
        );
        if is_scope {
            let override_value = p
                .path
                .segments
                .last()
                .map(|s| s.ident.to_string())
                .as_deref()
                == Some("with_transition");
            let arg = usize::from(override_value);
            let Some(Expr::Closure(closure)) = call.args.get(arg) else {
                return Err(CompileError::Unsupported {
                    detail: "animation scope requires an inline zero-argument closure".into(),
                });
            };
            if call.args.len() != arg + 1 || !closure.inputs.is_empty() {
                return Err(CompileError::Unsupported {
                    detail: "animation scope requires an inline zero-argument closure".into(),
                });
            }
            if override_value
                && !matches!(
                    self.compile_expr(&call.args[0])?,
                    ExprTy::Transition | ExprTy::Unknown
                )
            {
                return Err(super::const_eval::invalid_transition());
            }
            self.emit(Inst::new(Op::PushAnimOverride, arg as u8, 0));
            let outer_loops = core::mem::take(&mut self.loops);
            self.animation_returns
                .push((self.ecs.cursor_depth, Vec::new()));
            let result = self.compile_expr(&closure.body);
            let (_, returns) = self
                .animation_returns
                .pop()
                .expect("inline animation scope");
            self.loops = outer_loops;
            let mut ty = result?;
            let pop = self.code.len();
            for (jump, return_ty) in returns {
                if ty == ExprTy::Unit {
                    ty = return_ty;
                }
                self.patch_jump(jump, pop);
            }
            self.emit(Inst::op(Op::PopAnimOverride));
            return Ok(ty);
        }
        if name.ends_with("Transition::immediate") && call.args.is_empty() {
            let val = self.lowerer.eval_const_call(call)?;
            return self.emit_const_value(&val);
        }

        if name.ends_with("TransformOrigin::new") && call.args.len() == 2 {
            for arg in &call.args {
                let ty = self.compile_expr(arg)?;
                self.coerce_top_to(ty, ExprTy::Fixed);
            }
            self.emit(Inst::op(Op::MakeOrigin));
            return Ok(ExprTy::Unknown);
        }
        // Builtin constructors (dynamic args supported!)
        if name.ends_with("Fixed::from_int") && call.args.len() == 1 {
            let t = self.compile_expr(&call.args[0])?;
            self.coerce_top_to(t, ExprTy::Fixed);
            return Ok(ExprTy::Fixed);
        }
        if name.ends_with("Fixed::from_bits") && call.args.len() == 1 {
            let t = self.compile_expr(&call.args[0])?;
            self.coerce_top_to(t, ExprTy::I32);
            self.emit(Inst::new(Op::FixedMath, 7, 0));
            return Ok(ExprTy::Fixed);
        }
        if name.ends_with("Fixed::sin_deg") && call.args.len() == 1 {
            let t = self.compile_expr(&call.args[0])?;
            self.coerce_top_to(t, ExprTy::Fixed);
            self.emit(Inst::new(Op::FixedMath, 0, 0));
            return Ok(ExprTy::Fixed);
        }
        if name.ends_with("Fixed::cos_deg") && call.args.len() == 1 {
            let t = self.compile_expr(&call.args[0])?;
            self.coerce_top_to(t, ExprTy::Fixed);
            self.emit(Inst::new(Op::FixedMath, 1, 0));
            return Ok(ExprTy::Fixed);
        }
        if (name.ends_with("Dimension::Px") || name.ends_with("Dimension::px"))
            && call.args.len() == 1
        {
            let t = self.compile_expr(&call.args[0])?;
            self.coerce_top_to(t, ExprTy::Fixed);
            self.emit(Inst::op(Op::MakeDimensionPx));
            return Ok(ExprTy::Dimension);
        }
        if name.ends_with("Color::rgba") && call.args.len() == 4 {
            for a in &call.args {
                let t = self.compile_expr(a)?;
                self.coerce_top_to(t, ExprTy::I32);
            }
            self.emit(Inst::op(Op::MakeColorRgba));
            return Ok(ExprTy::Color);
        }
        if name.ends_with("Color::rgb") && call.args.len() == 3 {
            for a in &call.args {
                let t = self.compile_expr(a)?;
                self.coerce_top_to(t, ExprTy::I32);
            }
            self.emit(Inst::new(Op::PushSmallI32, 0, 255));
            self.emit(Inst::op(Op::MakeColorRgba));
            return Ok(ExprTy::Color);
        }
        if let Some(kind) = super::const_eval::transform_3d_constructor(&name) {
            if call.args.len() != usize::from(kind.arity()) {
                return Err(super::const_eval::invalid_transform());
            }
            for arg in &call.args {
                let ty = self.compile_expr(arg)?;
                self.coerce_top_to(ty, ExprTy::Fixed);
            }
            self.emit(Inst::new(Op::MakeTransform3D, kind as u8, 0));
            return Ok(ExprTy::Transform3D);
        }
        let mut path = name.rsplit("::");
        let affine_op = match (path.next(), path.next(), call.args.len()) {
            (Some("translate"), Some("Transform"), 2) => Some(Op::MakeTransformTranslate),
            (Some("scale"), Some("Transform"), 2) => Some(Op::MakeTransformScale),
            (Some("rotate_deg"), Some("Transform"), 1) => Some(Op::MakeTransformRotate),
            (Some("skew_deg"), Some("Transform"), 2) => Some(Op::MakeTransformSkew),
            _ => None,
        };
        if let Some(op) = affine_op {
            for arg in &call.args {
                let ty = self.compile_expr(arg)?;
                self.coerce_top_to(ty, ExprTy::Fixed);
            }
            self.emit(Inst::op(op));
            return Ok(ExprTy::Transform);
        }

        if (name.ends_with("Padding::all") || name.ends_with("Padding::px")) && call.args.len() == 1
        {
            let t = self.compile_expr(&call.args[0])?;
            self.coerce_top_to(t, ExprTy::Fixed);
            self.emit(Inst::op(Op::MakePaddingAll));
            return Ok(ExprTy::Unknown);
        }
        if (name.ends_with("Padding::hv") || name.ends_with("Padding::hv_px"))
            && call.args.len() == 2
        {
            for a in &call.args {
                let t = self.compile_expr(a)?;
                self.coerce_top_to(t, ExprTy::Fixed);
            }
            self.emit(Inst::op(Op::MakePaddingHv));
            return Ok(ExprTy::Unknown);
        }
        if name == "i32::from" && call.args.len() == 1 {
            let t = self.compile_expr(&call.args[0])?;
            self.coerce_top_to(t, ExprTy::I32);
            return Ok(ExprTy::I32);
        }
        if (name == "u32::from" || name == "usize::from") && call.args.len() == 1 {
            let t = self.compile_expr(&call.args[0])?;
            self.coerce_top_to(t, ExprTy::U32);
            return Ok(ExprTy::U32);
        }
        if (name == "Some" || name == "Option::Some" || name.ends_with("::Option::Some"))
            && call.args.len() == 1
        {
            self.compile_expr_as_val(&call.args[0])?;
            return Ok(ExprTy::Option);
        }
        if (name == "Ok" || name == "Result::Ok" || name.ends_with("::Result::Ok"))
            && call.args.len() == 1
        {
            self.compile_expr_as_val(&call.args[0])?;
            return Ok(ExprTy::Result);
        }
        if (name == "Err" || name == "Result::Err" || name.ends_with("::Result::Err"))
            && call.args.len() == 1
        {
            self.compile_expr_as_val(&call.args[0])?;
            self.emit(Inst::op(Op::WrapErr));
            return Ok(ExprTy::Result);
        }
        if (name == "String::new" || name.ends_with("::String::new")) && call.args.is_empty() {
            let sidx = self.lowerer.builder.add_str("");
            let c = self.lowerer.builder.add_const(Val::const_str(sidx));
            self.emit(Inst::new(Op::PushConst, 0, c));
            self.emit(Inst::op(Op::StrNew));
            return Ok(ExprTy::Str);
        }
        if (name == "String::from" || name.ends_with("::String::from")) && call.args.len() == 1 {
            self.compile_expr(&call.args[0])?;
            self.emit(Inst::op(Op::StrNew));
            return Ok(ExprTy::Str);
        }
        if (name == "Signal::new" || name.ends_with("::Signal::new")) && call.args.len() == 1 {
            let elem = self.compile_expr_as_val(&call.args[0])?;
            self.emit(Inst::op(Op::SignalNew));
            return Ok(ExprTy::Signal(SignalElem::of(elem)));
        }
        // Single-scalar payload enum constructor: `MyEnum::Variant(payload_expr)`
        if let Some((ty_name, var_name)) = name.rsplit_once("::")
            && call.args.len() == 1
            && let Some((type_id, disc, payload_ty)) = self
                .lowerer
                .enums
                .get(ty_name)
                .and_then(|m| m.variants.get(var_name).map(|&(d, pt)| (m.type_id, d, pt)))
        {
            let actual = self.compile_expr_as_val(&call.args[0])?;
            if let Some(target_ty) = payload_ty {
                self.coerce_top_to(actual, target_ty);
            }
            self.emit(Inst::new(Op::MakeEnumPayload, 0, disc as u16));
            return Ok(ExprTy::Enum(type_id));
        }

        // Const-evaluable builtin calls
        if let Ok(c) = self.lowerer.eval_const_call(call) {
            return self.emit_const_value(&c);
        }

        // Local or cross-file helper function call
        if let Some(meta) = self.lowerer.fns.get(&name).copied() {
            self.compile_call_args(meta.fn_idx, call.args.iter())?;
            self.emit(Inst::new(Op::Call, call.args.len() as u8, meta.fn_idx));
            if meta.ret_ty == ExprTy::Unit {
                self.emit(Inst::op(Op::Pop));
            }
            return Ok(meta.ret_ty);
        }

        Err(CompileError::UndefinedSymbol { name })
    }

    fn compile_motion(
        &mut self,
        transition: &Expr,
        from: &Expr,
        to: &Expr,
        mode: u8,
        kind: ExprTy,
    ) -> Result<ExprTy, CompileError> {
        self.compile_motion_endpoints(from, to)?;
        if self.compile_expr_as_val(transition)? != ExprTy::Transition {
            return Err(super::const_eval::invalid_transition());
        }
        self.emit(Inst::new(Op::MotionFromTransition, mode, 0));
        Ok(kind)
    }

    fn compile_motion_endpoints(&mut self, from: &Expr, to: &Expr) -> Result<(), CompileError> {
        for endpoint in [from, to] {
            let ty = self.compile_expr_as_val(endpoint)?;
            if self.coerce_top_to(ty, ExprTy::Fixed) != ExprTy::Fixed {
                return Err(CompileError::TypeMismatch {
                    detail: "motion endpoints require Fixed values".into(),
                });
            }
        }
        Ok(())
    }

    fn resolve_local_model_receiver(&self, expr: &Expr) -> Option<(String, bool)> {
        match expr {
            Expr::Path(p) => {
                let recv = path_to_string(&p.path);
                if recv == "self" {
                    self.self_model.as_ref().map(|(m, _)| (m.clone(), true))
                } else {
                    self.compose_env
                        .as_ref()
                        .and_then(|e| match e.model_params.get(&recv) {
                            Some(ModelBinding::Local(m)) => Some((m.clone(), false)),
                            _ => None,
                        })
                }
            }
            Expr::MethodCall(mc) if mc.args.is_empty() => {
                let (parent_name, is_self) = self.resolve_local_model_receiver(&mc.receiver)?;
                let child = self
                    .lowerer
                    .models
                    .get(&parent_name)?
                    .owned_children
                    .get(&ident_name(&mc.method))?
                    .clone();
                Some((child, is_self))
            }
            Expr::Field(f) => {
                let syn::Member::Named(ident) = &f.member else {
                    return None;
                };
                let (parent_name, is_self) = self.resolve_local_model_receiver(&f.base)?;
                let child = self
                    .lowerer
                    .models
                    .get(&parent_name)?
                    .owned_children
                    .get(&ident_name(ident))?
                    .clone();
                Some((child, is_self))
            }
            _ => None,
        }
    }

    pub(super) fn compile_method_call(
        &mut self,
        mc: &ExprMethodCall,
    ) -> Result<ExprTy, CompileError> {
        if self.compile_setup_registration(mc)? {
            return Ok(ExprTy::Unit);
        }
        if let Some(ty) = self.compile_ecs_method(mc)? {
            return Ok(ty);
        }
        let mname = ident_name(&mc.method);
        if mname == "get"
            && mc.args.is_empty()
            && let Expr::Path(path) = mc.receiver.as_ref()
            && let name = path_to_string(&path.path)
            && self.is_prop_param(&name)
        {
            return self.load_prop_param(&name);
        }
        if mname == "get"
            && mc.args.is_empty()
            && let Some(binding) = self.niche_prop(&mc.receiver)
        {
            return self.compile_niche_source(&binding);
        }
        if mname == "get"
            && mc.args.is_empty()
            && let Expr::Path(path) = mc.receiver.as_ref()
            && let Some((index, ty)) = self.compose_env.as_ref().and_then(|env| {
                env.animated_params
                    .get(&path_to_string(&path.path))
                    .copied()
            })
        {
            self.emit(Inst::new(Op::ReadAnimatedSignal, index, 0));
            return Ok(ty);
        }

        // 1. Model method call (`state.inc()`, `state.add(5)`, `self.helper()`, `state.launcher().deck().advance(dt)`)
        if let Some((model_name, is_self_chain)) = self.resolve_local_model_receiver(&mc.receiver) {
            if let Some(&(fn_idx, method_mut_self, ret_ty)) = self
                .lowerer
                .models
                .get(&model_name)
                .and_then(|m| m.methods.get(&mname))
            {
                if is_self_chain && method_mut_self && !self.mut_self {
                    return Err(CompileError::Unsupported {
                        detail: format!(
                            "cannot call `&mut self` method `{model_name}::{mname}` from a `&self` method"
                        ),
                    });
                }
                self.compile_call_args(fn_idx, mc.args.iter())?;
                self.emit(Inst::new(Op::Call, mc.args.len() as u8, fn_idx));
                if ret_ty == ExprTy::Unit {
                    self.emit(Inst::op(Op::Pop));
                }
                return Ok(ret_ty);
            }
            if mc.args.is_empty()
                && let Some(meta) = self.lowerer.models.get(&model_name)
                && let Some(&(fidx, fty)) = meta.fields.get(&mname)
            {
                let slot_idx = meta.slot_index;
                let revision = meta.revisions.contains(&mname);
                let op = if is_self_chain && self.mut_self {
                    Op::ModelLoadFieldUntracked
                } else {
                    Op::ModelLoadField
                };
                self.emit(Inst::new(op, slot_idx, fidx));
                if revision {
                    // Role code holds the `u64` as its low 32 bits.
                    use mirvm::num::NumKind;
                    self.emit(Inst::new(op, slot_idx, fidx + 1));
                    let cast = ((NumKind::U64 as u8) << 4) | NumKind::U32 as u8;
                    self.emit(Inst::new(Op::Cast, cast, 0));
                }
                return Ok(fty);
            }
        }
        if let Expr::Path(p) = mc.receiver.as_ref() {
            let recv = path_to_string(&p.path);
            // Host model method call (encodes `(imp_idx: 5b) | (argc: 3b << 5)` in `aux`)
            if let Some(ModelBinding::Host(_, imp_idx)) = self
                .compose_env
                .as_ref()
                .and_then(|e| e.model_params.get(&recv))
                .cloned()
            {
                if imp_idx >= 32 {
                    return Err(CompileError::Unsupported {
                        detail: "module exceeds 32 host model imports".into(),
                    });
                }
                if mc.args.len() > 7 {
                    return Err(CompileError::Unsupported {
                        detail: "host model method supports at most 7 arguments".into(),
                    });
                }
                for a in &mc.args {
                    self.compile_expr_as_val(a)?;
                }
                self.lowerer.capabilities =
                    self.lowerer.capabilities.union(CapabilityMask::HOST_WRITE);
                let slot = host_field_slot_hint(&mname);
                let aux = (imp_idx as u8) | ((mc.args.len() as u8) << 5);
                self.emit(Inst::new(Op::HostModelCallMethod, aux, slot));
                return Ok(ExprTy::Unknown);
            }
        }

        if mname == "text"
            && mc.args.is_empty()
            && let Expr::Path(p) = mc.receiver.as_ref()
            && self.event_param.as_deref() == Some(path_to_string(&p.path).as_str())
        {
            return Err(CompileError::Unsupported {
                detail: "this event carries no text; read the shared `TextDocument`".into(),
            });
        }

        // `Pinch::scale_delta` is a `Fixed64` natively.
        if mname == "to_fixed"
            && mc.args.is_empty()
            && self.named_event == Some(mirui_schema::event::EventId::Pinch)
            && let Expr::Field(field) = mc.receiver.as_ref()
            && let Expr::Path(base) = field.base.as_ref()
            && self.event_param.as_deref() == Some(path_to_string(&base.path).as_str())
            && matches!(&field.member, syn::Member::Named(name) if name == "scale_delta")
        {
            self.emit(Inst::new(Op::LoadEventField, 2, 0));
            return Ok(ExprTy::Fixed);
        }

        // 1c. In-place String field mutations on `self.<field>.clear()` / `self.<field>.push_str(s)`
        if matches!(mname.as_str(), "clear" | "push_str")
            && let Expr::Field(f) = mc.receiver.as_ref()
            && let Expr::Path(p) = f.base.as_ref()
            && path_to_string(&p.path) == "self"
            && let syn::Member::Named(field_ident) = &f.member
            && let Some((ref model_name, slot_idx)) = self.self_model.clone()
            && let Some(&(fidx, ExprTy::Str)) = self
                .lowerer
                .models
                .get(model_name)
                .and_then(|m| m.fields.get(&ident_name(field_ident)))
        {
            if !self.mut_self {
                return Err(CompileError::Unsupported {
                    detail: format!("cannot mutate `self.{}` in a `&self` method", field_ident),
                });
            }
            // Ensure the model field holds a live StringSlot (upgrade ConstStr on first mutation)
            self.emit(Inst::new(Op::ModelLoadFieldUntracked, slot_idx, fidx));
            if mname == "clear" && mc.args.is_empty() {
                let sidx = self.lowerer.builder.add_str("");
                let c = self.lowerer.builder.add_const(Val::const_str(sidx));
                self.emit(Inst::op(Op::Pop));
                self.emit(Inst::new(Op::PushConst, 0, c));
                self.emit(Inst::new(Op::ModelStoreField, slot_idx, fidx));
                return Ok(ExprTy::Unit);
            }
            if mname == "push_str" && mc.args.len() == 1 {
                // Format `format_args!("{}{}", self.field, suffix)` into scratch, then store in-place
                // into the model's pooled StringSlot (reuses slot capacity with 0 steady-state allocs!).
                self.compile_expr(&mc.args[0])?;
                let fmt_idx = self.lowerer.builder.add_format_spec(vec![
                    FormatPart::arg_padded(0, 0),
                    FormatPart::arg_padded(1, 0),
                ]);
                self.emit(Inst::new(Op::FormatToScratch, 2, fmt_idx));
                self.emit(Inst::new(Op::ModelStoreField, slot_idx, fidx));
                return Ok(ExprTy::Unit);
            }
        }

        // 2. Signal, Option, Result, String, construction-event, and builtin scalar methods
        let rty = self.compile_expr(&mc.receiver)?;
        if rty == ExprTy::Transition && mname == "motion" && mc.args.len() == 2 {
            self.compile_motion_endpoints(&mc.args[0], &mc.args[1])?;
            self.emit(Inst::op(Op::MotionFromTransition));
            return Ok(ExprTy::Motion);
        }
        if rty == ExprTy::Document {
            return self.compile_document_method(mc);
        }
        match mname.as_str() {
            "compose"
                if matches!(rty, ExprTy::Transform | ExprTy::Transform3D) && mc.args.len() == 1 =>
            {
                if self.compile_expr(&mc.args[0])? != rty {
                    return Err(super::const_eval::invalid_transform());
                }
                self.emit(Inst::op(if rty == ExprTy::Transform {
                    Op::ComposeTransform
                } else {
                    Op::ComposeTransform3D
                }));
                Ok(rty)
            }
            "clone" if matches!(rty, ExprTy::Signal(_)) && mc.args.is_empty() => Ok(rty),
            "get" | "get_untracked" if mc.args.is_empty() && matches!(rty, ExprTy::Signal(_)) => {
                let ExprTy::Signal(elem) = rty else {
                    unreachable!("guarded by the match arm");
                };
                let untracked = u8::from(mname == "get_untracked");
                self.emit(Inst::new(Op::SignalGet, untracked, 0));
                Ok(elem.ty())
            }
            "set" if matches!(rty, ExprTy::Signal(_)) && mc.args.len() == 1 => {
                self.compile_expr_as_val(&mc.args[0])?;
                // `Signal::set` notifies when the value is unchanged.
                self.emit(Inst::new(Op::SignalSet, 1, 0));
                Ok(ExprTy::Unit)
            }
            "update" if mc.args.len() == 1 && matches!(rty, ExprTy::Signal(_)) => {
                let ExprTy::Signal(elem) = rty else {
                    unreachable!("guarded by the match arm");
                };
                self.compile_signal_update(elem, &mc.args[0])
            }
            "is_none" if mc.args.is_empty() => {
                self.emit(Inst::op(Op::IsNone));
                Ok(ExprTy::Bool)
            }
            "is_some" if mc.args.is_empty() => {
                self.emit(Inst::op(Op::IsSome));
                Ok(ExprTy::Bool)
            }
            "is_ok" if mc.args.is_empty() => {
                self.emit(Inst::op(Op::IsOk));
                Ok(ExprTy::Bool)
            }
            "is_err" if mc.args.is_empty() => {
                self.emit(Inst::op(Op::IsErr));
                Ok(ExprTy::Bool)
            }
            "unwrap_or" if mc.args.len() == 1 => {
                self.emit(Inst::op(Op::Dup));
                if rty == ExprTy::Result {
                    self.emit(Inst::op(Op::IsErr));
                } else {
                    self.emit(Inst::op(Op::IsNone));
                }
                let jmp_keep = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
                self.emit(Inst::op(Op::Pop));
                let def_ty = self.compile_expr_as_val(&mc.args[0])?;
                let keep_pc = self.code.len();
                self.patch_jump(jmp_keep, keep_pc);
                Ok(def_ty)
            }
            "into"
                if matches!(rty, ExprTy::Motion | ExprTy::Tween | ExprTy::Spring)
                    && mc.args.is_empty() =>
            {
                Ok(ExprTy::Motion)
            }
            "looping" | "ping_pong" | "repeat"
                if mc.args.is_empty()
                    && rty
                        == if mname == "repeat" {
                            ExprTy::Spring
                        } else {
                            ExprTy::Tween
                        } =>
            {
                let mode = match mname.as_str() {
                    "ping_pong" => PlayMode::PingPong,
                    "looping" => PlayMode::Loop,
                    // `repeat` is the spring form and uses the first operand.
                    _ => PlayMode::Once,
                }
                .operand();
                self.emit(Inst::new(Op::MotionSetMode, mode, 0));
                Ok(rty)
            }
            "as_str" if rty == ExprTy::Str && mc.args.is_empty() => Ok(ExprTy::Str),
            "to_string" | "to_owned" | "into_owned" | "clone" | "into"
                if rty == ExprTy::Str && mc.args.is_empty() =>
            {
                Ok(ExprTy::Str)
            }
            "len" if rty == ExprTy::Str && mc.args.is_empty() => {
                self.emit(Inst::op(Op::StrLen));
                Ok(ExprTy::U32)
            }
            "is_empty" if rty == ExprTy::Str && mc.args.is_empty() => {
                self.emit(Inst::op(Op::StrLen));
                let zero = self.lowerer.builder.add_const(Val::u32(0));
                self.emit(Inst::new(Op::PushConst, 0, zero));
                self.emit(Inst::op(Op::Eq));
                Ok(ExprTy::Bool)
            }
            "clear" if rty == ExprTy::Str && mc.args.is_empty() => {
                self.emit(Inst::op(Op::StrClear));
                Ok(ExprTy::Unit)
            }
            "push_str" if rty == ExprTy::Str && mc.args.len() == 1 => {
                self.compile_expr(&mc.args[0])?;
                self.emit(Inst::op(Op::StrPush));
                Ok(ExprTy::Unit)
            }
            "index" if mc.args.is_empty() && rty == ExprTy::CellItem => Ok(ExprTy::U32),
            "route" if mc.args.is_empty() && rty == ExprTy::PageEvent => Ok(ExprTy::U32),
            "to_int" if mc.args.is_empty() => {
                if rty == ExprTy::Fixed {
                    self.emit(Inst::op(Op::FixedToInt));
                } else if rty == ExprTy::U32 {
                    self.emit(Inst::op(Op::U32ToI32));
                }
                Ok(ExprTy::I32)
            }
            "floor" if rty == ExprTy::Fixed && mc.args.is_empty() => {
                self.emit(Inst::new(Op::FixedMath, 2, 0));
                Ok(ExprTy::Fixed)
            }
            "ceil" if rty == ExprTy::Fixed && mc.args.is_empty() => {
                self.emit(Inst::new(Op::FixedMath, 3, 0));
                Ok(ExprTy::Fixed)
            }
            "round" if rty == ExprTy::Fixed && mc.args.is_empty() => {
                self.emit(Inst::new(Op::FixedMath, 4, 0));
                Ok(ExprTy::Fixed)
            }
            "sqrt" if rty == ExprTy::Fixed && mc.args.is_empty() => {
                self.emit(Inst::new(Op::FixedMath, 5, 0));
                Ok(ExprTy::Fixed)
            }
            "abs" if rty == ExprTy::Fixed && mc.args.is_empty() => {
                self.emit(Inst::new(Op::FixedMath, 6, 0));
                Ok(ExprTy::Fixed)
            }
            // Fractions are `Fixed` in a module; the host converts at the property.
            "to_f32" if rty == ExprTy::Fixed && mc.args.is_empty() => Ok(ExprTy::Fixed),
            "to_bits" if rty == ExprTy::Fixed && mc.args.is_empty() => {
                self.emit(Inst::new(Op::FixedMath, 8, 0));
                Ok(ExprTy::I32)
            }
            "wrapping_add" if mc.args.len() == 1 => {
                let aty = self.compile_expr(&mc.args[0])?;
                self.coerce_top_to(aty, rty);
                self.emit(Inst::op(Op::Add));
                Ok(rty)
            }
            "saturating_add" if mc.args.len() == 1 => {
                let aty = self.compile_expr(&mc.args[0])?;
                self.coerce_top_to(aty, rty);
                self.emit(Inst::op(Op::SaturatingAdd));
                Ok(rty)
            }
            "wrapping_sub" if mc.args.len() == 1 => {
                let aty = self.compile_expr(&mc.args[0])?;
                self.coerce_top_to(aty, rty);
                self.emit(Inst::op(Op::Sub));
                Ok(rty)
            }
            "saturating_sub" if mc.args.len() == 1 => {
                let aty = self.compile_expr(&mc.args[0])?;
                self.coerce_top_to(aty, rty);
                self.emit(Inst::op(Op::SaturatingSub));
                Ok(rty)
            }
            "min" if mc.args.len() == 1 => {
                let tmp_a = self.alloc_local(format!("__min_a_{}", self.next_local), rty)?;
                let tmp_b = self.alloc_local(format!("__min_b_{}", self.next_local), rty)?;
                self.emit(Inst::new(Op::StoreLocal, tmp_a, 0));
                let aty = self.compile_expr(&mc.args[0])?;
                self.coerce_top_to(aty, rty);
                self.emit(Inst::new(Op::StoreLocal, tmp_b, 0));
                self.emit(Inst::new(Op::LoadLocal, tmp_a, 0));
                self.emit(Inst::new(Op::LoadLocal, tmp_b, 0));
                self.emit(Inst::op(Op::Lt));
                let j_else = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
                self.emit(Inst::new(Op::LoadLocal, tmp_a, 0));
                let j_end = self.emit(Inst::new(Op::Jump, 0, 0));
                let else_pc = self.code.len();
                self.patch_jump(j_else, else_pc);
                self.emit(Inst::new(Op::LoadLocal, tmp_b, 0));
                let end_pc = self.code.len();
                self.patch_jump(j_end, end_pc);
                Ok(rty)
            }
            "max" if mc.args.len() == 1 => {
                let tmp_a = self.alloc_local(format!("__max_a_{}", self.next_local), rty)?;
                let tmp_b = self.alloc_local(format!("__max_b_{}", self.next_local), rty)?;
                self.emit(Inst::new(Op::StoreLocal, tmp_a, 0));
                let aty = self.compile_expr(&mc.args[0])?;
                self.coerce_top_to(aty, rty);
                self.emit(Inst::new(Op::StoreLocal, tmp_b, 0));
                self.emit(Inst::new(Op::LoadLocal, tmp_a, 0));
                self.emit(Inst::new(Op::LoadLocal, tmp_b, 0));
                self.emit(Inst::op(Op::Gt));
                let j_else = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
                self.emit(Inst::new(Op::LoadLocal, tmp_a, 0));
                let j_end = self.emit(Inst::new(Op::Jump, 0, 0));
                let else_pc = self.code.len();
                self.patch_jump(j_else, else_pc);
                self.emit(Inst::new(Op::LoadLocal, tmp_b, 0));
                let end_pc = self.code.len();
                self.patch_jump(j_end, end_pc);
                Ok(rty)
            }
            "clamp" if mc.args.len() == 2 => {
                let v = self.alloc_local(format!("__cl_v_{}", self.next_local), rty)?;
                let lo = self.alloc_local(format!("__cl_lo_{}", self.next_local), rty)?;
                let hi = self.alloc_local(format!("__cl_hi_{}", self.next_local), rty)?;
                self.emit(Inst::new(Op::StoreLocal, v, 0));
                let lo_ty = self.compile_expr(&mc.args[0])?;
                self.coerce_top_to(lo_ty, rty);
                self.emit(Inst::new(Op::StoreLocal, lo, 0));
                let hi_ty = self.compile_expr(&mc.args[1])?;
                self.coerce_top_to(hi_ty, rty);
                self.emit(Inst::new(Op::StoreLocal, hi, 0));
                // if v < lo { lo } else if v > hi { hi } else { v }
                self.emit(Inst::new(Op::LoadLocal, v, 0));
                self.emit(Inst::new(Op::LoadLocal, lo, 0));
                self.emit(Inst::op(Op::Lt));
                let j1 = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
                self.emit(Inst::new(Op::LoadLocal, lo, 0));
                let j_end1 = self.emit(Inst::new(Op::Jump, 0, 0));
                let p1 = self.code.len();
                self.patch_jump(j1, p1);
                self.emit(Inst::new(Op::LoadLocal, v, 0));
                self.emit(Inst::new(Op::LoadLocal, hi, 0));
                self.emit(Inst::op(Op::Gt));
                let j2 = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
                self.emit(Inst::new(Op::LoadLocal, hi, 0));
                let j_end2 = self.emit(Inst::new(Op::Jump, 0, 0));
                let p2 = self.code.len();
                self.patch_jump(j2, p2);
                self.emit(Inst::new(Op::LoadLocal, v, 0));
                let end = self.code.len();
                self.patch_jump(j_end1, end);
                self.patch_jump(j_end2, end);
                Ok(rty)
            }
            "abs" if mc.args.is_empty() => {
                if rty == ExprTy::U32 {
                    return Ok(ExprTy::U32);
                }
                let v = self.alloc_local(format!("__abs_{}", self.next_local), rty)?;
                self.emit(Inst::new(Op::StoreLocal, v, 0));
                self.emit(Inst::new(Op::LoadLocal, v, 0));
                if rty == ExprTy::Fixed {
                    let z = self.lowerer.builder.add_const(Val::fixed(Fixed::ZERO));
                    self.emit(Inst::new(Op::PushConst, 0, z));
                } else {
                    self.emit(Inst::new(Op::PushSmallI32, 0, 0));
                }
                self.emit(Inst::op(Op::Lt));
                let j_pos = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
                self.emit(Inst::new(Op::LoadLocal, v, 0));
                self.emit(Inst::op(Op::Neg));
                let j_end = self.emit(Inst::new(Op::Jump, 0, 0));
                let p_pos = self.code.len();
                self.patch_jump(j_pos, p_pos);
                self.emit(Inst::new(Op::LoadLocal, v, 0));
                let end = self.code.len();
                self.patch_jump(j_end, end);
                Ok(rty)
            }
            _ => Err(CompileError::Unsupported {
                detail: format!("unsupported method call `.{mname}(...)`"),
            }),
        }
    }

    pub(super) fn compile_if(&mut self, expr_if: &ExprIf) -> Result<ExprTy, CompileError> {
        let saved_locals = self.locals.clone();
        let saved_ecs = self.ecs.clone();
        let jmp_else = if let Expr::Let(expr_let) = expr_if.cond.as_ref()
            && let Some(jumps) = self.compile_query_condition(&expr_let.pat, &expr_let.expr)?
        {
            jumps
        } else if let Expr::Let(expr_let) = expr_if.cond.as_ref() {
            let scrut_ty = self.compile_expr_as_val(&expr_let.expr)?;
            let scrut_slot = self.alloc_local(format!("__iflet_{}", self.next_local), scrut_ty)?;
            self.emit(Inst::new(Op::StoreLocal, scrut_slot, 0));
            let mut fail_jumps = Vec::new();
            self.emit_pat_check(scrut_slot, scrut_ty, &expr_let.pat, &mut fail_jumps)?;
            fail_jumps
        } else {
            self.compile_expr(&expr_if.cond)?;
            vec![self.emit(Inst::new(Op::JumpIfFalse, 0, 0))]
        };
        let then_res = self.compile_block_value(&expr_if.then_branch);
        self.locals = saved_locals.clone();
        self.ecs = saved_ecs;
        let then_ty = then_res?;
        if let Some((_, else_expr)) = &expr_if.else_branch {
            let jmp_end = self.emit(Inst::new(Op::Jump, 0, 0));
            let else_pc = self.code.len();
            for j in jmp_else {
                self.patch_jump(j, else_pc);
            }
            let else_res = self.compile_expr(else_expr);
            self.locals = saved_locals;
            let else_ty = else_res?;
            let out_ty = if then_ty != ExprTy::Unit {
                if then_ty == ExprTy::U32 && else_ty == ExprTy::I32 {
                    self.emit(Inst::op(Op::I32ToU32));
                }
                then_ty
            } else {
                else_ty
            };
            let end_pc = self.code.len();
            self.patch_jump(jmp_end, end_pc);
            Ok(out_ty)
        } else {
            let end_pc = self.code.len();
            for j in jmp_else {
                self.patch_jump(j, end_pc);
            }
            Ok(ExprTy::Unit)
        }
    }

    pub(super) fn compile_match(&mut self, expr_match: &ExprMatch) -> Result<ExprTy, CompileError> {
        let saved_locals = self.locals.clone();
        let scrut_ty = self.compile_expr_as_val(&expr_match.expr)?;
        let scrut_slot = self.alloc_local(format!("__match_{}", self.next_local), scrut_ty)?;
        self.emit(Inst::new(Op::StoreLocal, scrut_slot, 0));

        let mut end_jumps = Vec::new();
        let mut result_ty = ExprTy::Unit;
        let mut ended_with_wildcard = false;

        for arm in &expr_match.arms {
            let arm_saved = self.locals.clone();
            let mut fail_jumps = Vec::new();
            let mut is_wildcard =
                self.emit_pat_check(scrut_slot, scrut_ty, &arm.pat, &mut fail_jumps)?;
            if let Some((_, guard_expr)) = &arm.guard {
                self.compile_expr(guard_expr)?;
                fail_jumps.push(self.emit(Inst::new(Op::JumpIfFalse, 0, 0)));
                is_wildcard = false;
            }
            let body_res = self.compile_expr(&arm.body);
            self.locals = arm_saved;
            let body_ty = body_res?;
            if body_ty != ExprTy::Unit {
                if result_ty == ExprTy::U32 && body_ty == ExprTy::I32 {
                    self.emit(Inst::op(Op::I32ToU32));
                } else if result_ty == ExprTy::Unit {
                    result_ty = body_ty;
                }
            }
            end_jumps.push(self.emit(Inst::new(Op::Jump, 0, 0)));
            let next_arm_pc = self.code.len();
            for j in fail_jumps {
                self.patch_jump(j, next_arm_pc);
            }
            if is_wildcard {
                ended_with_wildcard = true;
                break;
            }
        }
        // Keep stack depth uniform on the fallthrough path when exhaustive enum matches
        // have no explicit wildcard arm (e.g. `match mode { Mode::A => 1, Mode::B => 2 }`).
        if !ended_with_wildcard && result_ty != ExprTy::Unit {
            self.emit(Inst::op(Op::PushUnit));
        }
        let end_pc = self.code.len();
        for j in end_jumps {
            self.patch_jump(j, end_pc);
        }
        self.locals = saved_locals;
        Ok(result_ty)
    }

    pub(super) fn emit_pat_check(
        &mut self,
        scrut_slot: u8,
        scrut_ty: ExprTy,
        pat: &Pat,
        fail_jumps: &mut Vec<usize>,
    ) -> Result<bool, CompileError> {
        let empty = BTreeMap::new();
        self.emit_pat_check_with_shared(scrut_slot, scrut_ty, pat, fail_jumps, &empty)
    }

    fn collect_pat_bindings(
        &self,
        pat: &Pat,
        scrut_ty: ExprTy,
        out: &mut BTreeMap<String, ExprTy>,
    ) -> Result<(), CompileError> {
        match pat {
            Pat::Wild(_) | Pat::Lit(_) | Pat::Path(_) => Ok(()),
            Pat::Ident(pi) if pi.subpat.is_none() => {
                let synth_path = ExprPath {
                    attrs: vec![],
                    qself: None,
                    path: pi.ident.clone().into(),
                };
                if self.lowerer.eval_const_path(&synth_path).is_err() {
                    out.insert(pi.ident.to_string(), scrut_ty);
                }
                Ok(())
            }
            Pat::TupleStruct(pts) if pts.elems.len() == 1 => {
                let pstr = path_to_string(&pts.path);
                let inner_ty = if let Some((ty_name, var_name)) = pstr.rsplit_once("::")
                    && let Some((_, payload_ty)) = self
                        .lowerer
                        .enums
                        .get(ty_name)
                        .and_then(|m| m.variants.get(var_name).copied())
                {
                    payload_ty.unwrap_or(ExprTy::Unknown)
                } else {
                    ExprTy::Unknown
                };
                self.collect_pat_bindings(&pts.elems[0], inner_ty, out)
            }
            Pat::Or(por) => {
                if let Some(first) = por.cases.first() {
                    self.collect_pat_bindings(first, scrut_ty, out)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn bind_pat_local(
        &mut self,
        name: String,
        ty: ExprTy,
        shared_slots: &BTreeMap<String, (u8, ExprTy)>,
    ) -> Result<u8, CompileError> {
        if let Some(&(slot, shared_ty)) = shared_slots.get(&name) {
            self.locals.insert(name, (slot, shared_ty));
            Ok(slot)
        } else {
            self.alloc_local(name, ty)
        }
    }

    fn emit_pat_check_with_shared(
        &mut self,
        scrut_slot: u8,
        scrut_ty: ExprTy,
        pat: &Pat,
        fail_jumps: &mut Vec<usize>,
        shared_slots: &BTreeMap<String, (u8, ExprTy)>,
    ) -> Result<bool, CompileError> {
        match pat {
            Pat::Wild(_) => Ok(true),
            Pat::Ident(pi) if pi.subpat.is_none() => {
                // Check if it's an enum unit variant or const first; otherwise bind local!
                let name = pi.ident.to_string();
                let synth_path = ExprPath {
                    attrs: vec![],
                    qself: None,
                    path: pi.ident.clone().into(),
                };
                if let Ok(c) = self.lowerer.eval_const_path(&synth_path) {
                    self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                    let cty = self.emit_const_value(&c)?;
                    self.coerce_top_to(cty, scrut_ty);
                    self.emit(Inst::op(Op::Eq));
                    fail_jumps.push(self.emit(Inst::new(Op::JumpIfFalse, 0, 0)));
                    Ok(false)
                } else {
                    let slot = self.bind_pat_local(name, scrut_ty, shared_slots)?;
                    self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                    self.emit(Inst::new(Op::StoreLocal, slot, 0));
                    Ok(true)
                }
            }
            Pat::Lit(pl) => {
                self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                let lit_ty = self.compile_lit(pl)?;
                if scrut_ty == ExprTy::U32 && lit_ty == ExprTy::I32 {
                    self.emit(Inst::op(Op::I32ToU32));
                } else if scrut_ty == ExprTy::I32 && lit_ty == ExprTy::U32 {
                    self.emit(Inst::op(Op::U32ToI32));
                }
                let eq_op = if lit_ty == ExprTy::Str || scrut_ty == ExprTy::Str {
                    Op::StrEq
                } else {
                    Op::Eq
                };
                self.emit(Inst::op(eq_op));
                fail_jumps.push(self.emit(Inst::new(Op::JumpIfFalse, 0, 0)));
                Ok(false)
            }
            Pat::Path(pp) => {
                let pstr = path_to_string(&pp.path);
                if pstr == "None" || pstr == "Option::None" || pstr.ends_with("::Option::None") {
                    self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                    self.emit(Inst::op(Op::IsNone));
                    fail_jumps.push(self.emit(Inst::new(Op::JumpIfFalse, 0, 0)));
                    return Ok(false);
                }
                if let Some((ty_name, var_name)) = pstr.rsplit_once("::")
                    && let Some(meta) = self.lowerer.enums.get(ty_name)
                    && let Some(&(disc, None)) = meta.variants.get(var_name)
                {
                    self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                    self.emit(Inst::op(Op::EnumDiscriminant));
                    let c = self.lowerer.builder.add_const(Val::u32(disc));
                    self.emit(Inst::new(Op::PushConst, 0, c));
                    self.emit(Inst::op(Op::Eq));
                    fail_jumps.push(self.emit(Inst::new(Op::JumpIfFalse, 0, 0)));
                    return Ok(false);
                }
                let c = self.lowerer.eval_const_path(pp)?;
                self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                let cty = self.emit_const_value(&c)?;
                self.coerce_top_to(cty, scrut_ty);
                self.emit(Inst::op(Op::Eq));
                fail_jumps.push(self.emit(Inst::new(Op::JumpIfFalse, 0, 0)));
                Ok(false)
            }
            Pat::TupleStruct(pts) => {
                let pstr = path_to_string(&pts.path);
                if (pstr == "Some" || pstr == "Option::Some" || pstr.ends_with("::Option::Some"))
                    && pts.elems.len() == 1
                {
                    self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                    self.emit(Inst::op(Op::IsSome));
                    fail_jumps.push(self.emit(Inst::new(Op::JumpIfFalse, 0, 0)));
                    match &pts.elems[0] {
                        Pat::Wild(_) => Ok(false),
                        Pat::Ident(pi) => {
                            let slot = self.bind_pat_local(
                                pi.ident.to_string(),
                                ExprTy::Unknown,
                                shared_slots,
                            )?;
                            self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                            self.emit(Inst::new(Op::StoreLocal, slot, 0));
                            Ok(false)
                        }
                        other => self.emit_pat_check_with_shared(
                            scrut_slot,
                            ExprTy::Unknown,
                            other,
                            fail_jumps,
                            shared_slots,
                        ),
                    }
                } else if (pstr == "Ok" || pstr == "Result::Ok" || pstr.ends_with("::Result::Ok"))
                    && pts.elems.len() == 1
                {
                    self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                    self.emit(Inst::op(Op::IsOk));
                    fail_jumps.push(self.emit(Inst::new(Op::JumpIfFalse, 0, 0)));
                    match &pts.elems[0] {
                        Pat::Wild(_) => Ok(false),
                        Pat::Ident(pi) => {
                            let slot = self.bind_pat_local(
                                pi.ident.to_string(),
                                ExprTy::Unknown,
                                shared_slots,
                            )?;
                            self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                            self.emit(Inst::new(Op::StoreLocal, slot, 0));
                            Ok(false)
                        }
                        other => self.emit_pat_check_with_shared(
                            scrut_slot,
                            ExprTy::Unknown,
                            other,
                            fail_jumps,
                            shared_slots,
                        ),
                    }
                } else if (pstr == "Err"
                    || pstr == "Result::Err"
                    || pstr.ends_with("::Result::Err"))
                    && pts.elems.len() == 1
                {
                    self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                    self.emit(Inst::op(Op::IsErr));
                    fail_jumps.push(self.emit(Inst::new(Op::JumpIfFalse, 0, 0)));
                    let unwrapped_slot = self
                        .alloc_local(format!("__err_val_{}", self.next_local), ExprTy::Unknown)?;
                    self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                    self.emit(Inst::op(Op::UnwrapErr));
                    self.emit(Inst::new(Op::StoreLocal, unwrapped_slot, 0));
                    match &pts.elems[0] {
                        Pat::Wild(_) => Ok(false),
                        Pat::Ident(pi) => {
                            let slot = self.bind_pat_local(
                                pi.ident.to_string(),
                                ExprTy::Unknown,
                                shared_slots,
                            )?;
                            self.emit(Inst::new(Op::LoadLocal, unwrapped_slot, 0));
                            self.emit(Inst::new(Op::StoreLocal, slot, 0));
                            Ok(false)
                        }
                        other => self.emit_pat_check_with_shared(
                            unwrapped_slot,
                            ExprTy::Unknown,
                            other,
                            fail_jumps,
                            shared_slots,
                        ),
                    }
                } else if pts.elems.len() == 1
                    && let Some((ty_name, var_name)) = pstr.rsplit_once("::")
                    && let Some((disc, payload_ty)) = self
                        .lowerer
                        .enums
                        .get(ty_name)
                        .and_then(|m| m.variants.get(var_name).copied())
                {
                    let inner_ty = payload_ty.unwrap_or(ExprTy::Unknown);
                    self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                    self.emit(Inst::op(Op::EnumDiscriminant));
                    let c = self.lowerer.builder.add_const(Val::u32(disc));
                    self.emit(Inst::new(Op::PushConst, 0, c));
                    self.emit(Inst::op(Op::Eq));
                    fail_jumps.push(self.emit(Inst::new(Op::JumpIfFalse, 0, 0)));
                    match &pts.elems[0] {
                        Pat::Wild(_) => Ok(false),
                        Pat::Ident(pi) => {
                            let slot =
                                self.bind_pat_local(pi.ident.to_string(), inner_ty, shared_slots)?;
                            self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                            self.emit(Inst::op(Op::EnumUnwrapPayload));
                            self.emit(Inst::new(Op::StoreLocal, slot, 0));
                            Ok(false)
                        }
                        other => {
                            let unwrapped_slot = self
                                .alloc_local(format!("__enum_val_{}", self.next_local), inner_ty)?;
                            self.emit(Inst::new(Op::LoadLocal, scrut_slot, 0));
                            self.emit(Inst::op(Op::EnumUnwrapPayload));
                            self.emit(Inst::new(Op::StoreLocal, unwrapped_slot, 0));
                            self.emit_pat_check_with_shared(
                                unwrapped_slot,
                                inner_ty,
                                other,
                                fail_jumps,
                                shared_slots,
                            )
                        }
                    }
                } else {
                    Err(CompileError::Unsupported {
                        detail: format!(
                            "unsupported tuple-struct match pattern `{}`",
                            quote::quote!(#pts)
                        ),
                    })
                }
            }
            Pat::Or(por) => {
                // Collect and validate that every branch in the or-pattern binds the exact same
                // variable names, then pre-allocate ONE shared slot per variable so every branch
                // writes to the same local slot read by the match arm body.
                let mut merged_shared = shared_slots.clone();
                let mut first_bindings: Option<BTreeMap<String, ExprTy>> = None;
                for case in &por.cases {
                    let mut case_bindings = BTreeMap::new();
                    self.collect_pat_bindings(case, scrut_ty, &mut case_bindings)?;
                    if let Some(ref expected) = first_bindings {
                        let same_keys = expected.len() == case_bindings.len()
                            && expected.keys().all(|k| case_bindings.contains_key(k));
                        if !same_keys {
                            return Err(CompileError::Unsupported {
                                detail: "or-pattern branches must bind the exact same variables"
                                    .into(),
                            });
                        }
                    } else {
                        first_bindings = Some(case_bindings);
                    }
                }
                if let Some(bindings) = first_bindings {
                    for (name, ty) in bindings {
                        if let std::collections::btree_map::Entry::Vacant(e) =
                            merged_shared.entry(name)
                        {
                            let slot = self.alloc_local(e.key().clone(), ty)?;
                            e.insert((slot, ty));
                        }
                    }
                }

                let mut match_jumps = Vec::new();
                for case in &por.cases {
                    let mut sub_fails = Vec::new();
                    self.emit_pat_check_with_shared(
                        scrut_slot,
                        scrut_ty,
                        case,
                        &mut sub_fails,
                        &merged_shared,
                    )?;
                    match_jumps.push(self.emit(Inst::new(Op::Jump, 0, 0)));
                    let next = self.code.len();
                    for j in sub_fails {
                        self.patch_jump(j, next);
                    }
                }
                fail_jumps.push(self.emit(Inst::new(Op::Jump, 0, 0)));
                let body_pc = self.code.len();
                for j in match_jumps {
                    self.patch_jump(j, body_pc);
                }
                Ok(false)
            }
            _ => Err(CompileError::Unsupported {
                detail: format!("unsupported match pattern `{}`", quote::quote!(#pat)),
            }),
        }
    }

    pub(super) fn compile_while(&mut self, w: &syn::ExprWhile) -> Result<ExprTy, CompileError> {
        let saved_locals = self.locals.clone();
        let loop_start = self.code.len();
        self.compile_expr(&w.cond)?;
        let jmp_exit = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
        self.loops.push(LoopTarget {
            continue_pc: Some(loop_start),
            continue_jumps: Vec::new(),
            break_jumps: vec![jmp_exit],
        });
        let body_ty = self.compile_block_value(&w.body)?;
        if body_ty != ExprTy::Unit {
            self.emit(Inst::op(Op::Pop));
        }
        self.emit(Inst::new(Op::Jump, 0, loop_start as u16));
        let end_pc = self.code.len();
        let target = self.loops.pop().unwrap();
        for j in target.break_jumps {
            self.patch_jump(j, end_pc);
        }
        self.locals = saved_locals;
        Ok(ExprTy::Unit)
    }

    pub(super) fn compile_for_loop(
        &mut self,
        fl: &syn::ExprForLoop,
    ) -> Result<ExprTy, CompileError> {
        if let Some(ty) = self.compile_query_loop(fl)? {
            return Ok(ty);
        }
        let Pat::Ident(pi) = fl.pat.as_ref() else {
            return Err(CompileError::Unsupported {
                detail: "`for` loop pattern must be a simple identifier".into(),
            });
        };
        let Expr::Range(range) = fl.expr.as_ref() else {
            return Err(CompileError::Unsupported {
                detail: "`for` loop iterable must be an integer range `a..b` or `a..=b`".into(),
            });
        };
        let end_expr = range
            .end
            .as_ref()
            .ok_or_else(|| CompileError::Unsupported {
                detail: "`for` range requires an upper bound".into(),
            })?;
        let saved_locals = self.locals.clone();
        let start_ty = if let Some(start) = &range.start {
            self.compile_expr(start)?
        } else {
            self.emit(Inst::new(Op::PushSmallI32, 0, 0));
            ExprTy::I32
        };
        // The counter is hidden: mutating the loop variable must not change the iteration.
        let iter_name = format!("__for_{}", self.next_local);
        let iter_slot = self.alloc_local(iter_name.clone(), start_ty)?;
        self.emit(Inst::new(Op::StoreLocal, iter_slot, 0));

        let end_ty = self.compile_expr(end_expr)?;
        let loop_ty = if start_ty == ExprTy::U32 || end_ty == ExprTy::U32 {
            ExprTy::U32
        } else {
            ExprTy::I32
        };
        self.coerce_top_to(end_ty, loop_ty);
        let end_slot = self.alloc_local(format!("__end_{}", self.next_local), loop_ty)?;
        self.emit(Inst::new(Op::StoreLocal, end_slot, 0));

        if start_ty != loop_ty {
            self.emit(Inst::new(Op::LoadLocal, iter_slot, 0));
            self.coerce_top_to(start_ty, loop_ty);
            self.emit(Inst::new(Op::StoreLocal, iter_slot, 0));
            self.locals.insert(iter_name, (iter_slot, loop_ty));
        }
        let var_slot = self.alloc_local(pi.ident.to_string(), loop_ty)?;

        let cond_pc = self.code.len();
        self.emit(Inst::new(Op::LoadLocal, iter_slot, 0));
        self.emit(Inst::new(Op::LoadLocal, end_slot, 0));
        let cmp = match range.limits {
            syn::RangeLimits::Closed(_) => Op::Le,
            syn::RangeLimits::HalfOpen(_) => Op::Lt,
        };
        self.emit(Inst::op(cmp));
        let jmp_exit = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
        self.emit(Inst::new(Op::LoadLocal, iter_slot, 0));
        self.emit(Inst::new(Op::StoreLocal, var_slot, 0));
        self.loops.push(LoopTarget {
            continue_pc: None,
            continue_jumps: Vec::new(),
            break_jumps: vec![jmp_exit],
        });
        let body_ty = self.compile_block_value(&fl.body)?;
        if body_ty != ExprTy::Unit {
            self.emit(Inst::op(Op::Pop));
        }
        let inc_pc = self.code.len();
        let continue_jumps = core::mem::take(&mut self.loops.last_mut().unwrap().continue_jumps);
        for j in continue_jumps {
            self.patch_jump(j, inc_pc);
        }
        // `a..=b` stops at `b` without computing `b + 1`, which could wrap.
        if matches!(range.limits, syn::RangeLimits::Closed(_)) {
            self.emit(Inst::new(Op::LoadLocal, iter_slot, 0));
            self.emit(Inst::new(Op::LoadLocal, end_slot, 0));
            self.emit(Inst::op(Op::Eq));
            let last = self.emit(Inst::new(Op::JumpIfTrue, 0, 0));
            self.loops.last_mut().unwrap().break_jumps.push(last);
        }
        // i += 1
        self.emit(Inst::new(Op::LoadLocal, iter_slot, 0));
        if loop_ty == ExprTy::U32 {
            let one = self.lowerer.builder.add_const(Val::u32(1));
            self.emit(Inst::new(Op::PushConst, 0, one));
        } else {
            self.emit(Inst::new(Op::PushSmallI32, 0, 1));
        }
        self.emit(Inst::op(Op::Add));
        self.emit(Inst::new(Op::StoreLocal, iter_slot, 0));
        self.emit(Inst::new(Op::Jump, 0, cond_pc as u16));

        let end_pc = self.code.len();
        let target = self.loops.pop().unwrap();
        for j in target.break_jumps {
            self.patch_jump(j, end_pc);
        }
        self.locals = saved_locals;
        Ok(ExprTy::Unit)
    }

    pub(super) fn compile_const_array_index(
        &mut self,
        arr: &Expr,
        idx: &Expr,
    ) -> Result<ExprTy, CompileError> {
        let Expr::Path(p) = arr else {
            return Err(CompileError::Unsupported {
                detail: "only const array indexing is supported".into(),
            });
        };
        let Some(ConstValue::Array(items)) =
            self.lowerer.consts.get(&path_to_string(&p.path)).cloned()
        else {
            return Err(CompileError::UndefinedSymbol {
                name: path_to_string(&p.path),
            });
        };
        if items.is_empty() {
            return Err(CompileError::Unsupported {
                detail: "cannot index empty const array".into(),
            });
        }
        if let Some(constant) = self.constant_index(idx)
            && !(0..items.len() as i64).contains(&constant)
        {
            return Err(CompileError::Unsupported {
                detail: format!(
                    "index {constant} is out of bounds for `{}` of length {}; help: use an index \
                     below {0}",
                    path_to_string(&p.path),
                    items.len()
                ),
            }
            .at(idx.span(), ""));
        }
        // Compile runtime index as a switch over `0..items.len()` matching the index's runtime tag.
        let idx_ty = self.compile_expr(idx)?;
        let idx_slot = self.alloc_local(format!("__idx_{}", self.next_local), idx_ty)?;
        self.emit(Inst::new(Op::StoreLocal, idx_slot, 0));
        let mut end_jumps = Vec::new();
        let mut out_ty = ExprTy::Unknown;
        for (i, item) in items.iter().enumerate() {
            self.emit(Inst::new(Op::LoadLocal, idx_slot, 0));
            if idx_ty == ExprTy::U32 {
                let c = self.lowerer.builder.add_const(Val::u32(i as u32));
                self.emit(Inst::new(Op::PushConst, 0, c));
            } else if let Ok(small) = i16::try_from(i) {
                self.emit(Inst::new(Op::PushSmallI32, 0, small as u16));
            } else {
                let c = self.lowerer.builder.add_const(Val::i32(i as i32));
                self.emit(Inst::new(Op::PushConst, 0, c));
            }
            self.emit(Inst::op(Op::Eq));
            let jf = self.emit(Inst::new(Op::JumpIfFalse, 0, 0));
            out_ty = self.emit_const_value(item)?;
            end_jumps.push(self.emit(Inst::new(Op::Jump, 0, 0)));
            let next = self.code.len();
            self.patch_jump(jf, next);
        }
        // Out of bounds: native code panics, so the callback stops with an
        // out-of-bounds trap. The bounds check fails before the reference is used.
        let len = u16::try_from(items.len()).map_err(|_| CompileError::Unsupported {
            detail: "const array has too many elements".into(),
        })?;
        self.emit(Inst::new(Op::LocalRef, 0, u16::from(idx_slot)));
        self.emit(Inst::new(Op::LoadLocal, idx_slot, 0));
        self.emit(Inst::new(Op::IndexRef, 1, len));
        let end = self.code.len();
        for j in end_jumps {
            self.patch_jump(j, end);
        }
        Ok(out_ty)
    }

    /// Push call arguments converted to the declared parameter types, as native
    /// code types an integer literal by the parameter it is passed to.
    fn compile_call_args<'e>(
        &mut self,
        fn_idx: u16,
        args: impl Iterator<Item = &'e Expr>,
    ) -> Result<(), CompileError> {
        let params = self
            .lowerer
            .fn_params
            .get(&fn_idx)
            .cloned()
            .unwrap_or_default();
        for (index, arg) in args.enumerate() {
            let actual = self.compile_expr_as_val(arg)?;
            if let Some(&target) = params.get(index)
                && target != ExprTy::Unknown
            {
                self.coerce_top_to(actual, target);
            }
        }
        Ok(())
    }

    /// The value of an index known at compile time: a literal or a module `const`.
    fn constant_index(&self, idx: &Expr) -> Option<i64> {
        match idx {
            Expr::Lit(ExprLit {
                lit: Lit::Int(int), ..
            }) => int.base10_parse::<i64>().ok(),
            Expr::Paren(paren) => self.constant_index(&paren.expr),
            Expr::Unary(unary) if matches!(unary.op, syn::UnOp::Neg(_)) => {
                self.constant_index(&unary.expr).map(|value| -value)
            }
            Expr::Path(path) => {
                let name = path_to_string(&path.path);
                if self.locals.contains_key(&name) {
                    return None;
                }
                match self.lowerer.consts.get(&name)? {
                    ConstValue::Scalar(val, ExprTy::I32) => val.as_i32().ok().map(i64::from),
                    ConstValue::Scalar(val, ExprTy::U32) => Some(i64::from(val.data)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    pub(super) fn compile_macro(&mut self, m: &ExprMacro) -> Result<ExprTy, CompileError> {
        if m.mac.path.is_ident("res") {
            return Err(CompileError::Unsupported {
                detail: "`res!` declares a parameter role and is not an expression; read the \
                         resource through a `res!(T)` parameter"
                    .into(),
            });
        }
        if m.mac.path.is_ident("com")
            && let Some(value) = self.compile_query_value(&Expr::Macro(m.clone()))?
        {
            return Ok(self.emit_query_option(&value));
        }
        let mname = m
            .mac
            .path
            .segments
            .last()
            .map(|s| s.ident.to_string())
            .unwrap_or_default();
        match mname.as_str() {
            "format" | "format_args" => self.compile_format_macro(&m.mac.tokens),
            "matches" => {
                let parsed: miril::expr_macro::Matches = syn::parse2(m.mac.tokens.clone())
                    .map_err(|e| CompileError::Parse {
                        file: "matches!".into(),
                        message: e.to_string(),
                    })?;
                let saved_locals = self.locals.clone();
                let scrut_ty = self.compile_expr_as_val(&parsed.value)?;
                let scrut_slot =
                    self.alloc_local(format!("__matches_{}", self.next_local), scrut_ty)?;
                self.emit(Inst::new(Op::StoreLocal, scrut_slot, 0));
                let mut fail_jumps = Vec::new();
                self.emit_pat_check(scrut_slot, scrut_ty, &parsed.pattern, &mut fail_jumps)?;
                if let Some(guard_expr) = &parsed.guard {
                    self.compile_expr(guard_expr)?;
                    fail_jumps.push(self.emit(Inst::new(Op::JumpIfFalse, 0, 0)));
                }
                self.emit(Inst::op(Op::PushTrue));
                if !fail_jumps.is_empty() {
                    let jmp_end = self.emit(Inst::new(Op::Jump, 0, 0));
                    let fail_pc = self.code.len();
                    for j in fail_jumps {
                        self.patch_jump(j, fail_pc);
                    }
                    self.emit(Inst::op(Op::PushFalse));
                    let end_pc = self.code.len();
                    self.patch_jump(jmp_end, end_pc);
                }
                self.locals = saved_locals;
                Ok(ExprTy::Bool)
            }
            _ => Err(CompileError::Unsupported {
                detail: format!("unsupported macro `{mname}!` in expression"),
            }),
        }
    }

    pub(super) fn compile_format_macro(
        &mut self,
        tokens: &proc_macro2::TokenStream,
    ) -> Result<ExprTy, CompileError> {
        let args = Punctuated::<Expr, Token![,]>::parse_terminated
            .parse2(tokens.clone())
            .map_err(|e| CompileError::Parse {
                file: "format_args!".into(),
                message: e.to_string(),
            })?;
        let mut iter = args.into_iter();
        let fmt_expr = iter.next().ok_or_else(|| CompileError::Unsupported {
            detail: "format_args! requires a format string literal".into(),
        })?;
        let Expr::Lit(ExprLit {
            lit: Lit::Str(fmt_lit),
            ..
        }) = fmt_expr
        else {
            return Err(CompileError::Unsupported {
                detail: "format_args! first argument must be a string literal".into(),
            });
        };
        let fmt_str = fmt_lit.value();
        let positional_args: Vec<Expr> = iter.collect();
        let mut arg_exprs: Vec<Expr> = Vec::new();
        let mut parts: Vec<FormatPart> = Vec::new();
        let mut next_pos = 0usize;

        let mut cur_lit = String::new();
        let bytes = fmt_str.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'{' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                    cur_lit.push('{');
                    i += 2;
                    continue;
                }
                if !cur_lit.is_empty() {
                    let sidx = self.lowerer.builder.add_str(&cur_lit);
                    parts.push(FormatPart::Literal { str_idx: sidx });
                    cur_lit.clear();
                }
                let close = fmt_str[i + 1..]
                    .find('}')
                    .ok_or_else(|| CompileError::Parse {
                        file: "format_args!".into(),
                        message: "unclosed `{` in format string".into(),
                    })?;
                let spec = &fmt_str[i + 1..i + 1 + close];
                i += close + 2;

                let (name_part, fmt_part) = spec.split_once(':').unwrap_or((spec, ""));
                let (width, flags) = parse_format_spec_flags(fmt_part)?;
                let arg_idx = arg_exprs.len() as u8;
                if name_part.is_empty() {
                    let expr = positional_args.get(next_pos).cloned().ok_or_else(|| {
                        CompileError::Parse {
                            file: "format_args!".into(),
                            message: "missing positional format argument".into(),
                        }
                    })?;
                    next_pos += 1;
                    arg_exprs.push(expr);
                } else if let Ok(explicit_pos) = name_part.parse::<usize>() {
                    let expr = positional_args.get(explicit_pos).cloned().ok_or_else(|| {
                        CompileError::Parse {
                            file: "format_args!".into(),
                            message: "positional format index out of bounds".into(),
                        }
                    })?;
                    arg_exprs.push(expr);
                } else {
                    // Named interpolation `{var}`
                    let expr: Expr =
                        syn::parse_str(name_part).map_err(|e| CompileError::Parse {
                            file: "format_args!".into(),
                            message: e.to_string(),
                        })?;
                    arg_exprs.push(expr);
                }
                parts.push(FormatPart::Arg {
                    arg_idx,
                    width,
                    flags,
                });
            } else if bytes[i] == b'}' && i + 1 < bytes.len() && bytes[i + 1] == b'}' {
                cur_lit.push('}');
                i += 2;
            } else {
                let ch = fmt_str[i..].chars().next().unwrap();
                cur_lit.push(ch);
                i += ch.len_utf8();
            }
        }
        if !cur_lit.is_empty() {
            let sidx = self.lowerer.builder.add_str(&cur_lit);
            parts.push(FormatPart::Literal { str_idx: sidx });
        }

        let fmt_idx = self.lowerer.builder.add_format_spec(parts);
        let argc = arg_exprs.len() as u8;
        for expr in &arg_exprs {
            self.compile_expr(expr)?;
        }
        self.emit(Inst::new(Op::FormatToScratch, argc, fmt_idx));
        Ok(ExprTy::Str)
    }
}

/// Local slot and type of one built-in event payload field.
fn event_field(event: mirui_schema::event::EventId, field: &str) -> Option<(u8, ExprTy)> {
    use mirui_schema::event::EventId as Event;
    Some(match (event, field) {
        (
            Event::Tap
            | Event::SingleTap
            | Event::DoubleTap
            | Event::LongPress
            | Event::DragStart
            | Event::DragMove
            | Event::DragEnd
            | Event::DragCancel
            | Event::Pinch
            | Event::Rotate
            | Event::Pressed
            | Event::Released
            | Event::PressCancelled,
            "x",
        ) => (0, ExprTy::Fixed),
        (
            Event::Tap
            | Event::SingleTap
            | Event::DoubleTap
            | Event::LongPress
            | Event::DragStart
            | Event::DragMove
            | Event::DragEnd
            | Event::DragCancel
            | Event::Pinch
            | Event::Rotate
            | Event::Pressed
            | Event::Released
            | Event::PressCancelled,
            "y",
        ) => (1, ExprTy::Fixed),
        (
            Event::Tap
            | Event::SingleTap
            | Event::DoubleTap
            | Event::LongPress
            | Event::DragStart
            | Event::DragMove
            | Event::DragEnd
            | Event::DragCancel
            | Event::Pinch
            | Event::Rotate,
            "target",
        ) => (4, ExprTy::Entity),
        (Event::DragMove, "dx") | (Event::DragEnd, "vx") => (2, ExprTy::Fixed),
        (Event::DragMove, "dy") | (Event::DragEnd, "vy") => (3, ExprTy::Fixed),
        (Event::Rotate, "angle") => (2, ExprTy::Fixed),
        (Event::Pressed | Event::Released | Event::PressCancelled, "pointer_id") => {
            (2, ExprTy::U32)
        }
        (Event::PressCancelled, "reason") => (3, ExprTy::Enum(0)),
        (Event::HoverChanged, "hovered") => (0, ExprTy::Bool),
        (Event::HoverChanged, "x") => (1, ExprTy::Fixed),
        (Event::HoverChanged, "y") => (2, ExprTy::Fixed),
        (Event::FocusChanged, "focused") => (0, ExprTy::Bool),
        (Event::FocusChanged, "related") => (1, ExprTy::Option),
        (Event::ValueChanged, "new") => (0, ExprTy::Fixed),
        (Event::ValueChanged, "old") => (1, ExprTy::Fixed),
        (Event::Toggled, "now") => (0, ExprTy::Bool),
        (Event::SelectionChanged, "new") => (0, ExprTy::U32),
        (Event::SelectionChanged, "old") => (1, ExprTy::U32),
        (Event::Key, "code") => (0, ExprTy::U32),
        (Event::Key, "pressed") => (1, ExprTy::Bool),
        (Event::Key, "physical") => (2, ExprTy::Option),
        (Event::Key, "repeat") => (3, ExprTy::Option),
        (Event::TextChanged, "len") => (0, ExprTy::U32),
        (Event::ScrollEnded, "reason") => (2, ExprTy::Enum(0)),
        _ => return None,
    })
}

/// Whether a receiver chain such as `self.doc` or `self.child().doc()` starts at `self`.
fn is_rooted_at_self(expr: &Expr) -> bool {
    match unwrap_expr_wrappers(expr) {
        Expr::Path(path) => path.path.is_ident("self"),
        Expr::Field(field) => is_rooted_at_self(&field.base),
        Expr::MethodCall(call) => is_rooted_at_self(&call.receiver),
        _ => false,
    }
}
