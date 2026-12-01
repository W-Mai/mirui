//! Zero-allocation stack bytecode interpreter for `mirvm`.
//!
//! Execution state (`[Val; 64]` = 512 bytes, `[Val; 32]` locals, 8-slot `TempArena`)
//! lives strictly on the Rust call stack. Steady-state execution performs 0 heap allocations.

use mirui::ecs::{Entity, World};
use mirui::types::{Color, Fixed, Transform};
use mirui::ui::layout::Padding;
use mirui::ui::property::schema_dispatch::{DynamicPropValue, apply_prop};
use mirui_schema::prop::PropId;

use crate::error::VmError;
use crate::format::{FormatPart, Inst, MAX_LOCALS, MAX_STACK_DEPTH, ModuleView, Op};
use crate::model::ModelSlotId;
use crate::runtime::{ModuleId, VmRuntime};
use crate::val::{HandleKind, ScratchBuf, TempArena, TempValue, Val, ValTag};

pub const DEFAULT_FUEL: u32 = 4_096;
pub const MAX_CALL_DEPTH: usize = 16;

#[derive(Clone, Copy, Debug, Default)]
pub struct ExecContext {
    pub layout_values: [Fixed; 4],
    pub event_fields: [Val; 4],
    pub compose_args: [Val; 8],
    pub self_entity: Option<Entity>,
    pub default_model_slot: Option<ModelSlotId>,
}

struct Frame {
    stack: [Val; MAX_STACK_DEPTH],
    sp: usize,
    locals: [Val; MAX_LOCALS],
}

impl Frame {
    const fn new() -> Self {
        Self {
            stack: [Val::UNIT; MAX_STACK_DEPTH],
            sp: 0,
            locals: [Val::UNIT; MAX_LOCALS],
        }
    }

    #[inline(always)]
    fn push(&mut self, val: Val) -> Result<(), VmError> {
        if self.sp >= MAX_STACK_DEPTH {
            return Err(VmError::StackOverflow);
        }
        self.stack[self.sp] = val;
        self.sp += 1;
        Ok(())
    }

    #[inline(always)]
    fn pop(&mut self) -> Result<Val, VmError> {
        if self.sp == 0 {
            return Err(VmError::StackUnderflow);
        }
        self.sp -= 1;
        Ok(self.stack[self.sp])
    }

    #[inline(always)]
    fn peek(&self) -> Result<Val, VmError> {
        if self.sp == 0 {
            return Err(VmError::StackUnderflow);
        }
        Ok(self.stack[self.sp - 1])
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn exec_function(
    rt: &mut VmRuntime,
    world: &mut World,
    module_id: ModuleId,
    fn_idx: u16,
    args: &[Val],
    ctx: ExecContext,
    fuel: &mut u32,
    depth: usize,
) -> Result<Val, VmError> {
    if depth >= MAX_CALL_DEPTH {
        return Err(VmError::CallDepthExceeded);
    }

    let (hdr, code_start, code_len, module_bytes_rc) = {
        let loaded = rt.get_module(module_id).ok_or(VmError::ModuleNotFound)?;
        let view = loaded.view();
        let hdr = view.get_function(fn_idx).ok_or(VmError::FunctionNotFound)?;
        (
            hdr,
            hdr.code_offset as usize,
            hdr.code_len as usize,
            alloc::rc::Rc::clone(&loaded.mrvm_bytes),
        )
    };
    let view = crate::format::verify_module_unchecked_slice(&module_bytes_rc);
    let _ = (code_start, code_len);
    let code = view.function_code(hdr).ok_or(VmError::FunctionNotFound)?;
    let inst_count = code.len() / 4;

    let mut frame = Frame::new();
    for (idx, &arg) in args.iter().enumerate() {
        if idx >= MAX_LOCALS {
            return Err(VmError::InvalidLocal { index: idx as u8 });
        }
        frame.locals[idx] = arg;
    }

    let mut pc: usize = 0;
    while pc < inst_count {
        if *fuel == 0 {
            return Err(VmError::OutOfFuel);
        }
        *fuel -= 1;

        let off = pc * 4;
        let inst = Inst::from_bytes([code[off], code[off + 1], code[off + 2], code[off + 3]])
            .ok_or(VmError::TypeMismatch)?;
        pc += 1;

        match inst.op {
            Op::Nop => {}
            Op::PushConst => {
                let val = view.get_const(inst.imm).ok_or(VmError::TypeMismatch)?;
                frame.push(val)?;
            }
            Op::PushUnit => frame.push(Val::UNIT)?,
            Op::PushTrue => frame.push(Val::bool(true))?,
            Op::PushFalse => frame.push(Val::bool(false))?,
            Op::PushSmallI32 => frame.push(Val::i32(i32::from(inst.imm as i16)))?,
            Op::Pop => {
                let _ = frame.pop()?;
            }
            Op::Dup => {
                let top = frame.peek()?;
                frame.push(top)?;
            }
            Op::LoadLocal => {
                let idx = usize::from(inst.aux);
                if idx >= MAX_LOCALS {
                    return Err(VmError::InvalidLocal { index: inst.aux });
                }
                frame.push(frame.locals[idx])?;
            }
            Op::StoreLocal => {
                let idx = usize::from(inst.aux);
                if idx >= MAX_LOCALS {
                    return Err(VmError::InvalidLocal { index: inst.aux });
                }
                frame.locals[idx] = frame.pop()?;
            }
            Op::Add => {
                let b = frame.pop()?.as_i32()?;
                let a = frame.pop()?.as_i32()?;
                frame.push(Val::i32(a.wrapping_add(b)))?;
            }
            Op::Sub => {
                let b = frame.pop()?.as_i32()?;
                let a = frame.pop()?.as_i32()?;
                frame.push(Val::i32(a.wrapping_sub(b)))?;
            }
            Op::Mul => {
                let b = frame.pop()?.as_i32()?;
                let a = frame.pop()?.as_i32()?;
                frame.push(Val::i32(a.wrapping_mul(b)))?;
            }
            Op::Div => {
                let b = frame.pop()?.as_i32()?;
                if b == 0 {
                    return Err(VmError::DivisionByZero);
                }
                let a = frame.pop()?.as_i32()?;
                frame.push(Val::i32(a.wrapping_div(b)))?;
            }
            Op::Mod => {
                let b = frame.pop()?.as_i32()?;
                if b == 0 {
                    return Err(VmError::DivisionByZero);
                }
                let a = frame.pop()?.as_i32()?;
                frame.push(Val::i32(a.wrapping_rem(b)))?;
            }
            Op::Neg => {
                let v = frame.pop()?;
                match v.tag_enum() {
                    Some(ValTag::I32) => frame.push(Val::i32(v.as_i32()?.wrapping_neg()))?,
                    Some(ValTag::Fixed) => frame.push(Val::fixed(Fixed::ZERO - v.as_fixed()?))?,
                    _ => return Err(VmError::TypeMismatch),
                }
            }
            Op::BitAnd => {
                let b = frame.pop()?.as_i32()?;
                let a = frame.pop()?.as_i32()?;
                frame.push(Val::i32(a & b))?;
            }
            Op::BitOr => {
                let b = frame.pop()?.as_i32()?;
                let a = frame.pop()?.as_i32()?;
                frame.push(Val::i32(a | b))?;
            }
            Op::BitXor => {
                let b = frame.pop()?.as_i32()?;
                let a = frame.pop()?.as_i32()?;
                frame.push(Val::i32(a ^ b))?;
            }
            Op::Shl => {
                let b = frame.pop()?.as_i32()? as u32;
                let a = frame.pop()?.as_i32()?;
                frame.push(Val::i32(a.wrapping_shl(b)))?;
            }
            Op::Shr => {
                let b = frame.pop()?.as_i32()? as u32;
                let a = frame.pop()?.as_i32()?;
                frame.push(Val::i32(a.wrapping_shr(b)))?;
            }
            Op::FixedAdd => {
                let b = frame.pop()?.as_fixed()?;
                let a = frame.pop()?.as_fixed()?;
                frame.push(Val::fixed(a + b))?;
            }
            Op::FixedSub => {
                let b = frame.pop()?.as_fixed()?;
                let a = frame.pop()?.as_fixed()?;
                frame.push(Val::fixed(a - b))?;
            }
            Op::FixedMul => {
                let b = frame.pop()?.as_fixed()?;
                let a = frame.pop()?.as_fixed()?;
                frame.push(Val::fixed(a * b))?;
            }
            Op::FixedDiv => {
                let b = frame.pop()?.as_fixed()?;
                if b == Fixed::ZERO {
                    return Err(VmError::DivisionByZero);
                }
                let a = frame.pop()?.as_fixed()?;
                frame.push(Val::fixed(a / b))?;
            }
            Op::FixedFromInt => {
                let a = frame.pop()?.as_i32()?;
                frame.push(Val::fixed(Fixed::from_int(a)))?;
            }
            Op::FixedToInt => {
                let a = frame.pop()?.as_fixed()?;
                frame.push(Val::i32(a.to_int()))?;
            }
            Op::Eq => {
                let b = frame.pop()?;
                let a = frame.pop()?;
                frame.push(Val::bool(a == b))?;
            }
            Op::Ne => {
                let b = frame.pop()?;
                let a = frame.pop()?;
                frame.push(Val::bool(a != b))?;
            }
            Op::Lt => {
                let b = frame.pop()?;
                let a = frame.pop()?;
                frame.push(Val::bool(cmp_vals(a, b)? < 0))?;
            }
            Op::Le => {
                let b = frame.pop()?;
                let a = frame.pop()?;
                frame.push(Val::bool(cmp_vals(a, b)? <= 0))?;
            }
            Op::Gt => {
                let b = frame.pop()?;
                let a = frame.pop()?;
                frame.push(Val::bool(cmp_vals(a, b)? > 0))?;
            }
            Op::Ge => {
                let b = frame.pop()?;
                let a = frame.pop()?;
                frame.push(Val::bool(cmp_vals(a, b)? >= 0))?;
            }
            Op::Not => {
                let a = frame.pop()?.as_bool()?;
                frame.push(Val::bool(!a))?;
            }
            Op::Jump => {
                pc = usize::from(inst.imm);
            }
            Op::JumpIfFalse => {
                if !frame.pop()?.as_bool()? {
                    pc = usize::from(inst.imm);
                }
            }
            Op::JumpIfTrue => {
                if frame.pop()?.as_bool()? {
                    pc = usize::from(inst.imm);
                }
            }
            Op::Call => {
                let argc = usize::from(inst.aux);
                let mut call_args = [Val::UNIT; 8];
                if argc > call_args.len() {
                    return Err(VmError::StackOverflow);
                }
                for i in (0..argc).rev() {
                    call_args[i] = frame.pop()?;
                }
                let result = exec_function(
                    rt,
                    world,
                    module_id,
                    inst.imm,
                    &call_args[..argc],
                    ctx,
                    fuel,
                    depth + 1,
                )?;
                frame.push(result)?;
            }
            Op::CallImport => {
                let argc = usize::from(inst.aux);
                let mut call_args = [Val::UNIT; 8];
                if argc > call_args.len() {
                    return Err(VmError::StackOverflow);
                }
                for i in (0..argc).rev() {
                    call_args[i] = frame.pop()?;
                }
                let import = view
                    .get_import(inst.imm)
                    .ok_or(VmError::ImportNotLinked { index: inst.imm })?;
                let name = view
                    .get_str(import.name_str_idx)
                    .ok_or(VmError::ImportNotLinked { index: inst.imm })?;
                let res = rt
                    .registry
                    .find_host_fn(name)
                    .ok_or(VmError::ImportNotLinked { index: inst.imm })?
                    .call(world, &call_args[..argc])?;
                frame.push(res)?;
            }
            Op::Return => return Ok(Val::UNIT),
            Op::ReturnVal => return frame.pop(),
            Op::ModelLoadField => {
                let slot_id = resolve_model_slot(rt, module_id, &frame, inst.aux, ctx)?;
                let val = rt
                    .get_model_slot(slot_id)
                    .ok_or(VmError::ModelSlotNotFound)?
                    .load_observed(inst.imm)?;
                frame.push(val)?;
            }
            Op::ModelLoadFieldUntracked => {
                let slot_id = resolve_model_slot(rt, module_id, &frame, inst.aux, ctx)?;
                let val = rt
                    .get_model_slot(slot_id)
                    .ok_or(VmError::ModelSlotNotFound)?
                    .load_untracked(inst.imm)?;
                frame.push(val)?;
            }
            Op::ModelStoreField => {
                let val = frame.pop()?;
                let slot_id = resolve_model_slot(rt, module_id, &frame, inst.aux, ctx)?;
                rt.get_model_slot_mut(slot_id)
                    .ok_or(VmError::ModelSlotNotFound)?
                    .store(inst.imm, val)?;
            }
            Op::ModelCommit => {
                let slot_id = resolve_model_slot(rt, module_id, &frame, inst.aux, ctx)?;
                rt.get_model_slot_mut(slot_id)
                    .ok_or(VmError::ModelSlotNotFound)?
                    .commit();
            }
            Op::HostModelGetField => {
                let imp_idx = u16::from(inst.aux);
                let import = view
                    .get_import(imp_idx)
                    .ok_or(VmError::ImportNotLinked { index: imp_idx })?;
                let name = view
                    .get_str(import.name_str_idx)
                    .ok_or(VmError::ImportNotLinked { index: imp_idx })?;
                let val = rt
                    .registry
                    .find_host_model(name)
                    .ok_or(VmError::ImportNotLinked { index: imp_idx })?
                    .get_field(world, inst.imm)?;
                frame.push(val)?;
            }
            Op::HostModelCallMethod => {
                let imp_idx = u16::from(inst.aux & 0x1f);
                let argc = usize::from(inst.aux >> 5);
                let mut call_args = [Val::UNIT; 8];
                if argc > call_args.len() {
                    return Err(VmError::StackOverflow);
                }
                for i in (0..argc).rev() {
                    call_args[i] = frame.pop()?;
                }
                let import = view
                    .get_import(imp_idx)
                    .ok_or(VmError::ImportNotLinked { index: imp_idx })?;
                let name = view
                    .get_str(import.name_str_idx)
                    .ok_or(VmError::ImportNotLinked { index: imp_idx })?;
                let val = rt
                    .registry
                    .find_host_model(name)
                    .ok_or(VmError::ImportNotLinked { index: imp_idx })?
                    .call_method(world, inst.imm, &call_args[..argc])?;
                frame.push(val)?;
            }
            Op::MakeColorRgba => {
                let a = frame.pop()?.as_i32()?.clamp(0, 255) as u8;
                let b = frame.pop()?.as_i32()?.clamp(0, 255) as u8;
                let g = frame.pop()?.as_i32()?.clamp(0, 255) as u8;
                let r = frame.pop()?.as_i32()?.clamp(0, 255) as u8;
                frame.push(Val::color(Color::rgba(r, g, b, a)))?;
            }
            Op::MakeTransformTranslate => {
                let ty = frame.pop()?.as_fixed()?;
                let tx = frame.pop()?.as_fixed()?;
                let handle = rt.arena.alloc_transform(Transform::translate(tx, ty))?;
                frame.push(handle)?;
            }
            Op::MakeTransformScale => {
                let sy = frame.pop()?.as_fixed()?;
                let sx = frame.pop()?.as_fixed()?;
                let handle = rt.arena.alloc_transform(Transform::scale(sx, sy))?;
                frame.push(handle)?;
            }
            Op::MakePaddingAll => {
                let v = frame.pop()?.as_fixed()?;
                let handle = rt.arena.alloc_padding(Padding::all(v))?;
                frame.push(handle)?;
            }
            Op::MakePaddingHv => {
                let v = frame.pop()?.as_fixed()?;
                let h = frame.pop()?.as_fixed()?;
                let handle = rt.arena.alloc_padding(Padding::hv(h, v))?;
                frame.push(handle)?;
            }
            Op::MakeDimensionPx => {
                let v = frame.pop()?.as_fixed()?;
                frame.push(Val::dimension_px_fixed(v))?;
            }
            Op::FormatToScratch => {
                let argc = usize::from(inst.aux);
                let mut fmt_args = [Val::UNIT; 8];
                if argc > fmt_args.len() {
                    return Err(VmError::StackOverflow);
                }
                for i in (0..argc).rev() {
                    fmt_args[i] = frame.pop()?;
                }
                let val = format_into_scratch(&mut rt.scratch, view, inst.imm, &fmt_args[..argc])?;
                frame.push(val)?;
            }
            Op::ApplyProp => {
                let val = frame.pop()?;
                let target_val = frame.pop()?;
                let entity = resolve_entity(target_val, ctx)?;
                if let Some(applier) = rt.registry.find_prop_applier(inst.imm) {
                    applier(world, entity, val, view, &rt.arena, &rt.scratch)?;
                } else {
                    let prop_id = PropId::from_u16(inst.imm).ok_or(VmError::TypeMismatch)?;
                    apply_val_to_prop(world, entity, prop_id, val, view, &rt.arena, &rt.scratch)?;
                }
            }
            Op::ApplyTextScratch => {
                let text_val = frame.pop()?;
                let target_val = frame.pop()?;
                let entity = resolve_entity(target_val, ctx)?;
                let text = resolve_str_val(text_val, view, &rt.scratch)?;
                mirui::ui::property::apply_text_str(world, entity, text);
            }
            Op::LoadLayoutValue => {
                let dep = usize::from(inst.aux);
                let val = ctx
                    .layout_values
                    .get(dep)
                    .copied()
                    .ok_or(VmError::TypeMismatch)?;
                frame.push(Val::fixed(val))?;
            }
            Op::LoadEventField => {
                let field = usize::from(inst.aux);
                let val = ctx
                    .event_fields
                    .get(field)
                    .copied()
                    .ok_or(VmError::TypeMismatch)?;
                frame.push(val)?;
            }
            Op::MountBlueprint => {
                let parent_val = frame.pop()?;
                let parent = resolve_entity(parent_val, ctx)?;
                let mut compose_args = ctx.compose_args;
                let fwd_count = if inst.aux > 0 {
                    usize::from(inst.aux).min(8)
                } else {
                    usize::from(hdr.arity).saturating_sub(1).min(8)
                };
                for (i, slot) in compose_args.iter_mut().take(fwd_count).enumerate() {
                    *slot = frame.locals[1 + i];
                }
                let spawned =
                    rt.mount_blueprint(world, module_id, parent, inst.imm, compose_args)?;
                frame.push(Val::entity(spawned.id, spawned.generation as u16))?;
            }
            Op::LoadComposeArg => {
                let idx = usize::from(inst.aux);
                let val = ctx
                    .compose_args
                    .get(idx)
                    .copied()
                    .ok_or(VmError::TypeMismatch)?;
                frame.push(val)?;
            }
            Op::PushNone => frame.push(Val::NONE)?,
            Op::IsNone => {
                let val = frame.pop()?;
                frame.push(Val::bool(val.is_none()))?;
            }
            Op::IsSome => {
                let val = frame.pop()?;
                frame.push(Val::bool(val.is_some()))?;
            }
            Op::SignalNew => {
                let init = frame.pop()?;
                let slot_id = rt.alloc_signal(module_id, init);
                frame.push(Val::signal(slot_id))?;
            }
            Op::SignalGet => {
                let sig_val = frame.pop()?;
                let slot_id = sig_val.as_signal_slot()?;
                let val = rt.signal_get(slot_id)?;
                frame.push(val)?;
            }
            Op::SignalSet => {
                let new_val = frame.pop()?;
                let sig_val = frame.pop()?;
                let slot_id = sig_val.as_signal_slot()?;
                rt.signal_set(slot_id, new_val)?;
            }
        }
    }

    Ok(if frame.sp > 0 {
        frame.stack[frame.sp - 1]
    } else {
        Val::UNIT
    })
}

fn resolve_model_slot(
    rt: &VmRuntime,
    module_id: ModuleId,
    frame: &Frame,
    aux: u8,
    ctx: ExecContext,
) -> Result<ModelSlotId, VmError> {
    if aux == 0xff {
        if let Some(slot) = ctx.default_model_slot {
            return Ok(slot);
        }
        return rt
            .get_module(module_id)
            .and_then(|m| m.model_slots.first().copied())
            .ok_or(VmError::ModelSlotNotFound);
    }
    if aux >= 0x80 {
        let local_idx = usize::from(aux & 0x7f);
        if local_idx < MAX_LOCALS {
            let local = frame.locals[local_idx];
            if local.tag == ValTag::Handle as u8 && local.aux == HandleKind::ModelSlot as u8 {
                return Ok(ModelSlotId(local.data));
            }
        }
        return Err(VmError::ModelSlotNotFound);
    }
    rt.get_module(module_id)
        .and_then(|m| m.model_slots.get(usize::from(aux)).copied())
        .ok_or(VmError::ModelSlotNotFound)
}

fn resolve_entity(val: Val, ctx: ExecContext) -> Result<Entity, VmError> {
    if val.tag == ValTag::Entity as u8 {
        return Ok(Entity {
            id: val.data,
            generation: u32::from(val.flags),
        });
    }
    if val.tag == ValTag::Unit as u8
        && let Some(entity) = ctx.self_entity
    {
        return Ok(entity);
    }
    Err(VmError::InvalidEntity)
}

fn cmp_vals(a: Val, b: Val) -> Result<i32, VmError> {
    match (a.tag_enum(), b.tag_enum()) {
        (Some(ValTag::I32), Some(ValTag::I32)) => Ok(a.as_i32()?.cmp(&b.as_i32()?) as i32),
        (Some(ValTag::U32), Some(ValTag::U32)) => Ok(a.as_u32()?.cmp(&b.as_u32()?) as i32),
        (Some(ValTag::Fixed), Some(ValTag::Fixed)) => Ok(a.as_fixed()?.cmp(&b.as_fixed()?) as i32),
        (Some(ValTag::Fixed), Some(ValTag::I32)) | (Some(ValTag::I32), Some(ValTag::Fixed)) => {
            Ok(a.as_fixed()?.cmp(&b.as_fixed()?) as i32)
        }
        _ => Err(VmError::TypeMismatch),
    }
}

pub(crate) fn format_into_scratch(
    scratch: &mut ScratchBuf,
    view: ModuleView<'_>,
    spec_idx: u16,
    args: &[Val],
) -> Result<Val, VmError> {
    let parts = view
        .format_spec_parts(spec_idx)
        .ok_or(VmError::TypeMismatch)?;
    let start = scratch.len();
    for part in parts {
        match part {
            FormatPart::Literal { str_idx } => {
                let lit = view.get_str(str_idx).ok_or(VmError::TypeMismatch)?;
                scratch.push_str_bounded(lit)?;
            }
            FormatPart::Arg {
                arg_idx,
                width,
                flags,
            } => {
                let arg = *args
                    .get(usize::from(arg_idx))
                    .ok_or(VmError::TypeMismatch)?;
                match arg.tag_enum() {
                    Some(ValTag::I32) => {
                        scratch.write_i32_formatted(arg.as_i32()?, width, flags)?
                    }
                    Some(ValTag::U32) => {
                        scratch.write_u32_formatted(arg.as_u32()?, width, flags)?
                    }
                    Some(ValTag::Fixed) => {
                        scratch.write_fixed_formatted(arg.as_fixed()?, width, flags)?
                    }
                    Some(ValTag::Bool) => {
                        scratch.push_str_bounded(if arg.as_bool()? { "true" } else { "false" })?
                    }
                    Some(ValTag::ConstStr) => {
                        let s = view.get_str(arg.flags).ok_or(VmError::TypeMismatch)?;
                        scratch.push_str_bounded(s)?;
                    }
                    _ => return Err(VmError::TypeMismatch),
                }
            }
        }
    }
    let len = scratch.len() - start;
    Ok(Val::scratch_str(start as u16, len as u16))
}

pub(crate) fn resolve_str_val<'a>(
    val: Val,
    view: ModuleView<'a>,
    scratch: &'a ScratchBuf,
) -> Result<&'a str, VmError> {
    match val.tag_enum() {
        Some(ValTag::ConstStr) => view.get_str(val.flags).ok_or(VmError::TypeMismatch),
        Some(ValTag::ScratchStr) => scratch
            .slice(val.data as u16, val.flags)
            .ok_or(VmError::TypeMismatch),
        _ => Err(VmError::TypeMismatch),
    }
}

pub(crate) fn apply_val_to_prop(
    world: &mut World,
    entity: Entity,
    prop_id: PropId,
    val: Val,
    view: ModuleView<'_>,
    arena: &TempArena,
    scratch: &ScratchBuf,
) -> Result<(), VmError> {
    let dyn_val = match prop_id {
        PropId::TextContent
        | PropId::ImageSource
        | PropId::Class
        | PropId::FontFamily
        | PropId::Paragraph
        | PropId::PageTransition
        | PropId::MirrorSource => DynamicPropValue::Str(resolve_str_val(val, view, scratch)?),
        PropId::MirrorFade => {
            let v = match val.tag_enum() {
                Some(ValTag::U32) => val.data,
                Some(ValTag::I32) => val.as_i32()?.clamp(0, 255) as u32,
                _ => return Err(VmError::TypeMismatch),
            };
            DynamicPropValue::U32(v)
        }
        PropId::Page => {
            if val.is_none() {
                if let Some(pv) =
                    world.get_mut::<mirui::ui::widgets::page_view::PageView<u32>>(entity)
                    && pv.page.is_some()
                {
                    pv.page = None;
                    world.invalidate(entity);
                }
                return Ok(());
            }
            let route = match val.tag_enum() {
                Some(ValTag::U32 | ValTag::Enum) => val.data,
                Some(ValTag::I32) => val.as_i32()?.max(0) as u32,
                _ => return Err(VmError::TypeMismatch),
            };
            DynamicPropValue::U32(route)
        }
        PropId::Visible | PropId::SwitchOn | PropId::CheckboxChecked | PropId::Interactive => {
            DynamicPropValue::Bool(val.as_bool()?)
        }
        PropId::RenderKey => DynamicPropValue::U64(u64::from(val.as_u32()?)),
        PropId::LazyListItems => DynamicPropValue::U32(val.as_u32()?),
        PropId::ProgressValue
        | PropId::SliderValue
        | PropId::LazyListExtent
        | PropId::BorderWidth => DynamicPropValue::Fixed(val.as_fixed()?),
        PropId::BackgroundColor
        | PropId::BorderColor
        | PropId::TextColor
        | PropId::ButtonNormalColor => {
            let color = val.as_themed_color_with(|idx| view.get_str(idx))?;
            DynamicPropValue::ThemedColor(color)
        }
        PropId::Width
        | PropId::MinWidth
        | PropId::MaxWidth
        | PropId::Height
        | PropId::MinHeight
        | PropId::MaxHeight
        | PropId::Left
        | PropId::Top
        | PropId::RowGap
        | PropId::ColumnGap => DynamicPropValue::Dimension(val.as_dimension()?),
        PropId::FontSize => {
            let px = val.as_u32()?.min(u32::from(u16::MAX)) as u16;
            DynamicPropValue::FontSize(mirui::ui::FontSize::pixels(px))
        }
        PropId::Direction => {
            let dir = match val.data {
                0 => mirui::ui::layout::FlexDirection::Row,
                1 => mirui::ui::layout::FlexDirection::Column,
                2 => mirui::ui::layout::FlexDirection::Stack,
                _ => return Err(VmError::TypeMismatch),
            };
            DynamicPropValue::FlexDirection(dir)
        }
        PropId::Transform => {
            if val.tag != ValTag::TempArena as u8 {
                return Err(VmError::TypeMismatch);
            }
            let Some(TempValue::Transform(t)) = arena.get(val.aux) else {
                return Err(VmError::TypeMismatch);
            };
            DynamicPropValue::Transform(*t)
        }
        PropId::Padding => {
            if val.tag != ValTag::TempArena as u8 {
                return Err(VmError::TypeMismatch);
            }
            let Some(TempValue::Padding(p)) = arena.get(val.aux) else {
                return Err(VmError::TypeMismatch);
            };
            DynamicPropValue::Padding(*p)
        }
        _ => return Err(VmError::InvalidProp(prop_id)),
    };
    apply_prop(world, entity, prop_id, dyn_val)?;
    Ok(())
}
