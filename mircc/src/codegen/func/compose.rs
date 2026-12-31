//! A typed `#[compose]`: an entry function that mounts a blueprint, and
//! the blueprint whose ops run functions making the described native
//! calls of each widget.
//!
//! The entry takes the parent and the parameters other than models, which
//! `MountBlueprint` forwards as compose arguments; each generated function
//! loads them back into the compose's own locals before evaluating a value.

use miril::thir::{
    Block, Expr, ExprKind, FnId, LocalId, NativeComposeCall, PageBuild, PropApply, Stmt, StyleBind,
    Ty, UiBind, UiBranches, UiCompose, UiEvent, UiHandler, UiListWalk, UiNode, UiProp, UiTree,
    UiWalk, WidgetNode,
};
use mirui_schema::api::{CallableRef, PropMode};
use mirvm::format::{BlueprintOp, EventCaptures, FunctionFlags, ModuleEventSchema};

use super::super::ops::{self, CmpOp, Inst, NumKind, Op};
use super::{FnCx, R};
use crate::codegen::{CodegenFn, ModCx, SCOPED_STRINGS};

/// Most compose arguments `MountBlueprint` forwards.
const MAX_FORWARDED: u16 = 8;

/// The `let` statements of compose `id`'s body, which its entry runs
/// once, and the tree it mounts.
fn body_parts(m: &ModCx<'_>, id: FnId) -> R<(Vec<Stmt>, UiTree)> {
    let def = m.program().func(id);
    match &def.body.value.kind {
        ExprKind::Ui(tree) => Ok((Vec::new(), (**tree).clone())),
        ExprKind::Block(Block {
            stmts,
            tail: Some(tail),
        }) => match &tail.kind {
            ExprKind::Ui(tree) => Ok((stmts.clone(), (**tree).clone())),
            _ => Err(format!("`{}` is not a `ui!` tree", def.name)),
        },
        _ => Err(format!("`{}` is not a `ui!` tree", def.name)),
    }
}

/// The parameter slots a compose's entry takes after the parent: those of
/// its parameters other than singleton models.
fn param_slots(m: &ModCx<'_>, id: FnId) -> R<u16> {
    let def = m.program().func(id);
    let models = model_params(m, id);
    let host_singletons = host_singleton_params(m, id);
    let mut n = 0;
    for (l, t) in def.body.params.iter().zip(&def.params) {
        if !models.iter().any(|(m, _)| m == l) && !host_singletons.iter().any(|(h, _, _)| h == l) {
            n += m.slots(t)?;
        }
    }
    Ok(n)
}

/// A forwarded compose local: `(local, first_compose_arg_slot, slot_count)`.
type ForwardedLocal = (LocalId, u16, u16);

/// The locals a compose forwards, with the compose argument index of their
/// first slot: its parameters other than models, then the locals its body's
/// `let` statements bind that the tree uses.
fn forwarded(m: &ModCx<'_>, id: FnId) -> R<Vec<ForwardedLocal>> {
    Ok(forwarded_plan(m, id)?.0)
}

/// Pure, immutable compose-body `let` statements that do not fit in
/// [`MAX_FORWARDED`] compose argument slots are re-evaluated in each compose
/// helper's prologue instead of being forwarded across `MountBlueprint`.
fn forwarded_plan(m: &ModCx<'_>, id: FnId) -> R<(Vec<ForwardedLocal>, Vec<Stmt>)> {
    let def = m.program().func(id);
    let models = model_params(m, id);
    let host_singletons = host_singleton_params(m, id);
    let mut param_out = Vec::new();
    let mut param_slots_total = 0u16;
    for (l, t) in def.body.params.iter().zip(&def.params) {
        if models.iter().any(|(m, _)| m == l) || host_singletons.iter().any(|(h, _, _)| h == l) {
            continue;
        }
        let n = m.slots(t)?;
        param_out.push((*l, param_slots_total, n));
        param_slots_total += n;
    }
    let (lets, tree) = body_parts(m, id)?;
    let mut used = std::collections::BTreeSet::new();
    let animated = animated_lets(&lets);
    let animated_set: std::collections::BTreeSet<LocalId> =
        animated.iter().map(|(l, _, _)| *l).collect();
    let reads = animated.iter().flat_map(|(_, t, v)| [*t, *v]);
    for e in tree.exprs().into_iter().chain(reads) {
        crate::codegen::walk_expr(e, &mut |x| {
            if let ExprKind::Local(l) = x.kind {
                used.insert(l);
            }
        });
    }
    // An animated signal is bound to a compose argument, read or not.
    used.extend(animated_set.iter().copied());

    // First try forwarding every used non-model `let` binding as before.
    let mut out = param_out.clone();
    let mut next = param_slots_total;
    for stmt in &lets {
        if let Stmt::Let { pat, .. } = stmt {
            for l in pat.bindings().into_iter().filter(|l| {
                used.contains(l) && !is_model_handle(m, &def.body.locals[l.0 as usize].ty)
            }) {
                let n = m.slots(&def.body.locals[l.0 as usize].ty)?;
                out.push((l, next, n));
                next += n;
            }
        }
    }
    if next <= MAX_FORWARDED {
        return Ok((out, Vec::new()));
    }

    // Over budget: demote pure, immutable, non-animated `let` statements
    // (e.g., local lookup tables `let items = [...];`) to helper-prologue
    // re-evaluation so they do not consume compose argument slots.
    let mut demoted = vec![false; lets.len()];
    let mut recomputed_locals = std::collections::BTreeSet::new();
    for (idx, stmt) in lets.iter().enumerate() {
        let Stmt::Let {
            pat,
            init: Some(init),
            otherwise: None,
            ..
        } = stmt
        else {
            continue;
        };
        let bindings = pat.bindings();
        if bindings.is_empty()
            || bindings
                .iter()
                .any(|l| animated_set.contains(l) || def.body.locals[l.0 as usize].mutable)
        {
            continue;
        }
        let mut visited = std::collections::BTreeSet::new();
        if is_pure_compose_expr(m, init, &mut visited) {
            demoted[idx] = true;
            recomputed_locals.extend(bindings);
        }
    }
    // Transitively mark any demoted `let` whose bindings are read by another
    // demoted `let` that is used by the tree.
    let mut needed = used.clone();
    let mut changed = true;
    while changed {
        changed = false;
        for (idx, stmt) in lets.iter().enumerate() {
            if !demoted[idx] {
                continue;
            }
            if let Stmt::Let {
                pat,
                init: Some(init),
                ..
            } = stmt
                && pat.bindings().iter().any(|l| needed.contains(l))
            {
                crate::codegen::walk_expr(init, &mut |x| {
                    if let ExprKind::Local(l) = x.kind
                        && recomputed_locals.contains(&l)
                        && needed.insert(l)
                    {
                        changed = true;
                    }
                });
            }
        }
    }

    let mut out = param_out;
    let mut next = param_slots_total;
    let mut recomputed = Vec::new();
    for (idx, stmt) in lets.into_iter().enumerate() {
        if demoted[idx] {
            if let Stmt::Let { pat, .. } = &stmt
                && pat.bindings().iter().any(|l| needed.contains(l))
            {
                recomputed.push(stmt);
            }
            continue;
        }
        if let Stmt::Let { pat, .. } = &stmt {
            for l in pat.bindings().into_iter().filter(|l| {
                used.contains(l) && !is_model_handle(m, &def.body.locals[l.0 as usize].ty)
            }) {
                let n = m.slots(&def.body.locals[l.0 as usize].ty)?;
                out.push((l, next, n));
                next += n;
            }
        }
    }
    if next > MAX_FORWARDED {
        return Err(format!(
            "a `#[compose]` forwards at most {MAX_FORWARDED} argument slots, `{}` has {next}",
            def.name
        ));
    }
    Ok((out, recomputed))
}

/// True when `expr` is side-effect-free and depends only on constants,
/// statics, parameters, and immutable locals — safe to re-evaluate in a
/// compose helper's prologue instead of forwarding across `MountBlueprint`.
fn is_pure_compose_expr(
    m: &ModCx<'_>,
    expr: &Expr,
    visited: &mut std::collections::BTreeSet<FnId>,
) -> bool {
    use miril::thir::Callee;
    match &expr.kind {
        ExprKind::Error
        | ExprKind::Lit(_)
        | ExprKind::Const(_)
        | ExprKind::Static(_)
        | ExprKind::Local(_)
        | ExprKind::FnPtr(_) => true,
        ExprKind::Tuple(xs) | ExprKind::Array(xs) | ExprKind::VecLit(xs) => {
            xs.iter().all(|x| is_pure_compose_expr(m, x, visited))
        }
        ExprKind::Adt { fields, .. } => fields.iter().all(|x| is_pure_compose_expr(m, x, visited)),
        ExprKind::LangVariant { value, .. } => value
            .as_deref()
            .is_none_or(|x| is_pure_compose_expr(m, x, visited)),
        ExprKind::Unary(_, x)
        | ExprKind::Cast(x)
        | ExprKind::Field(x, _)
        | ExprKind::Deref(x)
        | ExprKind::Ref(false, x)
        | ExprKind::Unsize(x) => is_pure_compose_expr(m, x, visited),
        ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => {
            is_pure_compose_expr(m, a, visited) && is_pure_compose_expr(m, b, visited)
        }
        ExprKind::SubSlice {
            base, start, end, ..
        } => {
            is_pure_compose_expr(m, base, visited)
                && start
                    .as_deref()
                    .is_none_or(|x| is_pure_compose_expr(m, x, visited))
                && end
                    .as_deref()
                    .is_none_or(|x| is_pure_compose_expr(m, x, visited))
        }
        ExprKind::If {
            cond,
            then,
            otherwise,
        } => {
            is_pure_compose_expr(m, cond, visited)
                && is_pure_compose_expr(m, then, visited)
                && otherwise
                    .as_deref()
                    .is_none_or(|x| is_pure_compose_expr(m, x, visited))
        }
        ExprKind::Block(b) => {
            b.stmts.iter().all(|s| match s {
                Stmt::Let {
                    init, otherwise, ..
                } => {
                    init.as_ref()
                        .is_none_or(|x| is_pure_compose_expr(m, x, visited))
                        && otherwise
                            .as_deref()
                            .is_none_or(|x| is_pure_compose_expr(m, x, visited))
                }
                Stmt::Expr(e) => is_pure_compose_expr(m, e, visited),
            }) && b
                .tail
                .as_deref()
                .is_none_or(|x| is_pure_compose_expr(m, x, visited))
        }
        ExprKind::Call { callee, args } => {
            if !args.iter().all(|a| is_pure_compose_expr(m, a, visited)) {
                return false;
            }
            match callee {
                Callee::Native { item, .. } => match item {
                    CallableRef::Const { .. }
                    | CallableRef::ModuleConst { .. }
                    | CallableRef::ComponentNew(_) => true,
                    CallableRef::Fn { item, .. } | CallableRef::Method { item, .. } => {
                        item.caps.is_pure()
                    }
                    _ => false,
                },
                Callee::Fn(fid) => {
                    if !visited.insert(*fid) {
                        return false;
                    }
                    let f = m.program().func(*fid);
                    let ok = f.model.is_none()
                        && !f.params.iter().any(|t| is_model_handle(m, t))
                        && is_pure_compose_expr(m, &f.body.value, visited);
                    visited.remove(fid);
                    ok
                }
                _ => false,
            }
        }
        _ => false,
    }
}

/// The `let v = animated!(transition, value);` statements of a compose's
/// body: the local, the transition and the value.
fn animated_lets(lets: &[Stmt]) -> Vec<(LocalId, &Expr, &Expr)> {
    lets.iter()
        .filter_map(|stmt| {
            let Stmt::Let {
                pat,
                init: Some(init),
                ..
            } = stmt
            else {
                return None;
            };
            let ExprKind::Call {
                callee: miril::thir::Callee::Intrinsic(name),
                args,
            } = &init.kind
            else {
                return None;
            };
            let ([local], [transition, value]) = (&pat.bindings()[..], &args[..]) else {
                return None;
            };
            (name == "compose::animated").then_some((*local, transition, value))
        })
        .collect()
}

/// The `AnimatedKind` of an animated value of type `ty`.
fn animated_kind(ty: &Ty) -> Option<mirvm::format::AnimatedKind> {
    use mirvm::format::AnimatedKind;
    Some(match ty {
        Ty::Int(miril::thir::IntTy::I32) => AnimatedKind::I32,
        Ty::Int(miril::thir::IntTy::U8) => AnimatedKind::U8,
        Ty::Extern(x) => match x.desc.name {
            "Fixed" => AnimatedKind::Fixed,
            "Color" => AnimatedKind::Color,
            "Dimension" => AnimatedKind::Dimension,
            "FontSize" => AnimatedKind::FontSize,
            _ => return None,
        },
        _ => return None,
    })
}

/// The singleton `model!` parameters of a compose: module model handles typed
/// code reads statically through the model's selector (dynamic list-item
/// models are forwarded as 1-slot runtime handles).
pub(super) fn model_params(m: &ModCx<'_>, id: FnId) -> Vec<(LocalId, miril::hir::DefId)> {
    let def = m.program().func(id);
    def.body
        .params
        .iter()
        .zip(&def.params)
        .filter_map(|(l, t)| match t {
            Ty::Ref(_, inner) => match **inner {
                Ty::Adt(adt) if m.model_slots(adt).is_some_and(|s| !s.dynamic) => Some((*l, adt)),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// If `ty` is a host-registered singleton model handle (or reference to one),
/// returns `(namespace, model_desc)`.
fn host_singleton_of(ty: &Ty) -> Option<(&'static str, &'static mirui_schema::api::ModelDesc)> {
    let mut inner = ty;
    while let Ty::Ref(_, next) = inner {
        inner = next;
    }
    match inner {
        Ty::Model(model) if !model.prepared && model.desc.is_host_singleton() => {
            Some((model.namespace, model.desc))
        }
        _ => None,
    }
}

/// Host singleton `model!` parameters of a compose, resolved at runtime via
/// `CallableRef::ModelSingleton` rather than forwarded as compose arguments.
fn host_singleton_params(
    m: &ModCx<'_>,
    id: FnId,
) -> Vec<(LocalId, &'static str, &'static mirui_schema::api::ModelDesc)> {
    let def = m.program().func(id);
    def.body
        .params
        .iter()
        .zip(&def.params)
        .filter_map(|(l, t)| host_singleton_of(t).map(|(ns, desc)| (*l, ns, desc)))
        .collect()
}

/// The entry of compose `id`: mount blueprint `bp` under the parent with
/// the forwarded parameters and return the first widget it spawned. A body
/// with `let` statements or host singleton parameters runs them first and
/// forwards any used locals after the parameters.
pub(in crate::codegen) fn compile_entry(m: &mut ModCx<'_>, id: FnId, bp: u16) -> R<CodegenFn> {
    let params = param_slots(m, id)?;
    let forwarded = forwarded(m, id)?;
    let total: u16 = forwarded.iter().map(|(_, _, n)| n).sum();
    let name = m.program().func(id).name.clone();
    let (lets, tree) = body_parts(m, id)?;
    let host_singletons = host_singleton_params(m, id);
    if lets.is_empty() && host_singletons.is_empty() {
        let mut cx = FnCx::bare(m, 1 + total, 1);
        cx.load_local(0, 1)?;
        cx.emit(Inst::new(Op::MountBlueprint, total as u8, bp), 1, 1)?;
        cx.ret()?;
        return cx.finish(
            name,
            id,
            FunctionFlags::COMPOSE.0 | SCOPED_STRINGS,
            1 + total,
        );
    }
    let mut cx = FnCx::compose_frame(m, id, 1 + params)?;
    for &(local, arg, n) in forwarded.iter().filter(|(_, arg, _)| *arg < params) {
        cx.load_local(1 + arg, n)?;
        let (off, _) = cx.local(local)?;
        cx.store_local(off, n)?;
    }
    cx.load_host_singletons(id, None)?;
    for stmt in &lets {
        let Stmt::Let {
            pat,
            init,
            otherwise,
            ..
        } = stmt
        else {
            return Err("a `#[compose]` body runs only `let` statements".into());
        };
        cx.let_stmt(pat, init.as_ref(), otherwise.as_deref())?;
    }
    if !tree.preview_models.is_empty() {
        cx.emit(Inst::op(Op::IsRemount), 0, 1)?;
        let keep = cx.jump(Op::JumpIfTrue)?;
        for (local, adt) in tree.preview_models {
            let (off, _) = cx.local(local)?;
            cx.initialize_model(adt, off)?;
        }
        cx.patch_here(&[keep])?;
    }
    // `MountBlueprint` forwards the slots after the parent: the locals
    // move there after the parameters, all read before any is written.
    for &(local, _, n) in forwarded.iter().filter(|(_, arg, _)| *arg >= params) {
        let (off, _) = cx.local(local)?;
        cx.load_local(off, n)?;
    }
    if total > params {
        cx.store_local(1 + params, total - params)?;
    }
    cx.load_local(0, 1)?;
    cx.emit(Inst::new(Op::MountBlueprint, total as u8, bp), 1, 1)?;
    cx.ret_slots = 1;
    cx.ret()?;
    cx.finish(
        name,
        id,
        FunctionFlags::COMPOSE.0 | SCOPED_STRINGS,
        1 + params,
    )
}

/// The blueprint of compose `id`. The functions its ops run are appended
/// to the module.
pub(in crate::codegen) fn blueprint(m: &mut ModCx<'_>, id: FnId) -> R<Vec<BlueprintOp>> {
    let (lets, tree) = body_parts(m, id)?;
    let forwarded = forwarded(m, id)?;
    let mut signals = Vec::new();
    for (local, transition, value) in animated_lets(&lets) {
        let &(_, arg, _) = forwarded
            .iter()
            .find(|(l, _, _)| *l == local)
            .ok_or("an `animated!` local is not forwarded")?;
        let arg = u8::try_from(arg).map_err(|_| "compose argument out of range")?;
        let kind = animated_kind(&value.ty).ok_or(
            "`animated!` presents an `i32`, `u8`, `Fixed`, `Color`, `Dimension` or `FontSize`",
        )?;
        signals.push((local, arg, kind as u8, transition.clone(), value.clone()));
    }
    m.compose_animated = signals.iter().map(|(l, a, k, _, _)| (*l, *a, *k)).collect();
    let built = animated_blueprint(m, id, &tree, &signals);
    m.compose_animated.clear();
    built
}

/// The blueprint of compose `id`, whose animated signals are `signals`:
/// they are bound on its root widget before anything reads them.
fn animated_blueprint(
    m: &mut ModCx<'_>,
    id: FnId,
    tree: &UiTree,
    signals: &[(LocalId, u8, u8, Expr, Expr)],
) -> R<Vec<BlueprintOp>> {
    let mut ops = Vec::new();
    for node in &tree.nodes {
        node_ops(m, id, node, &mut ops)?;
    }
    if !signals.is_empty() {
        if !matches!(ops.first(), Some(BlueprintOp::SpawnNative { .. })) {
            return Err("`animated!` needs a widget at the root of the compose's tree".into());
        }
        let mut binds = Vec::with_capacity(signals.len());
        for (_, arg_idx, kind, transition, value) in signals {
            binds.push(BlueprintOp::BindAnimatedSignal {
                arg_idx: *arg_idx,
                transition_fn: animated_fn(m, id, "transition", transition)?,
                value_fn: animated_fn(m, id, "value", value)?,
                kind: *kind,
            });
        }
        ops.splice(1..1, binds);
    }
    ops.push(BlueprintOp::End);
    Ok(ops)
}

/// `fn() -> value`: the transition or the value of an animated signal,
/// evaluated where the compose's bindings are.
fn animated_fn(m: &mut ModCx<'_>, id: FnId, what: &str, value: &Expr) -> R<u16> {
    let name = format!("{}#animated_{what}", m.program().func(id).name);
    let mut cx = FnCx::compose_value(m, id, 0)?;
    cx.ret_slots = cx.slots(&value.ty)?;
    cx.expr_n(value, cx.ret_slots)?;
    cx.ret()?;
    let f = cx.finish(name, id, FunctionFlags::EFFECT.0 | SCOPED_STRINGS, 0)?;
    push(m, f)
}

fn node_ops(m: &mut ModCx<'_>, id: FnId, node: &UiNode, ops: &mut Vec<BlueprintOp>) -> R {
    match node {
        UiNode::Widget(w) => widget_ops(m, id, w, ops),
        UiNode::Branches(b) => branch_ops(m, id, b, ops),
        UiNode::Walk(w) => walk_ops(m, id, w, ops),
        UiNode::ListWalk(w) => list_walk_ops(m, id, w, ops),
        UiNode::Compose(c) => compose_call_ops(m, id, c, ops),
        UiNode::NativeCompose(nc) => native_compose_ops(m, id, nc, ops),
    }
}

/// A call of a compose of the module: a function per argument slot, evaluated
/// once when the call is mounted, and the callee's entry, run under the
/// enclosing node with their values.
fn compose_call_ops(m: &mut ModCx<'_>, id: FnId, c: &UiCompose, ops: &mut Vec<BlueprintOp>) -> R {
    let callee = m.program().func(c.callee).name.clone();
    let mut arg_fns = [0u16; 4];
    let mut count = 0usize;
    for arg in &c.args {
        let n = m.slots(&arg.ty)?;
        if n == 0 {
            continue;
        }
        if count + usize::from(n) > arg_fns.len() {
            return Err(format!(
                "a compose call passes at most {} slots, `{callee}` exceeds that",
                arg_fns.len()
            ));
        }
        if n == 1 {
            let name = format!("{}#compose_arg", m.program().func(id).name);
            let mut cx = FnCx::compose_value(m, id, 0)?;
            cx.ret_slots = 1;
            cx.expr_n(arg, 1)?;
            cx.ret()?;
            let f = cx.finish(name, id, SCOPED_STRINGS, 0)?;
            arg_fns[count] = push(m, f)?;
            count += 1;
        } else {
            for j in 0..n {
                let name = format!("{}#compose_arg", m.program().func(id).name);
                let mut cx = FnCx::compose_value(m, id, 0)?;
                cx.ret_slots = 1;
                let t = cx.alloc_temp(n)?;
                cx.expr_n(arg, n)?;
                cx.store_local(t, n)?;
                cx.load_local(t + j, 1)?;
                cx.ret()?;
                let f = cx.finish(name, id, SCOPED_STRINGS, 0)?;
                arg_fns[count] = push(m, f)?;
                count += 1;
            }
        }
    }
    let name_idx = m.intern_str(&callee)?;
    ops.push(BlueprintOp::MountLocalCompose {
        name_idx,
        arg_count: count as u8,
        arg_fns,
    });
    Ok(())
}

/// A call of a described native `#[compose(export)]`: `SpawnNative` invokes
/// `ComposeMount(parent, args...) -> Entity`, any reactive `$` arguments to
/// `prop!(T)` parameters follow as `BindStatefulProp` effects calling
/// `ComposePropSet(entity, mode, slot, value) -> slot`, and `PopWidget`
/// balances the parent stack.
fn native_compose_ops(
    m: &mut ModCx<'_>,
    id: FnId,
    nc: &NativeComposeCall,
    ops: &mut Vec<BlueprintOp>,
) -> R {
    let fn_idx = {
        let name = format!("{}#native_compose", m.program().func(id).name);
        let mut cx = FnCx::compose_value(m, id, 1)?;
        cx.ret_slots = 1;
        cx.load_local(0, 1)?;
        let mut arg_slots = 1u32;
        for arg in &nc.args {
            let n = cx.native_arg_slots(&arg.value.ty)?;
            cx.native_arg(&arg.value, n)?;
            arg_slots += u32::from(n);
        }
        let arg_slots =
            u16::try_from(arg_slots).map_err(|_| "native compose call has too many arguments")?;
        let import =
            cx.m.import(nc.mount.namespace, nc.mount.id, arg_slots, 1, nc.span)?;
        cx.emit(
            Inst::new(Op::NativeCall, 0, import),
            u32::from(arg_slots),
            1,
        )?;
        cx.ret()?;
        let f = cx.finish(name, id, SCOPED_STRINGS, 1)?;
        push(m, f)?
    };
    ops.push(BlueprintOp::SpawnNative { fn_idx });
    for arg in &nc.args {
        let Some(apply) = &arg.prop_set else {
            continue;
        };
        let prop_fn_idx = {
            let name = format!("{}#native_compose_prop", m.program().func(id).name);
            let mut cx = FnCx::compose_value(m, id, 3)?;
            cx.ret_slots = 1;
            // Args: (entity, mode, slot, value...) -> slot
            cx.load_local(0, 1)?;
            cx.load_local(1, 1)?;
            cx.load_local(2, 1)?;
            let n = cx.native_arg_slots(&arg.value.ty)?;
            cx.native_arg(&arg.value, n)?;
            let total = u16::try_from(3u32 + u32::from(n))
                .map_err(|_| "native compose prop has too many slots")?;
            let import =
                cx.m.import(apply.namespace, apply.id, total, 1, arg.value.span)?;
            cx.emit(Inst::new(Op::NativeCall, 0, import), u32::from(total), 1)?;
            cx.ret()?;
            let f = cx.finish(name, id, SCOPED_STRINGS, 3)?;
            push(m, f)?
        };
        ops.push(BlueprintOp::BindStatefulProp {
            fn_idx: prop_fn_idx,
            role: mirui_schema::prop::PropertyEffectRole::Display,
            state_slots: 1,
        });
    }
    ops.push(BlueprintOp::PopWidget);
    Ok(())
}

/// A reactive `walk` over an owned `ModelList`: binds the list's keyed rows
/// via `BlueprintOp::BindListWalk`, passing each item's 1-slot handle in
/// `var_arg_idx`.
fn list_walk_ops(m: &mut ModCx<'_>, id: FnId, w: &UiListWalk, ops: &mut Vec<BlueprintOp>) -> R {
    if m.compose_widgets == 0 {
        return Err(format!(
            "a `walk` over a `ModelList` of `{}` needs a widget around it in the compose's `ui!` tree, which keeps its rows",
            m.program().func(id).name
        ));
    }
    let forwarded: u16 = forwarded(m, id)?.iter().map(|(_, _, n)| n).sum();
    let outer: u16 = m.compose_routes.iter().map(|(_, _, n)| n).sum();
    let arg = forwarded + outer;
    if arg >= MAX_FORWARDED {
        return Err(format!(
            "a `walk` row takes its item handle as a compose argument: `{}` forwards {arg} of the {MAX_FORWARDED} already",
            m.program().func(id).name
        ));
    }
    let list = m
        .model_slots(w.owner_adt)
        .and_then(|s| s.children.get(w.field as usize).copied().flatten())
        .ok_or_else(|| {
            format!(
                "field #{} of model `{}` is not an owned model list",
                w.field,
                m.adt_name(w.owner_adt)
            )
        })?;
    let name = format!("{}#list_owner", m.program().func(id).name);
    let mut cx = FnCx::compose_value(m, id, 0)?;
    cx.ret_slots = 1;
    cx.emit_model_handle(&w.owner)?;
    cx.ret()?;
    let f = cx.finish(name, id, SCOPED_STRINGS, 0)?;
    let owner_fn_idx = push(m, f)?;

    m.compose_routes.push((w.item, arg, 1));
    let depth = m.compose_binds.len();
    m.compose_binds.extend(w.bind.clone());
    let mut row = Vec::new();
    let built = w
        .body
        .iter()
        .try_for_each(|node| node_ops(m, id, node, &mut row));
    m.compose_binds.truncate(depth);
    m.compose_routes.pop();
    built?;
    row.push(BlueprintOp::End);
    let item_bp_idx = push_blueprints(m, vec![row])?;
    let var_arg_idx = u8::try_from(arg).map_err(|_| "compose argument out of range")?;
    ops.push(BlueprintOp::BindListWalk {
        owner_fn_idx,
        list,
        item_bp_idx,
        var_arg_idx,
    });
    Ok(())
}

/// A `walk`: the function giving its count, and the blueprint of a row,
/// whose index is the compose argument after those the compose forwards
/// and those of the walks around it.
fn walk_ops(m: &mut ModCx<'_>, id: FnId, w: &UiWalk, ops: &mut Vec<BlueprintOp>) -> R {
    if w.reactive && m.compose_widgets == 0 {
        return Err(format!(
            "a `walk $` of `{}` needs a widget around it in the compose's `ui!` tree, which keeps its rows",
            m.program().func(id).name
        ));
    }
    let forwarded: u16 = forwarded(m, id)?.iter().map(|(_, _, n)| n).sum();
    let outer: u16 = m.compose_routes.iter().map(|(_, _, n)| n).sum();
    let arg = forwarded + outer;
    if arg >= MAX_FORWARDED {
        return Err(format!(
            "a `walk` row takes its index as a compose argument: `{}` forwards {arg} of the {MAX_FORWARDED} already",
            m.program().func(id).name
        ));
    }
    let name = format!("{}#walk_count", m.program().func(id).name);
    let mut cx = FnCx::compose_value(m, id, 0)?;
    cx.ret_slots = 1;
    cx.expr_n(&w.count, 1)?;
    cx.ret()?;
    let f = cx.finish(name, id, SCOPED_STRINGS, 0)?;
    let count_fn_idx = push(m, f)?;
    m.compose_routes.push((w.index, arg, 1));
    let depth = m.compose_binds.len();
    m.compose_binds.extend(w.bind.clone());
    let mut row = Vec::new();
    let built = w
        .body
        .iter()
        .try_for_each(|node| node_ops(m, id, node, &mut row));
    m.compose_binds.truncate(depth);
    m.compose_routes.pop();
    built?;
    row.push(BlueprintOp::End);
    let item_bp_idx = push_blueprints(m, vec![row])?;
    let var_arg_idx = u8::try_from(arg).map_err(|_| "compose argument out of range")?;
    ops.push(if w.reactive {
        BlueprintOp::BindReactiveWalk {
            count_fn_idx,
            item_bp_idx,
            var_arg_idx,
        }
    } else {
        BlueprintOp::MountWalk {
            count_fn_idx,
            item_bp_idx,
            var_arg_idx,
        }
    });
    Ok(())
}

/// An `if` or `match`: its selector, and each arm a blueprint of its own;
/// the arms' blueprints are consecutive.
fn branch_ops(m: &mut ModCx<'_>, id: FnId, b: &UiBranches, ops: &mut Vec<BlueprintOp>) -> R {
    let select_fn = select_fn(m, id, &b.select)?;
    let mut arms = Vec::with_capacity(b.arms.len());
    for (arm, bind) in b.arms.iter().zip(&b.binds) {
        let depth = m.compose_binds.len();
        m.compose_binds.extend(bind.clone());
        let mut arm_ops = Vec::new();
        let built = arm
            .iter()
            .try_for_each(|node| node_ops(m, id, node, &mut arm_ops));
        m.compose_binds.truncate(depth);
        built?;
        arm_ops.push(BlueprintOp::End);
        arms.push(arm_ops);
    }
    let count = u8::try_from(arms.len()).map_err(|_| "an `if` has more than 255 arms")?;
    let first_bp = push_blueprints(m, arms)?;
    // Arms built from bindings are built anew from each value; the others
    // are built once and cached.
    ops.push(if b.reactive && b.binds.iter().any(Option::is_some) {
        BlueprintOp::RebuildBranch {
            select_fn,
            first_bp,
            count,
        }
    } else if b.reactive {
        BlueprintOp::BindBranches {
            select_fn,
            first_bp,
            count,
        }
    } else {
        BlueprintOp::MountBranch {
            select_fn,
            first_bp,
            count,
        }
    });
    Ok(())
}

/// `fn() -> i32`: the arm an `if` selects.
fn select_fn(m: &mut ModCx<'_>, id: FnId, select: &Expr) -> R<u16> {
    let name = format!("{}#select", m.program().func(id).name);
    let mut cx = FnCx::compose_value(m, id, 0)?;
    cx.ret_slots = 1;
    cx.expr_n(select, 1)?;
    cx.ret()?;
    let f = cx.finish(name, id, SCOPED_STRINGS, 0)?;
    push(m, f)
}

/// Append `blueprints` to the module; the index of the first.
fn push_blueprints(m: &mut ModCx<'_>, blueprints: Vec<Vec<BlueprintOp>>) -> R<u16> {
    let first =
        u16::try_from(m.module.blueprints.len()).map_err(|_| "more than 65535 blueprints")?;
    m.module.blueprints.extend(blueprints);
    Ok(first)
}

fn widget_ops(m: &mut ModCx<'_>, id: FnId, w: &WidgetNode, ops: &mut Vec<BlueprintOp>) -> R {
    let fn_idx = spawn_fn(m, id, w)?;
    ops.push(BlueprintOp::SpawnNative { fn_idx });
    if let Some(name) = &w.bundle_image_src {
        let sidx = m.intern_str(name)?;
        let const_idx = m.pool(crate::codegen::ConstSlot::Str(sidx))?;
        ops.push(BlueprintOp::SetConstProp {
            prop_id: mirui_schema::prop::PropId::ImageSource as u16,
            const_idx,
        });
    }
    // Its `[..]` components of the module, which the native expansion
    // inserts as it builds the widget.
    for (adt, value) in &w.components {
        let type_id = m.component_id(*adt)?;
        let init_fn_idx = component_fn(m, id, *adt, type_id, value)?;
        ops.push(BlueprintOp::AttachLocalComponent {
            type_id,
            init_fn_idx,
        });
    }
    // A `class: $ ..` binding first, then static values and the `$`
    // effects, as the native expansion applies them.
    if let Some(bind) = &w.class_bind {
        let fn_idx = effect_fn(m, id, "class", w.entity, bind)?;
        ops.push(BlueprintOp::BindNativeProp {
            fn_idx,
            role: mirui_schema::prop::PropertyEffectRole::Display,
        });
    }
    if let Some(bind) = &w.style_bind {
        let (fn_idx, state_slots) = style_fn(m, id, w.entity, bind)?;
        ops.push(BlueprintOp::BindStatefulProp {
            fn_idx,
            role: mirui_schema::prop::PropertyEffectRole::Display,
            state_slots,
        });
    }
    for prop in w
        .props
        .iter()
        .filter(|p| !p.reactive && p.layout.is_empty())
    {
        let fn_idx = prop_fn(m, id, w.entity, prop)?;
        ops.push(BlueprintOp::SetNativeProp { fn_idx });
    }
    if let Some(bind) = &w.text_bind {
        let fn_idx = effect_fn(m, id, "text", w.entity, bind)?;
        ops.push(BlueprintOp::BindNativeProp {
            fn_idx,
            role: mirui_schema::prop::PropertyEffectRole::Display,
        });
    }
    for prop in w.props.iter().filter(|p| p.reactive) {
        let role = match &prop.apply {
            PropApply::Call(role) => *role,
            PropApply::Prop(apply) => match apply.item {
                CallableRef::PropApply { prop, .. } | CallableRef::CommonPropApply(prop) => {
                    prop.effect_role
                }
                _ => return Err("a bound value is not applied through a prop".into()),
            },
            PropApply::ResponsiveCall => {
                return Err("a layout-responsive call cannot be a reactive effect".into());
            }
        };
        let fn_idx = prop_fn(m, id, w.entity, prop)?;
        ops.push(BlueprintOp::BindNativeProp { fn_idx, role });
    }
    for prop in w.props.iter().filter(|p| !p.layout.is_empty()) {
        ops.push(layout_prop_op(m, id, w.entity, prop)?);
    }
    // Event handlers after the bindings, as the native expansion installs
    // them.
    for event in &w.events {
        ops.push(event_op(m, id, event)?);
    }
    m.compose_widgets += 1;
    let built = (|| {
        if let Some(pages) = &w.pages {
            let (event_id, fn_idx) = page_fn(m, id, pages)?;
            ops.push(BlueprintOp::BindEvent {
                event_id,
                fn_idx,
                captures: None,
            });
        }
        w.children
            .iter()
            .try_for_each(|child| node_ops(m, id, child, ops))
    })();
    m.compose_widgets -= 1;
    built?;
    ops.push(BlueprintOp::PopWidget);
    Ok(())
}

/// `fn(parent) -> Entity`: the widget's build, the described native calls
/// that spawn it, set it up and attach it to the parent.
fn spawn_fn(m: &mut ModCx<'_>, id: FnId, w: &WidgetNode) -> R<u16> {
    let name = format!("{}#spawn", m.program().func(id).name);
    let mut cx = FnCx::compose_value(m, id, 1)?;
    cx.ret_slots = 1;
    cx.load_local(0, 1)?;
    let (parent, _) = cx.local(w.parent)?;
    cx.store_local(parent, 1)?;
    for step in &w.build {
        let n = cx.slots(&step.ty)?;
        cx.expr_n(step, n)?;
        cx.pop_slots(u32::from(n))?;
    }
    let (entity, _) = cx.local(w.entity)?;
    cx.load_local(entity, 1)?;
    cx.ret()?;
    let f = cx.finish(name, id, SCOPED_STRINGS, 1)?;
    push(m, f)
}

/// `fn(widget)`: write `value`, a `#[component]` struct of the module, into
/// the component the blueprint attached to the widget, slot by slot.
fn component_fn(
    m: &mut ModCx<'_>,
    id: FnId,
    adt: miril::hir::DefId,
    type_id: u16,
    value: &Expr,
) -> R<u16> {
    let name = format!("{}#component", m.program().func(id).name);
    let mut cx = FnCx::compose_value(m, id, 1)?;
    store_component(&mut cx, adt, type_id, value)?;
    cx.ret()?;
    let f = cx.finish(name, id, SCOPED_STRINGS, 1)?;
    push(m, f)
}

fn store_component(cx: &mut FnCx<'_, '_>, adt: miril::hir::DefId, type_id: u16, value: &Expr) -> R {
    let n = u16::from(cx.one_slot_fields(adt, "component")?);
    cx.expr_n(value, n)?;
    let temp = cx.alloc_temp(n)?;
    cx.store_local(temp, n)?;
    for j in 0..n {
        cx.load_local(0, 1)?;
        cx.load_local(temp + j, 1)?;
        let field = u8::try_from(j).map_err(|_| "component field index")?;
        cx.emit(Inst::new(Op::LocalCompStoreField, field, type_id), 2, 0)?;
    }
    Ok(())
}

/// Deferred commands are allowed to target existing widgets. Keep a direct
/// rule per edge, but share each closed initializer across the whole module.
pub(in crate::codegen) fn command_requirements(
    m: &mut ModCx<'_>,
    rules: &[(FnId, &miril::thir::CommandRequirement)],
) -> R {
    use std::collections::{HashMap, HashSet, hash_map::Entry};
    let mut compiled = HashMap::new();
    let mut edges = HashSet::new();
    for &(id, rule) in rules {
        if !edges.insert((rule.source, rule.target)) {
            continue;
        }
        let source = m.component_id(rule.source)?;
        let target = m.query_comp_operand(rule.target, rule.default.span)?;
        let init_fn_idx = match compiled.entry(rule.target) {
            Entry::Occupied(e) => *e.get(),
            Entry::Vacant(e) => *e.insert(command_default(m, id, rule)?),
        };
        m.module.component_requirements.push((
            source,
            mirvm::format::ComponentRequirement {
                target,
                init_fn_idx,
            },
        ));
    }
    Ok(())
}

fn command_default(m: &mut ModCx<'_>, id: FnId, rule: &miril::thir::CommandRequirement) -> R<u16> {
    use miril::thir::CompRef;
    let value = &rule.default;
    let mut cx = FnCx::bare(m, 1, 0);
    let name = match rule.target {
        CompRef::Local(adt) => {
            let type_id = cx.m.component_id(adt)?;
            store_component(&mut cx, adt, type_id, value)?;
            cx.m.adt_name(adt).to_string()
        }
        CompRef::Native(c) => {
            let n = cx.slots(&value.ty)?;
            let args = n.checked_add(1).ok_or("native component is too large")?;
            cx.load_local(0, 1)?;
            cx.expr_n(value, n)?;
            let import = cx.m.import(
                c.namespace,
                c.id + c.desc.attach_offset(),
                args,
                0,
                value.span,
            )?;
            cx.emit(Inst::new(Op::NativeCall, 0, import), u32::from(args), 0)?;
            format!("{}::{}", c.namespace, c.desc.name)
        }
    };
    cx.ret()?;
    let f = cx.finish(format!("{name}#required"), id, SCOPED_STRINGS, 1)?;
    push(m, f)
}

/// `fn(widget, mode)`: the run of a `class: $ ..` or text binding, `bind`
/// with the widget as `entity`.
fn effect_fn(m: &mut ModCx<'_>, id: FnId, suffix: &str, entity: LocalId, bind: &Expr) -> R<u16> {
    let name = format!("{}#{suffix}", m.program().func(id).name);
    let mut cx = FnCx::compose_value(m, id, 2)?;
    cx.load_local(0, 1)?;
    let (off, _) = cx.local(entity)?;
    cx.store_local(off, 1)?;
    let n = cx.slots(&bind.ty)?;
    cx.expr_n(bind, n)?;
    cx.pop_slots(u32::from(n))?;
    cx.ret()?;
    let f = cx.finish(name, id, SCOPED_STRINGS, 2)?;
    push(m, f)
}

/// `fn(widget, mode, applied) -> applied`: the run of a `style: $ ..`
/// binding, the fields it applied kept as the binding's state.
fn style_fn(m: &mut ModCx<'_>, id: FnId, entity: LocalId, bind: &StyleBind) -> R<(u16, u8)> {
    let name = format!("{}#style", m.program().func(id).name);
    let mask = m.slots(&bind.apply.ty)?;
    let mut cx = FnCx::compose_value(m, id, 2 + mask)?;
    cx.ret_slots = mask;
    cx.load_local(0, 1)?;
    let (off, _) = cx.local(entity)?;
    cx.store_local(off, 1)?;
    cx.load_local(1, 1)?;
    cx.push_u32(PropMode::BindInitial as u32)?;
    cx.emit(ops::cmp(CmpOp::Eq, NumKind::U32), 2, 1)?;
    let (off, _) = cx.local(bind.initial)?;
    cx.store_local(off, 1)?;
    cx.load_local(2, mask)?;
    let (off, _) = cx.local(bind.applied)?;
    cx.store_local(off, mask)?;
    cx.expr_n(&bind.apply, mask)?;
    cx.ret()?;
    let f = cx.finish(name, id, SCOPED_STRINGS, 2 + mask)?;
    let state = u8::try_from(mask).map_err(|_| "a style binding keeps more than 255 slots")?;
    Ok((push(m, f)?, state))
}

/// Apply one value to the widget through the prop's apply callable:
/// `fn(widget)` setting a static value, or `fn(widget, mode)` the effect
/// of a `$` value runs with its bind mode.
fn prop_fn(m: &mut ModCx<'_>, id: FnId, entity: LocalId, prop: &UiProp) -> R<u16> {
    let bound = prop.reactive;
    let (suffix, params) = if bound { ("bind", 2) } else { ("prop", 1) };
    let name = format!("{}#{suffix}", m.program().func(id).name);
    let mut cx = FnCx::compose_value(m, id, params)?;
    let apply = match &prop.apply {
        PropApply::Prop(apply) => apply,
        // The value makes the call, on the widget it is given.
        PropApply::Call(_) => {
            cx.load_local(0, 1)?;
            let (off, _) = cx.local(entity)?;
            cx.store_local(off, 1)?;
            cx.expr_n(&prop.value, 0)?;
            cx.ret()?;
            let f = cx.finish(name, id, SCOPED_STRINGS, params)?;
            return push(m, f);
        }
        PropApply::ResponsiveCall => {
            return Err("a layout-responsive call must compile through `layout_prop_op`".into());
        }
    };
    cx.load_local(0, 1)?;
    let n = cx.slots(&prop.value.ty)?;
    cx.expr_n(&prop.value, n)?;
    if bound {
        cx.load_local(1, 1)?;
    } else {
        cx.push_u32(PropMode::Initialize as u32)?;
    }
    let args = 2 + n;
    let import = cx.m.import(apply.namespace, apply.id, args, 0, prop.span)?;
    cx.emit(Inst::new(Op::NativeCall, 0, import), u32::from(args), 0)?;
    cx.ret()?;
    let f = cx.finish(name, id, SCOPED_STRINGS, params)?;
    push(m, f)
}

/// A `@` value in the widget's layout binding: `fn(widget) -> bool` reads
/// the sizes into their locals, applies the value through the prop's apply
/// callable (or executes a responsive call returning `bool`) and returns
/// whether it changed the widget.
fn layout_prop_op(m: &mut ModCx<'_>, id: FnId, entity: LocalId, prop: &UiProp) -> R<BlueprintOp> {
    let dep_count = prop.layout.len();
    if dep_count > 4 {
        return Err(format!(
            "a `@` value reads at most 4 layout sizes, not {dep_count}"
        ));
    }
    let mut dep_axes = [0u8; 4];
    let mut dep_named_strs = [mirvm::format::LAYOUT_DEP_SELF; 4];
    for (i, dep) in prop.layout.iter().enumerate() {
        dep_axes[i] = u8::from(dep.height);
        dep_named_strs[i] = match &dep.source {
            miril::thir::LayoutDepSource::SelfNode => mirvm::format::LAYOUT_DEP_SELF,
            miril::thir::LayoutDepSource::Parent => mirvm::format::LAYOUT_DEP_PARENT,
            miril::thir::LayoutDepSource::Named(named) => m.intern_str(named)?,
        };
    }
    let name = format!("{}#layout", m.program().func(id).name);
    let mut cx = FnCx::compose_value(m, id, 1)?;
    cx.ret_slots = 1;
    for (i, dep) in prop.layout.iter().enumerate() {
        let index = u8::try_from(i).map_err(|_| "layout value out of range")?;
        cx.emit(Inst::new(Op::LoadLayoutValue, index, 0), 0, 1)?;
        let (off, _) = cx.local(dep.local)?;
        cx.store_local(off, 1)?;
    }
    match &prop.apply {
        PropApply::Prop(apply) => {
            cx.load_local(0, 1)?;
            let n = cx.slots(&prop.value.ty)?;
            cx.expr_n(&prop.value, n)?;
            cx.push_u32(PropMode::Set as u32)?;
            let args = 2 + n;
            let import = cx.m.import(apply.namespace, apply.id, args, 1, prop.span)?;
            cx.emit(Inst::new(Op::NativeCall, 0, import), u32::from(args), 1)?;
        }
        PropApply::ResponsiveCall => {
            cx.load_local(0, 1)?;
            let (off, _) = cx.local(entity)?;
            cx.store_local(off, 1)?;
            cx.expr_n(&prop.value, 1)?;
        }
        PropApply::Call(_) => {
            return Err("a `@` value is applied through a prop or responsive call".into());
        }
    }
    cx.ret()?;
    let f = cx.finish(name, id, SCOPED_STRINGS, 1)?;
    Ok(BlueprintOp::BindNativeLayoutProp {
        fn_idx: push(m, f)?,
        dep_count: dep_count as u8,
        dep_axes,
        dep_named_strs,
    })
}

/// `fn(parent) -> Entity`, the `CreatePage` or described construction
/// (`CreateCell`) handler of a widget: it mounts the subtree blueprint under
/// the root it is given, forwarding the compose's arguments and, after them,
/// the route or event payload.
fn page_fn(m: &mut ModCx<'_>, id: FnId, pages: &PageBuild) -> R<(u16, u16)> {
    let forwarded: u16 = forwarded(m, id)?.iter().map(|(_, _, n)| n).sum();
    let outer: u16 = m.compose_routes.iter().map(|(_, _, n)| n).sum();
    let base = forwarded + outer;
    let route_ty = &m.program().func(id).body.locals[pages.route.0 as usize].ty;
    let route = m.slots(route_ty)?;
    if matches!(pages.kind, miril::thir::ConstructionKind::CreatePage)
        && route > mirui::api::MAX_ERASED_SLOTS
    {
        return Err(format!(
            "a page route takes at most {} slots, `{route_ty}` takes {route}",
            mirui::api::MAX_ERASED_SLOTS
        ));
    }
    let args = base + route;
    if args > MAX_FORWARDED {
        return Err(format!(
            "pages take at most {MAX_FORWARDED} argument slots with their route, `{}` forwards {base}",
            m.program().func(id).name
        ));
    }
    m.compose_routes.push((pages.route, base, route));
    let depth = m.compose_binds.len();
    m.compose_binds.extend(pages.binds.clone());
    let mut ops = Vec::new();
    let built = pages
        .nodes
        .iter()
        .try_for_each(|node| node_ops(m, id, node, &mut ops));
    m.compose_binds.truncate(depth);
    m.compose_routes.pop();
    built?;
    ops.push(BlueprintOp::End);
    let bp = push_blueprints(m, vec![ops])?;
    let name = format!("{}#page", m.program().func(id).name);
    // The root, then the arguments `MountBlueprint` forwards.
    let mut cx = FnCx::compose_frame(m, id, 1 + args)?;
    for i in 0..base {
        let index = u8::try_from(i).map_err(|_| "compose argument out of range")?;
        cx.emit(Inst::new(Op::LoadComposeArg, index, 0), 0, 1)?;
        cx.store_local(1 + i, 1)?;
    }
    let event_id = match &pages.kind {
        miril::thir::ConstructionKind::CreatePage => {
            // The route's slots are the event's payload, fields 5 onwards.
            for k in 0..route {
                let field = u8::try_from(5 + k).map_err(|_| "route slot out of range")?;
                cx.emit(Inst::new(Op::LoadEventField, field, 0), 0, 1)?;
            }
            mirui_schema::event::EventId::CreatePage as u16
        }
        miril::thir::ConstructionKind::Described { bind, payload } => {
            let payload_imp =
                cx.m.import(payload.namespace, payload.id, 0, route, pages.span)?;
            cx.emit(
                Inst::new(Op::NativeCall, 0, payload_imp),
                0,
                u32::from(route),
            )?;
            let bind_imp = cx.m.import(bind.namespace, bind.id, 1, 0, pages.span)?;
            ModuleEventSchema::NATIVE_BIND_BASE
                .checked_add(bind_imp)
                .filter(|&e| e < ModuleEventSchema::BIND_BASE)
                .ok_or("too many native event bindings")?
        }
    };
    cx.store_local(1 + base, route)?;
    cx.load_local(0, 1)?;
    cx.emit(Inst::new(Op::MountBlueprint, args as u8, bp), 1, 1)?;
    cx.ret_slots = 1;
    cx.ret()?;
    let f = cx.finish(name, id, SCOPED_STRINGS, 1)?;
    Ok((event_id, push(m, f)?))
}

/// `BindEvent` of a described event: its binding callable installs a
/// handler function, with installation arguments that capture functions
/// evaluate once. A typed `#[event]` function is called with its
/// arguments; an inline body runs in the compose's frame with the
/// compose's forwarded parameters as its captures.
fn event_op(m: &mut ModCx<'_>, id: FnId, event: &UiEvent) -> R<BlueprintOp> {
    let mut functions = [0u16; 4];
    // Captures beyond four one-slot values go into one capture record the
    // handler takes as its parameters.
    let mut record = None;
    let (fn_idx, count) = match &event.handler {
        UiHandler::Fn { handler, args } => {
            let slots = args
                .iter()
                .map(|a| capture_slots(m, a))
                .collect::<R<Vec<_>>>()?;
            if args.len() <= functions.len() && slots.iter().all(|&n| n == 1) {
                for (arg, slot) in args.iter().zip(&mut functions) {
                    *slot = capture_fn(m, id, arg)?;
                }
                (handler_fn(m, id, *handler, None)?, args.len())
            } else {
                let total = slots.iter().sum::<u16>();
                record = Some((args_record_fn(m, id, args, total)?, total));
                (handler_fn(m, id, *handler, Some(&slots))?, 0)
            }
        }
        UiHandler::Inline(body) => {
            let mut used = std::collections::BTreeSet::new();
            crate::codegen::walk_expr(body, &mut |x| {
                if let ExprKind::Local(l) = x.kind {
                    used.insert(l);
                }
            });
            let forwarded: Vec<(LocalId, u16, u16)> = forwarded(m, id)?
                .into_iter()
                .filter(|(l, _, _)| used.contains(l))
                .collect();
            let routes: Vec<(LocalId, u16, u16)> = m
                .compose_routes
                .iter()
                .copied()
                .filter(|(l, _, _)| used.contains(l))
                .collect();
            let bound: Vec<LocalId> = bound_locals(m, id)
                .into_iter()
                .filter(|l| used.contains(l))
                .collect();
            let count = forwarded.len() + routes.len() + bound.len();
            let bound_slots = bound
                .iter()
                .map(|l| m.slots(&m.program().func(id).body.locals[l.0 as usize].ty))
                .collect::<R<Vec<_>>>()?;
            let one_slot = bound_slots
                .iter()
                .copied()
                .chain(forwarded.iter().map(|(_, _, n)| *n))
                .chain(routes.iter().map(|(_, _, n)| *n))
                .all(|n| n == 1);
            if count <= functions.len() && one_slot {
                let mut slot_idx = 0;
                let mut kept = Vec::with_capacity(count);
                for &(local, arg, _) in &forwarded {
                    functions[slot_idx] = forward_fn(m, id, arg)?;
                    kept.push(local);
                    slot_idx += 1;
                }
                for &(local, arg, _) in &routes {
                    functions[slot_idx] = forward_fn(m, id, arg)?;
                    kept.push(local);
                    slot_idx += 1;
                }
                for &local in &bound {
                    functions[slot_idx] = binding_fn(m, id, local)?;
                    kept.push(local);
                    slot_idx += 1;
                }
                (inline_fn(m, id, body, &kept)?, count)
            } else {
                let kept: Vec<(LocalId, u16)> = forwarded
                    .iter()
                    .map(|(l, _, n)| (*l, *n))
                    .chain(routes.iter().map(|(l, _, n)| (*l, *n)))
                    .chain(bound.iter().copied().zip(bound_slots))
                    .collect();
                let total = kept.iter().map(|(_, n)| n).sum::<u16>();
                record = Some((locals_record_fn(m, id, &kept, total)?, total));
                (inline_record_fn(m, id, body, &kept, total)?, 0)
            }
        }
    };
    if event.options.len() > mirui_schema::api::MAX_EVENT_OPTION_SLOTS {
        return Err("an event takes at most eight option arguments".into());
    }
    let mut captures = EventCaptures::new(event.deferred, count as u8, functions);
    if let Some((record_fn, slots)) = record {
        captures.record_fn = record_fn;
        captures.record_slots = u8::try_from(slots)
            .ok()
            .filter(|&n| n <= mirvm::format::MAX_EVENT_RECORD_SLOTS)
            .ok_or("an event handler keeps at most 64 slots of captures")?;
    }
    captures.option_count = event.options.len() as u8;
    for (arg, slot) in event.options.iter().zip(&mut captures.options) {
        *slot = capture_fn(m, id, arg)?;
    }
    let event_id = match &event.bind {
        UiBind::Native(bind) => {
            let params = 1 + u16::from(captures.option_count);
            let import = m.import(bind.namespace, bind.id, params, 0, event.span)?;
            ModuleEventSchema::NATIVE_BIND_BASE
                .checked_add(import)
                .filter(|&e| e < ModuleEventSchema::BIND_BASE)
                .ok_or("too many native imports for an event binding")?
        }
        UiBind::Module(adt) => ModuleEventSchema::BIND_BASE
            .checked_add(m.event_index(*adt)?)
            .ok_or("too many module events for an event binding")?,
    };
    Ok(BlueprintOp::BindEvent {
        event_id,
        fn_idx,
        captures: Some(captures),
    })
}

/// `fn() -> value`: compose argument `arg`, kept for an inline handler.
fn forward_fn(m: &mut ModCx<'_>, id: FnId, arg: u16) -> R<u16> {
    let name = format!("{}#capture", m.program().func(id).name);
    let arg = u8::try_from(arg).map_err(|_| "compose argument out of range")?;
    let mut cx = FnCx::bare(m, 0, 1);
    cx.emit(Inst::new(Op::LoadComposeArg, arg, 0), 0, 1)?;
    cx.ret()?;
    let f = cx.finish(name, id, SCOPED_STRINGS, 0)?;
    push(m, f)
}

/// Whether `ty` is a handle to a singleton module or host model (reached
/// statically or via `CallableRef::ModelSingleton`, never stored in a compose
/// argument or capture slot).
fn is_model_handle(m: &ModCx<'_>, ty: &Ty) -> bool {
    if host_singleton_of(ty).is_some() {
        return true;
    }
    let Ty::Ref(_, inner) = ty else {
        return false;
    };
    let mut inner: &Ty = inner;
    while let Ty::Ref(_, i) = inner {
        inner = i;
    }
    matches!(inner, Ty::Adt(adt) if m.model_slots(*adt).is_some_and(|s| !s.dynamic))
}

/// The non-model locals the `match` arms, `CreatePage` closures, or
/// recomputed pure `let` statements around the blueprint being built bind.
fn bound_locals(m: &ModCx<'_>, id: FnId) -> Vec<LocalId> {
    let locals = &m.program().func(id).body.locals;
    let mut out = Vec::new();
    if let Ok((_, recomputed)) = forwarded_plan(m, id) {
        for stmt in recomputed {
            if let miril::thir::Stmt::Let { pat, .. } = stmt {
                out.extend(
                    pat.bindings()
                        .into_iter()
                        .filter(|l| !is_model_handle(m, &locals[l.0 as usize].ty)),
                );
            }
        }
    }
    for bind in &m.compose_binds {
        let miril::thir::ExprKind::Block(block) = &bind.kind else {
            continue;
        };
        for stmt in &block.stmts {
            if let miril::thir::Stmt::Let { pat, .. } = stmt {
                out.extend(
                    pat.bindings()
                        .into_iter()
                        .filter(|l| !is_model_handle(m, &locals[l.0 as usize].ty)),
                );
            }
        }
    }
    out
}

/// `fn() -> value`: the value a `match` arm binds to `local`, kept for an
/// inline handler.
fn binding_fn(m: &mut ModCx<'_>, id: FnId, local: LocalId) -> R<u16> {
    let name = format!("{}#capture", m.program().func(id).name);
    let mut cx = FnCx::compose_value(m, id, 0)?;
    cx.ret_slots = 1;
    // One slot: the handler keeps only one-slot values.
    let (off, _) = cx.local(local)?;
    cx.load_local(off, 1)?;
    cx.ret()?;
    let f = cx.finish(name, id, SCOPED_STRINGS, 0)?;
    push(m, f)
}

/// The function an inline handler runs: its one-slot captures loaded from
/// compose arguments `0..kept.len()` into the compose's locals, then the
/// body, whose value it returns.
fn inline_fn(m: &mut ModCx<'_>, id: FnId, body: &Expr, kept: &[LocalId]) -> R<u16> {
    // The bindings come from the captures, not from matching again; a
    // handler reads no animated signal.
    let binds = std::mem::take(&mut m.compose_binds);
    let animated = std::mem::take(&mut m.compose_animated);
    let f = inline_body(m, id, body, kept);
    m.compose_binds = binds;
    m.compose_animated = animated;
    push(m, f?)
}

fn inline_body(m: &mut ModCx<'_>, id: FnId, body: &Expr, kept: &[LocalId]) -> R<CodegenFn> {
    let name = format!("{}#on", m.program().func(id).name);
    let mut used = std::collections::BTreeSet::new();
    crate::codegen::walk_expr(body, &mut |x| {
        if let ExprKind::Local(l) = x.kind {
            used.insert(l);
        }
    });
    let mut cx = FnCx::compose_frame(m, id, 0)?;
    for (k, local) in kept.iter().enumerate() {
        let index = u8::try_from(k).map_err(|_| "compose argument out of range")?;
        cx.emit(Inst::new(Op::LoadComposeArg, index, 0), 0, 1)?;
        let (off, _) = cx.local(*local)?;
        cx.store_local(off, 1)?;
    }
    cx.load_host_singletons(id, Some(&used))?;
    // A bubbling event's `bool` decides it.
    cx.ret_slots = cx.slots(&body.ty)?;
    cx.expr_n(body, cx.ret_slots)?;
    cx.ret()?;
    cx.finish(name, id, FunctionFlags::EVENT.0 | SCOPED_STRINGS, 0)
}

/// The slots of installation argument `arg`: a model's binding is one.
fn capture_slots(m: &ModCx<'_>, arg: &Expr) -> R<u16> {
    match &arg.ty {
        Ty::Ref(_, inner) if matches!(**inner, Ty::Adt(adt) if m.model_slots(adt).is_some()) => {
            Ok(1)
        }
        t => m.slots(t),
    }
}

/// `fn() -> record`: the installation arguments of a handler, in order,
/// `total` slots, evaluated once at mount.
fn args_record_fn(m: &mut ModCx<'_>, id: FnId, args: &[Expr], total: u16) -> R<u16> {
    let name = format!("{}#capture", m.program().func(id).name);
    let mut cx = FnCx::compose_value(m, id, 0)?;
    cx.ret_slots = total;
    for arg in args {
        if cx.model_of(arg).is_some() {
            cx.emit_model_handle(arg)?;
        } else if let ExprKind::Ref(_, inner) = &arg.kind
            && matches!(inner.ty, Ty::Model(_))
        {
            cx.expr_n(inner, 1)?;
        } else {
            let n = cx.slots(&arg.ty)?;
            cx.expr_n(arg, n)?;
        }
    }
    cx.ret()?;
    let f = cx.finish(name, id, SCOPED_STRINGS, 0)?;
    push(m, f)
}

/// `fn() -> record`: the values of the compose's `kept` locals (its
/// forwarded parameters, then the bindings of the arms around), `total`
/// slots, evaluated once at mount for an inline handler.
fn locals_record_fn(m: &mut ModCx<'_>, id: FnId, kept: &[(LocalId, u16)], total: u16) -> R<u16> {
    let name = format!("{}#capture", m.program().func(id).name);
    let mut cx = FnCx::compose_value(m, id, 0)?;
    cx.ret_slots = total;
    for &(local, n) in kept {
        let (off, _) = cx.local(local)?;
        cx.load_local(off, n)?;
    }
    cx.ret()?;
    let f = cx.finish(name, id, SCOPED_STRINGS, 0)?;
    push(m, f)
}

/// The function an inline handler with a capture record runs: the record,
/// its `total` parameter slots, stored back into the `kept` locals, then
/// the body, whose value it returns.
fn inline_record_fn(
    m: &mut ModCx<'_>,
    id: FnId,
    body: &Expr,
    kept: &[(LocalId, u16)],
    total: u16,
) -> R<u16> {
    let binds = std::mem::take(&mut m.compose_binds);
    let animated = std::mem::take(&mut m.compose_animated);
    let f = (|| {
        let name = format!("{}#on", m.program().func(id).name);
        let mut used = std::collections::BTreeSet::new();
        crate::codegen::walk_expr(body, &mut |x| {
            if let ExprKind::Local(l) = x.kind {
                used.insert(l);
            }
        });
        let mut cx = FnCx::compose_frame(m, id, total)?;
        let mut param = 0u16;
        for &(local, n) in kept {
            cx.load_local(param, n)?;
            let (off, _) = cx.local(local)?;
            cx.store_local(off, n)?;
            param += n;
        }
        cx.load_host_singletons(id, Some(&used))?;
        cx.ret_slots = cx.slots(&body.ty)?;
        cx.expr_n(body, cx.ret_slots)?;
        cx.ret()?;
        cx.finish(name, id, FunctionFlags::EVENT.0 | SCOPED_STRINGS, total)
    })();
    m.compose_binds = binds;
    m.compose_animated = animated;
    push(m, f?)
}

/// `fn() -> value`: one installation argument; a model is passed as the
/// module model's binding.
fn capture_fn(m: &mut ModCx<'_>, id: FnId, arg: &Expr) -> R<u16> {
    let name = format!("{}#capture", m.program().func(id).name);
    let mut cx = FnCx::compose_value(m, id, 0)?;
    cx.ret_slots = 1;
    if cx.model_of(arg).is_some() {
        cx.emit_model_handle(arg)?;
    } else if let ExprKind::Ref(_, inner) = &arg.kind
        && matches!(inner.ty, Ty::Model(_))
    {
        cx.expr_n(inner, 1)?;
    } else {
        cx.expr_n(arg, 1)?;
    }
    cx.ret()?;
    let f = cx.finish(name, id, SCOPED_STRINGS, 0)?;
    push(m, f)
}

/// The function an event runs: the typed handler called with the captured
/// installation arguments and, for its `entity!()`, the widget. A `bool`
/// handler's result is returned: on a bubbling route it decides whether the
/// event is consumed, as a native `bool` callback's does.
/// With a capture `record` (the slots of each installation argument), the
/// arguments are the function's parameters rather than compose arguments.
fn handler_fn(m: &mut ModCx<'_>, id: FnId, handler: FnId, record: Option<&[u16]>) -> R<u16> {
    let name = format!("{}#on", m.program().func(id).name);
    let params = m.program().func(handler).params.clone();
    let rets = u16::from(m.program().func(handler).ret == Ty::Bool);
    let target = m.fn_index(handler)?;
    let param_slots = record.map_or(0, |slots| slots.iter().sum());
    let mut cx = FnCx::bare(m, param_slots, rets);
    let mut arg = 0usize;
    let mut slot = 0u16;
    let mut pushed = 0u32;
    for t in &params {
        if is_entity(t) {
            cx.emit(Inst::op(Op::ReadSelfEntity), 0, 1)?;
            pushed += 1;
        } else {
            let needs_model_ref = matches!(t, Ty::Ref(_, inner) if matches!(**inner, Ty::Model(_)));
            if let Some(slots) = record {
                let n = slots[arg];
                cx.load_local(slot, n)?;
                slot += n;
                arg += 1;
                if needs_model_ref {
                    let tmp = cx.alloc_temp(1)?;
                    cx.store_local(tmp, 1)?;
                    cx.place_ref(super::Place::Local(tmp))?;
                    pushed += 1;
                } else {
                    pushed += u32::from(n);
                }
            } else {
                let index = u8::try_from(arg).map_err(|_| "too many handler parameters")?;
                cx.emit(Inst::new(Op::LoadComposeArg, index, 0), 0, 1)?;
                arg += 1;
                if needs_model_ref {
                    let tmp = cx.alloc_temp(1)?;
                    cx.store_local(tmp, 1)?;
                    cx.place_ref(super::Place::Local(tmp))?;
                }
                pushed += 1;
            }
        }
    }
    cx.emit(Inst::new(Op::CallN, 0, target), pushed, u32::from(rets))?;
    cx.ret()?;
    let f = cx.finish(
        name,
        id,
        FunctionFlags::EVENT.0 | SCOPED_STRINGS,
        param_slots,
    )?;
    push(m, f)
}

fn is_entity(t: &Ty) -> bool {
    matches!(t, Ty::Extern(x) if x.namespace == "mirui" && x.desc.name == "Entity")
}

fn push(m: &mut ModCx<'_>, f: CodegenFn) -> R<u16> {
    let index = u16::try_from(m.module.functions.len()).map_err(|_| "more than 65535 functions")?;
    m.module.functions.push(f);
    Ok(index)
}

impl<'m, 'p> FnCx<'m, 'p> {
    /// A function with `params` parameter slots and none of a THIR body's
    /// locals.
    fn bare(m: &'m mut ModCx<'p>, params: u16, ret_slots: u16) -> Self {
        FnCx {
            site: Default::default(),
            m,
            code: Vec::new(),
            depth: 0,
            max_depth: 0,
            local_off: Default::default(),
            slot_ranges: Default::default(),
            next_local: std::cell::Cell::new(u32::from(params)),
            loops: Vec::new(),
            reachable: true,
            ret_slots,
            locals_ty: Vec::new(),
            model_self: None,
            has_mut_model_param: false,
            queries: 0,
            dyn_scratch: None,
            comp_writebacks: Vec::new(),
            can_writeback_comp_ref: false,
        }
    }

    /// A function with `params` parameter slots that evaluates expressions
    /// of compose `id`: its locals follow, and the forwarded parameters are
    /// loaded from the compose arguments.
    fn compose_value(m: &'m mut ModCx<'p>, id: FnId, params: u16) -> R<Self> {
        let (forwarded, recomputed) = forwarded_plan(m, id)?;
        let mut cx = Self::compose_frame(m, id, params)?;
        for (local, arg, n) in forwarded {
            for k in 0..n {
                let index = u8::try_from(arg + k).map_err(|_| "compose argument out of range")?;
                cx.emit(Inst::new(Op::LoadComposeArg, index, 0), 0, 1)?;
            }
            let (off, _) = cx.local(local)?;
            cx.store_local(off, n)?;
        }
        cx.load_host_singletons(id, None)?;
        for (local, arg, n) in cx.m.compose_routes.clone() {
            for k in 0..n {
                let index = u8::try_from(arg + k).map_err(|_| "compose argument out of range")?;
                cx.emit(Inst::new(Op::LoadComposeArg, index, 0), 0, 1)?;
            }
            let (off, _) = cx.local(local)?;
            cx.store_local(off, n)?;
        }
        for stmt in &recomputed {
            if let Stmt::Let {
                pat,
                init,
                otherwise,
                ..
            } = stmt
            {
                cx.let_stmt(pat, init.as_ref(), otherwise.as_deref())?;
            }
        }
        for bind in cx.m.compose_binds.clone() {
            cx.expr_n(&bind, 0)?;
        }
        Ok(cx)
    }

    /// Populate every host-singleton `model!` parameter of `id` (optionally
    /// restricted to `filter`) by invoking `CallableRef::ModelSingleton`.
    fn load_host_singletons(
        &mut self,
        id: FnId,
        filter: Option<&std::collections::BTreeSet<LocalId>>,
    ) -> R<()> {
        let singletons = host_singleton_params(self.m, id);
        if singletons.is_empty() {
            return Ok(());
        }
        let span = self.m.program().func(id).body.value.span;
        for (local, ns, desc) in singletons {
            if let Some(used) = filter
                && !used.contains(&local)
            {
                continue;
            }
            let Some(entry) = self
                .m
                .layout
                .catalog()
                .and_then(|cat| cat.find_model_singleton(ns, desc.name))
            else {
                return Err(format!(
                    "host singleton model `{ns}::{}` has no `ModelSingleton` callable",
                    desc.name
                ));
            };
            let local_id = entry.id.ok_or_else(|| {
                format!(
                    "host singleton model `{ns}::{}` is missing a callable ID",
                    desc.name
                )
            })?;
            let import = self.m.import(ns, local_id, 0, 1, span)?;
            self.emit(Inst::new(Op::NativeCall, 0, import), 0, 1)?;
            let (off, _) = self.local(local)?;
            self.store_local(off, 1)?;
        }
        Ok(())
    }

    /// A function with `params` parameter slots and the locals of compose
    /// `id` after them, none of them loaded yet. A local gets its slots when
    /// the function first uses it: each of a compose's functions uses few of
    /// its locals.
    fn compose_frame(m: &'m mut ModCx<'p>, id: FnId, params: u16) -> R<Self> {
        let body = &m.program().func(id).body;
        let local_off = vec![u16::MAX; body.locals.len()];
        let locals_ty = body.locals.iter().map(|l| l.ty.clone()).collect();
        Ok(FnCx {
            site: Default::default(),
            m,
            code: Vec::new(),
            depth: 0,
            max_depth: 0,
            local_off: std::cell::RefCell::new(local_off),
            slot_ranges: Default::default(),
            next_local: std::cell::Cell::new(u32::from(params)),
            loops: Vec::new(),
            reachable: true,
            ret_slots: 0,
            locals_ty,
            model_self: None,
            has_mut_model_param: false,
            queries: 0,
            dyn_scratch: None,
            comp_writebacks: Vec::new(),
            can_writeback_comp_ref: false,
        })
    }

    fn finish(mut self, name: String, source: FnId, flags: u16, param_slots: u16) -> R<CodegenFn> {
        let local_slots = u16::try_from(self.next_local.get())
            .map_err(|_| "more than 65535 local slots".to_string())?;
        let max_stack =
            u16::try_from(self.max_depth).map_err(|_| "operand stack too deep".to_string())?;
        super::super::peephole::optimize(
            &mut self.code,
            local_slots,
            param_slots,
            &self.slot_ranges.borrow(),
        );
        Ok(CodegenFn {
            name,
            source,
            flags,
            param_slots,
            ret_slots: self.ret_slots,
            local_slots,
            max_stack,
            code: self.code,
        })
    }
}
