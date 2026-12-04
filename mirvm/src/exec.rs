//! Zero-allocation stack bytecode interpreter for `mirvm`.
//!
//! Execution state (`[Val; 64]` = 512 bytes, `[Val; 32]` locals, 8-slot `TempArena`)
//! lives strictly on the Rust call stack. Steady-state execution performs 0 heap allocations.

use mirui::core::reactive::TransitionOverrideGuard;
use mirui::ecs::{Entity, World};
use mirui::types::{Color, Fixed, Transform};
use mirui::ui::layout::Padding;
use mirui::ui::property::schema_dispatch::{DynamicPropValue, apply_prop};
use mirui_schema::anim::AnimTransitionSpec;
use mirui_schema::ecs::{BuiltinCompId, BuiltinResId};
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
    pub event_origin: Option<Entity>,
    pub compose_args: [Val; 8],
    pub self_entity: Option<Entity>,
    pub default_model_slot: Option<ModelSlotId>,
}

#[derive(Clone, Copy)]
pub(crate) struct QueryCursor {
    descriptor: usize,
    next: usize,
}

fn instruction_at(code: &[u8], pc: usize) -> Option<Inst> {
    Inst::from_bytes(code.get(pc * 4..pc * 4 + 4)?.try_into().ok()?)
}

fn query_matches(
    world: &World,
    module: ModuleId,
    code: &[u8],
    descriptor: usize,
    entity: Entity,
) -> bool {
    use crate::ecs_bridge::has_component;
    let Some(open) = instruction_at(code, descriptor) else {
        return false;
    };
    if !has_component(world, module, entity, open.imm) {
        return false;
    }
    for pc in descriptor + 1.. {
        let Some(filter) = instruction_at(code, pc) else {
            break;
        };
        match filter.op {
            Op::QueryWith if !has_component(world, module, entity, filter.imm) => return false,
            Op::QueryWithout if has_component(world, module, entity, filter.imm) => return false,
            Op::QueryWith | Op::QueryWithout => {}
            _ => break,
        }
    }
    true
}

impl QueryCursor {
    fn next(
        &mut self,
        world: &World,
        module: ModuleId,
        code: &[u8],
        fuel: &mut u32,
    ) -> Result<Option<Entity>, VmError> {
        let driver = instruction_at(code, self.descriptor)
            .ok_or(VmError::TypeMismatch)?
            .imm;
        let entities = match BuiltinCompId::from_wire(driver) {
            Some(comp) => world.component_entities(crate::ecs_bridge::component_type_id(comp)),
            None => world
                .resource::<crate::runtime::VmComponentIndex>()
                .map_or(&[][..], |index| index.entities(module, driver)),
        };
        for &entity in &entities[self.next.min(entities.len())..] {
            *fuel = fuel.checked_sub(1).ok_or(VmError::OutOfFuel)?;
            self.next += 1;
            if query_matches(world, module, code, self.descriptor, entity) {
                return Ok(Some(entity));
            }
        }
        Ok(None)
    }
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
    let cursor_base = rt.query_cursors.len();
    let result = exec_function_inner(
        rt,
        world,
        module_id,
        fn_idx,
        args,
        ctx,
        fuel,
        depth,
        cursor_base,
    );
    rt.query_cursors.truncate(cursor_base);
    result
}

#[allow(clippy::too_many_arguments)]
fn exec_function_inner(
    rt: &mut VmRuntime,
    world: &mut World,
    module_id: ModuleId,
    fn_idx: u16,
    args: &[Val],
    ctx: ExecContext,
    fuel: &mut u32,
    depth: usize,
    cursor_base: usize,
) -> Result<Val, VmError> {
    let (hdr, module) = {
        let loaded = rt.get_module(module_id).ok_or(VmError::ModuleNotFound)?;
        let view = loaded.view();
        let hdr = view.get_function(fn_idx).ok_or(VmError::FunctionNotFound)?;
        (hdr, loaded.module.clone())
    };
    let view = module.view().ok_or(VmError::ModuleNotFound)?;
    let code = view.function_code(hdr).ok_or(VmError::FunctionNotFound)?;
    let inst_count = code.len() / 4;

    let mut frame = Frame::new();
    for (idx, &arg) in args.iter().enumerate() {
        if idx >= MAX_LOCALS {
            return Err(VmError::InvalidLocal { index: idx as u8 });
        }
        frame.locals[idx] = arg;
    }

    let mut override_guards = [const { None }; crate::format::MAX_ANIM_OVERRIDE_DEPTH as usize];
    let mut override_depth = 0usize;
    let mut pc: usize = 0;
    let preparing_installer = rt.pending_install.is_some();
    while pc < inst_count {
        if *fuel == 0 {
            return Err(VmError::OutOfFuel);
        }
        *fuel -= 1;

        let off = pc * 4;
        let inst = Inst::from_bytes([code[off], code[off + 1], code[off + 2], code[off + 3]])
            .ok_or(VmError::TypeMismatch)?;
        pc += 1;

        // Installer preparation can stage registrations and read application state.
        // Reject effects that could escape the staging buffer, including from callees.
        if preparing_installer
            && matches!(
                inst.op,
                Op::CallImport
                    | Op::HostModelCallMethod
                    | Op::ModelStoreField
                    | Op::ModelCommit
                    | Op::ApplyProp
                    | Op::ApplyTextScratch
                    | Op::MountBlueprint
                    | Op::SignalNew
                    | Op::SignalSet
                    | Op::StrNew
                    | Op::StrAssign
                    | Op::StrPush
                    | Op::StrClear
                    | Op::LocalCompStoreField
                    | Op::BuiltinCompStoreField
                    | Op::MotionFromTransition
                    | Op::MotionSetMode
                    | Op::MotionAdvance
                    | Op::MotionRetire
            )
        {
            return Err(VmError::PermissionDenied);
        }

        match inst.op {
            Op::Nop => {}
            Op::ReadAnimatedSignal => {
                let val = crate::runtime::read_animated_signal(
                    world,
                    module_id,
                    &ctx.compose_args,
                    inst.aux,
                )?;
                frame.push(val)?;
            }
            Op::MakeOrigin => {
                let y = frame.pop()?.as_fixed()?;
                let x = frame.pop()?.as_fixed()?;
                frame.push(
                    rt.arena
                        .alloc_origin(mirui::ui::widgets::TransformOrigin { x, y })?,
                )?;
            }
            Op::MakeTransition => {
                let param_raw = if inst.aux == AnimTransitionSpec::SPRING {
                    frame.pop()?.as_fixed()?.to_bits()
                } else {
                    0
                };
                let duration_ms =
                    u16::try_from(frame.pop()?.as_u32()?).map_err(|_| VmError::TypeMismatch)?;
                frame.push(Val::transition(AnimTransitionSpec {
                    kind_or_ease: inst.aux,
                    pad: 0,
                    duration_ms,
                    param_raw,
                }))?;
            }
            Op::PushAnimOverride => {
                let transition = if inst.aux == 0 {
                    None
                } else {
                    Some(frame.pop()?.as_transition()?)
                };
                let slot = override_guards
                    .get_mut(override_depth)
                    .ok_or(VmError::StackOverflow)?;
                *slot = Some(
                    TransitionOverrideGuard::enter_vm(transition).ok_or(VmError::StackOverflow)?,
                );
                override_depth += 1;
            }
            Op::PopAnimOverride => {
                override_depth = override_depth
                    .checked_sub(1)
                    .ok_or(VmError::StackUnderflow)?;
                drop(override_guards[override_depth].take());
            }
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
            Op::QueryOpen => {
                let index = cursor_base + usize::from(inst.aux);
                if index >= rt.query_cursors.len() {
                    rt.query_cursors.resize(index + 1, None);
                }
                rt.query_cursors[index] = Some(QueryCursor {
                    descriptor: pc - 1,
                    next: 0,
                });
            }
            Op::QueryWith | Op::QueryWithout => {}
            Op::QueryNext => {
                let slot = &mut rt.query_cursors[cursor_base + usize::from(inst.aux)];
                let next = slot
                    .as_mut()
                    .ok_or(VmError::TypeMismatch)?
                    .next(world, module_id, code, fuel)?;
                if next.is_none() {
                    *slot = None;
                }
                frame.push(next.map_or(Val::NONE, Val::from_entity))?;
            }
            Op::QueryClose => rt.query_cursors[cursor_base + usize::from(inst.aux)] = None,
            Op::QueryTest => {
                let value = frame.pop()?;
                let matches = decode_entity_with_ctx(value, ctx).is_ok_and(|entity| {
                    query_matches(world, module_id, code, usize::from(inst.imm), entity)
                });
                frame.push(Val::bool(matches))?;
            }
            Op::QueryMeasure => {
                let mut cursor = QueryCursor {
                    descriptor: usize::from(inst.imm),
                    next: 0,
                };
                let mut count = 0;
                while cursor.next(world, module_id, code, fuel)?.is_some() {
                    count += 1;
                    if inst.aux == 1 {
                        break;
                    }
                }
                frame.push(if inst.aux == 1 {
                    Val::bool(count == 0)
                } else {
                    Val::u32(count)
                })?;
            }
            Op::HasComponent => {
                let value = frame.pop()?;
                let has = decode_entity_with_ctx(value, ctx).is_ok_and(|entity| {
                    crate::ecs_bridge::has_component(world, module_id, entity, inst.imm)
                });
                frame.push(Val::bool(has))?;
            }
            Op::BuiltinCompLoadField | Op::BuiltinCompStoreField => {
                use crate::ecs_bridge::{in_query_scope, load_field, store_field};
                let id = BuiltinCompId::from_wire(inst.imm).ok_or(VmError::TypeMismatch)?;
                if inst.op == Op::BuiltinCompStoreField {
                    let value = frame.pop()?;
                    let entity = decode_entity_with_ctx(frame.pop()?, ctx)?;
                    if !crate::runtime::is_entity_owned_by_module(world, entity, module_id) {
                        return Err(VmError::PermissionDenied);
                    }
                    store_field(rt, world, module_id, entity, view, id, inst.aux, value)?;
                } else {
                    let entity = decode_entity_with_ctx(frame.pop()?, ctx)?;
                    if !in_query_scope(world, module_id, entity) {
                        return Err(VmError::PermissionDenied);
                    }
                    frame.push(load_field(rt, world, entity, view, id, inst.aux)?)?;
                }
            }
            Op::SetupNewStyleSheet | Op::SetupAddStyleClass | Op::SetupInstallStyleSheet => {
                let pending = rt
                    .pending_install
                    .as_mut()
                    .ok_or(VmError::PermissionDenied)?;
                match inst.op {
                    Op::SetupNewStyleSheet => frame.push(pending.new_style_sheet()?)?,
                    Op::SetupAddStyleClass => {
                        let sheet = frame.pop()?;
                        pending.add_style_class(sheet, view, inst.imm)?;
                        frame.push(sheet)?;
                    }
                    Op::SetupInstallStyleSheet => pending.install_style_sheet(frame.pop()?)?,
                    _ => unreachable!(),
                }
            }
            Op::SetupAddSystem | Op::SetupAddTimer => {
                let start = frame
                    .sp
                    .checked_sub(usize::from(inst.aux))
                    .ok_or(VmError::StackUnderflow)?;
                rt.stage_setup_registration(
                    world,
                    module_id,
                    inst.imm,
                    &frame.stack[start..frame.sp],
                )?;
                frame.sp = start;
            }
            Op::ReadModelBinding => {
                let value = if inst.aux == 0 {
                    let slot = rt
                        .module_model_slots(module_id)
                        .and_then(|slots| slots.get(usize::from(inst.imm)))
                        .ok_or(VmError::ModelSlotNotFound)?;
                    Val::handle(HandleKind::ModelSlot, slot.0)
                } else {
                    Val::handle(HandleKind::HostModel, u32::from(inst.imm))
                };
                frame.push(value)?;
            }
            Op::MotionFromTransition => {
                use mirui::anim::{Motion, PlayMode, Spring, Transition, Tween};
                let config = if inst.aux == 0 {
                    None
                } else {
                    Some(frame.pop()?.as_transition()?)
                };
                let to = frame.pop()?.as_fixed()?;
                let from = frame.pop()?.as_fixed()?;
                let transition = match config {
                    Some(transition) => transition,
                    None => frame.pop()?.as_transition()?,
                };
                let motion = match (inst.aux, transition) {
                    (0, transition) => transition.motion(from, to),
                    (1..=3, Transition::Tween(config)) => {
                        let mode = match inst.aux {
                            2 => PlayMode::Loop,
                            3 => PlayMode::PingPong,
                            _ => PlayMode::Once,
                        };
                        Motion::from(Tween::new(from, to, config.duration_ms, config.ease, mode))
                    }
                    (1, Transition::Spring(config)) => Spring::preset(from, to, config).into(),
                    _ => return Err(VmError::TypeMismatch),
                };
                frame.push(rt.motions.allocate(module_id, motion)?)?;
            }
            Op::MotionSetMode => {
                use mirui::anim::Motion;
                let handle = frame.pop()?;
                let motion = rt.motions.get_mut(module_id, handle)?;
                match (motion, inst.aux) {
                    (Motion::Tween(tween), 2) => *tween = tween.looping(),
                    (Motion::Tween(tween), 3) => *tween = tween.ping_pong(),
                    (Motion::Spring(spring), 1) => *spring = spring.repeat(),
                    _ => return Err(VmError::TypeMismatch),
                }
                frame.push(handle)?;
            }
            Op::MotionAdvance => {
                let dt = frame.pop()?;
                let dt = if dt.is_none() {
                    16
                } else {
                    u16::try_from(dt.as_u32()?).map_err(|_| VmError::TypeMismatch)?
                };
                let handle = frame.pop()?;
                let motion = rt.motions.get_mut(module_id, handle)?;
                motion.tick(dt);
                frame.push(Val::fixed(motion.value()))?;
                frame.push(Val::bool(motion.is_done()))?;
            }
            Op::MotionRetire => {
                let entity = decode_entity_with_ctx(frame.pop()?, ctx)?;
                rt.stage_command(
                    world,
                    module_id,
                    entity,
                    crate::runtime::DeferredKind::RemoveLocal(inst.imm),
                    &[],
                )?;
            }
            Op::ReadBuiltinRes => {
                let id = BuiltinResId::from_u16(inst.imm).ok_or(VmError::TypeMismatch)?;
                frame.push(crate::ecs_bridge::read_resource(world, id, inst.aux)?)?
            }
            Op::EcsMissing => return Err(VmError::InvalidEntity),
            Op::ReadSelfEntity => {
                frame.push(ctx.self_entity.map_or(Val::NONE, Val::from_entity))?
            }
            Op::CmdInsertEnchant | Op::CmdInsertLocalComp | Op::CmdRemoveComp | Op::CmdDespawn => {
                use crate::runtime::DeferredKind;
                let (kind, count) = match inst.op {
                    Op::CmdInsertEnchant => {
                        (DeferredKind::InsertEnchant(inst.imm), usize::from(inst.aux))
                    }
                    Op::CmdInsertLocalComp => {
                        (DeferredKind::InsertLocal(inst.imm), usize::from(inst.aux))
                    }
                    Op::CmdRemoveComp if inst.aux == 0 => (DeferredKind::RemoveLocal(inst.imm), 0),
                    Op::CmdRemoveComp => (DeferredKind::RemoveEnchant(inst.imm), 0),
                    _ => (DeferredKind::Despawn, 0),
                };
                let value_start = frame.sp.checked_sub(count).ok_or(VmError::StackUnderflow)?;
                let entity_slot = value_start.checked_sub(1).ok_or(VmError::StackUnderflow)?;
                let entity = decode_entity_with_ctx(frame.stack[entity_slot], ctx)?;
                rt.stage_command(
                    world,
                    module_id,
                    entity,
                    kind,
                    &frame.stack[value_start..frame.sp],
                )?;
                frame.sp = entity_slot;
            }
            Op::Swap => {
                let top = frame.pop()?;
                let next = frame.pop()?;
                frame.push(top)?;
                frame.push(next)?;
            }
            Op::LocalCompStoreField | Op::LocalCompLoadField => {
                use crate::runtime::VmLocalComponents;

                let value = if inst.op == Op::LocalCompStoreField {
                    Some(frame.pop()?)
                } else {
                    None
                };
                let entity = decode_entity_with_ctx(frame.pop()?, ctx)?;
                if !world.is_alive(entity) {
                    return Err(VmError::InvalidEntity);
                }
                let field_idx = usize::from(inst.aux);
                if let Some(mut value) = value {
                    let schema = view
                        .get_component(inst.imm)
                        .and_then(|schema| schema.get_field(inst.aux))
                        .ok_or(VmError::TypeMismatch)?;
                    if !schema.accepts(value) {
                        return Err(VmError::TypeMismatch);
                    }
                    let field = world
                        .get_mut::<VmLocalComponents>(entity)
                        .and_then(|components| components.get_mut(module_id, inst.imm))
                        .and_then(|instance| instance.fields.as_mut_slice().get_mut(field_idx))
                        .ok_or(VmError::TypeMismatch)?;
                    let string_value = if value.tag == ValTag::EnumPayload as u8 {
                        value.enum_unwrap_payload()?
                    } else {
                        value
                    };
                    if let Ok(slot) = string_value.as_string_slot() {
                        rt.string_get(module_id, slot)?;
                    }
                    if matches!(
                        string_value.tag_enum(),
                        Some(ValTag::ConstStr | ValTag::CustomColorToken)
                    ) && view.get_str(string_value.flags).is_none()
                    {
                        return Err(VmError::TypeMismatch);
                    }
                    if value.tag == ValTag::ScratchStr as u8 {
                        let mut buf = [0u8; crate::runtime::MAX_STRING_SLOT_BYTES];
                        let text = value.as_transient_str(view, &rt.scratch)?;
                        let count = clamp_utf8_len_exec(text, buf.len());
                        buf[..count].copy_from_slice(&text.as_bytes()[..count]);
                        let text = core::str::from_utf8(&buf[..count])
                            .map_err(|_| VmError::TypeMismatch)?;
                        value = Val::string_slot(rt.alloc_string_slot(module_id, text)?);
                    }
                    if value.motion_slot().is_some() {
                        rt.motions.claim(module_id, value)?;
                        rt.motions.release(module_id, *field);
                    } else if schema.ty_tag == ValTag::Handle as u8 {
                        return Err(VmError::TypeMismatch);
                    }
                    *field = value;
                } else {
                    let value = world
                        .get::<VmLocalComponents>(entity)
                        .and_then(|components| components.get(module_id, inst.imm))
                        .and_then(|instance| instance.fields.as_slice().get(field_idx))
                        .copied()
                        .ok_or(VmError::TypeMismatch)?;
                    frame.push(value)?;
                }
            }
            Op::Add => {
                let b = frame.pop()?;
                let a = frame.pop()?;
                match (a.tag_enum(), b.tag_enum()) {
                    (Some(ValTag::I32), Some(ValTag::I32)) => {
                        frame.push(Val::i32(a.as_i32()?.wrapping_add(b.as_i32()?)))?;
                    }
                    (Some(ValTag::U32), Some(ValTag::U32)) => {
                        frame.push(Val::u32(a.data.wrapping_add(b.data)))?;
                    }
                    _ => return Err(VmError::TypeMismatch),
                }
            }
            Op::Sub => {
                let b = frame.pop()?;
                let a = frame.pop()?;
                match (a.tag_enum(), b.tag_enum()) {
                    (Some(ValTag::I32), Some(ValTag::I32)) => {
                        frame.push(Val::i32(a.as_i32()?.wrapping_sub(b.as_i32()?)))?;
                    }
                    (Some(ValTag::U32), Some(ValTag::U32)) => {
                        frame.push(Val::u32(a.data.wrapping_sub(b.data)))?;
                    }
                    _ => return Err(VmError::TypeMismatch),
                }
            }
            Op::Mul => {
                let b = frame.pop()?;
                let a = frame.pop()?;
                match (a.tag_enum(), b.tag_enum()) {
                    (Some(ValTag::I32), Some(ValTag::I32)) => {
                        frame.push(Val::i32(a.as_i32()?.wrapping_mul(b.as_i32()?)))?;
                    }
                    (Some(ValTag::U32), Some(ValTag::U32)) => {
                        frame.push(Val::u32(a.data.wrapping_mul(b.data)))?;
                    }
                    _ => return Err(VmError::TypeMismatch),
                }
            }
            Op::Div => {
                let b = frame.pop()?;
                let a = frame.pop()?;
                match (a.tag_enum(), b.tag_enum()) {
                    (Some(ValTag::I32), Some(ValTag::I32)) => {
                        let bv = b.as_i32()?;
                        if bv == 0 {
                            return Err(VmError::DivisionByZero);
                        }
                        frame.push(Val::i32(a.as_i32()?.wrapping_div(bv)))?;
                    }
                    (Some(ValTag::U32), Some(ValTag::U32)) => {
                        if b.data == 0 {
                            return Err(VmError::DivisionByZero);
                        }
                        frame.push(Val::u32(a.data / b.data))?;
                    }
                    _ => return Err(VmError::TypeMismatch),
                }
            }
            Op::Mod => {
                let b = frame.pop()?;
                let a = frame.pop()?;
                match (a.tag_enum(), b.tag_enum()) {
                    (Some(ValTag::I32), Some(ValTag::I32)) => {
                        let bv = b.as_i32()?;
                        if bv == 0 {
                            return Err(VmError::DivisionByZero);
                        }
                        frame.push(Val::i32(a.as_i32()?.wrapping_rem(bv)))?;
                    }
                    (Some(ValTag::U32), Some(ValTag::U32)) => {
                        if b.data == 0 {
                            return Err(VmError::DivisionByZero);
                        }
                        frame.push(Val::u32(a.data % b.data))?;
                    }
                    _ => return Err(VmError::TypeMismatch),
                }
            }
            Op::Neg => {
                let v = frame.pop()?;
                match v.tag_enum() {
                    Some(ValTag::I32) => frame.push(Val::i32(v.as_i32()?.wrapping_neg()))?,
                    Some(ValTag::Fixed) => {
                        let bits = v.as_fixed()?.to_bits().wrapping_neg();
                        frame.push(Val::fixed(Fixed::from_bits(bits)))?;
                    }
                    _ => return Err(VmError::TypeMismatch),
                }
            }
            Op::BitAnd => {
                let b = frame.pop()?;
                let a = frame.pop()?;
                match (a.tag_enum(), b.tag_enum()) {
                    (Some(ValTag::I32), Some(ValTag::I32)) => {
                        frame.push(Val::i32(a.as_i32()? & b.as_i32()?))?;
                    }
                    (Some(ValTag::U32), Some(ValTag::U32)) => {
                        frame.push(Val::u32(a.data & b.data))?;
                    }
                    _ => return Err(VmError::TypeMismatch),
                }
            }
            Op::BitOr => {
                let b = frame.pop()?;
                let a = frame.pop()?;
                match (a.tag_enum(), b.tag_enum()) {
                    (Some(ValTag::I32), Some(ValTag::I32)) => {
                        frame.push(Val::i32(a.as_i32()? | b.as_i32()?))?;
                    }
                    (Some(ValTag::U32), Some(ValTag::U32)) => {
                        frame.push(Val::u32(a.data | b.data))?;
                    }
                    _ => return Err(VmError::TypeMismatch),
                }
            }
            Op::BitXor => {
                let b = frame.pop()?;
                let a = frame.pop()?;
                match (a.tag_enum(), b.tag_enum()) {
                    (Some(ValTag::I32), Some(ValTag::I32)) => {
                        frame.push(Val::i32(a.as_i32()? ^ b.as_i32()?))?;
                    }
                    (Some(ValTag::U32), Some(ValTag::U32)) => {
                        frame.push(Val::u32(a.data ^ b.data))?;
                    }
                    _ => return Err(VmError::TypeMismatch),
                }
            }
            Op::Shl => {
                let b = frame.pop()?;
                let a = frame.pop()?;
                let shift = match b.tag_enum() {
                    Some(ValTag::I32 | ValTag::U32) => b.data,
                    _ => return Err(VmError::TypeMismatch),
                };
                match a.tag_enum() {
                    Some(ValTag::I32) => frame.push(Val::i32(a.as_i32()?.wrapping_shl(shift)))?,
                    Some(ValTag::U32) => frame.push(Val::u32(a.data.wrapping_shl(shift)))?,
                    _ => return Err(VmError::TypeMismatch),
                }
            }
            Op::Shr => {
                let b = frame.pop()?;
                let a = frame.pop()?;
                let shift = match b.tag_enum() {
                    Some(ValTag::I32 | ValTag::U32) => b.data,
                    _ => return Err(VmError::TypeMismatch),
                };
                match a.tag_enum() {
                    Some(ValTag::I32) => frame.push(Val::i32(a.as_i32()?.wrapping_shr(shift)))?,
                    Some(ValTag::U32) => frame.push(Val::u32(a.data.wrapping_shr(shift)))?,
                    _ => return Err(VmError::TypeMismatch),
                }
            }
            Op::FixedAdd => {
                let b = frame.pop()?.as_fixed()?;
                let a = frame.pop()?.as_fixed()?;
                frame.push(Val::fixed(Fixed::from_bits(
                    a.to_bits().wrapping_add(b.to_bits()),
                )))?;
            }
            Op::FixedSub => {
                let b = frame.pop()?.as_fixed()?;
                let a = frame.pop()?.as_fixed()?;
                frame.push(Val::fixed(Fixed::from_bits(
                    a.to_bits().wrapping_sub(b.to_bits()),
                )))?;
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
                let existing = rt
                    .get_model_slot(slot_id)
                    .ok_or(VmError::ModelSlotNotFound)?
                    .load_untracked(inst.imm)?;
                if let Ok(dst_str_slot) = existing.as_string_slot()
                    && is_string_val(val)
                {
                    if val.as_string_slot() != Ok(dst_str_slot) {
                        let changed =
                            assign_str_val_into_slot(rt, module_id, view, dst_str_slot, val)?;
                        if changed {
                            rt.get_model_slot_mut(slot_id)
                                .ok_or(VmError::ModelSlotNotFound)?
                                .mark_dirty(inst.imm)?;
                        }
                    } else {
                        rt.get_model_slot_mut(slot_id)
                            .ok_or(VmError::ModelSlotNotFound)?
                            .mark_dirty(inst.imm)?;
                    }
                } else if val.tag == ValTag::ScratchStr as u8 {
                    let mut buf = [0u8; crate::runtime::MAX_STRING_SLOT_BYTES];
                    let take = {
                        let s = rt
                            .scratch
                            .slice(val.data as u16, val.flags)
                            .ok_or(VmError::TypeMismatch)?;
                        let n = clamp_utf8_len_exec(s, buf.len());
                        buf[..n].copy_from_slice(&s.as_bytes()[..n]);
                        n
                    };
                    let s =
                        core::str::from_utf8(&buf[..take]).map_err(|_| VmError::TypeMismatch)?;
                    let new_slot = rt.alloc_string_slot(module_id, s)?;
                    rt.get_model_slot_mut(slot_id)
                        .ok_or(VmError::ModelSlotNotFound)?
                        .store(inst.imm, Val::string_slot(new_slot))?;
                } else {
                    rt.get_model_slot_mut(slot_id)
                        .ok_or(VmError::ModelSlotNotFound)?
                        .store(inst.imm, val)?;
                }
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
            Op::MakeTransform3D => {
                let kind = crate::val::Transform3DConstructor::from_u8(inst.aux)
                    .ok_or(VmError::TypeMismatch)?;
                let b = if kind.arity() == 2 {
                    frame.pop()?.as_fixed()?
                } else {
                    Fixed::ZERO
                };
                let a = frame.pop()?.as_fixed()?;
                frame.push(rt.arena.alloc_transform_3d(kind.apply(a, b))?)?;
            }
            Op::ComposeTransform3D => {
                let b = frame.pop()?.as_transform_3d(view, &rt.arena)?;
                let a = frame.pop()?.as_transform_3d(view, &rt.arena)?;
                frame.push(rt.arena.alloc_transform_3d(a.compose(&b))?)?;
            }
            Op::MakeTransformTranslate => {
                let ty = frame.pop()?.as_fixed()?;
                let tx = frame.pop()?.as_fixed()?;
                let handle = rt.arena.alloc_transform(Transform::translate(tx, ty))?;
                frame.push(handle)?;
            }
            Op::MakeTransformRotate => {
                let angle = frame.pop()?.as_fixed()?;
                frame.push(rt.arena.alloc_transform(Transform::rotate_deg(angle))?)?;
            }
            Op::MakeTransformSkew => {
                let y = frame.pop()?.as_fixed()?;
                let x = frame.pop()?.as_fixed()?;
                if Fixed::cos_deg(x) == Fixed::ZERO || Fixed::cos_deg(y) == Fixed::ZERO {
                    return Err(VmError::DivisionByZero);
                }
                frame.push(rt.arena.alloc_transform(Transform::skew_deg(x, y))?)?;
            }
            Op::ComposeTransform => {
                let b = frame.pop()?.as_transform(view, &rt.arena)?;
                let a = frame.pop()?.as_transform(view, &rt.arena)?;
                frame.push(rt.arena.alloc_transform(a.compose(&b))?)?;
            }
            Op::MakeTransformScale => {
                let sy = frame.pop()?.as_fixed()?;
                let sx = frame.pop()?.as_fixed()?;
                let handle = rt.arena.alloc_transform(Transform::scale(sx, sy))?;
                frame.push(handle)?;
            }
            Op::FixedMath => {
                let raw = frame.pop()?;
                let frac_mask = Fixed::ONE.to_bits() - 1;
                let out = match inst.aux {
                    0 => Val::fixed(Fixed::sin_deg(raw.as_fixed()?)),
                    1 => Val::fixed(Fixed::cos_deg(raw.as_fixed()?)),
                    2 => Val::fixed(raw.as_fixed()?.floor()),
                    3 => {
                        let bits = raw.as_fixed()?.to_bits();
                        Val::fixed(Fixed::from_bits(
                            bits.saturating_add(frac_mask) & !frac_mask,
                        ))
                    }
                    4 => {
                        let bits = raw.as_fixed()?.to_bits();
                        Val::fixed(Fixed::from_bits(
                            bits.saturating_add(Fixed::ONE.to_bits() >> 1) & !frac_mask,
                        ))
                    }
                    5 => Val::fixed(raw.as_fixed()?.sqrt()),
                    6 => Val::fixed(Fixed::from_bits(raw.as_fixed()?.to_bits().saturating_abs())),
                    7 => Val::fixed(Fixed::from_bits(raw.as_i32()?)),
                    8 => Val::i32(raw.as_fixed()?.to_bits()),
                    _ => return Err(VmError::TypeMismatch),
                };
                frame.push(out)?;
            }
            Op::CanvasDraw => {
                let resolve_color = |val: Val| -> Result<mirui::ui::ThemedColor, VmError> {
                    val.as_themed_color_with(|idx| view.get_str(idx))
                };
                let (entity, op_opt) = match inst.aux {
                    0 => {
                        let entity = frame.pop()?.as_entity().ok_or(VmError::InvalidEntity)?;
                        (entity, None)
                    }
                    1 => {
                        let color = resolve_color(frame.pop()?)?;
                        let h = frame.pop()?.as_fixed()?;
                        let w = frame.pop()?.as_fixed()?;
                        let y = frame.pop()?.as_fixed()?;
                        let x = frame.pop()?.as_fixed()?;
                        let entity = frame.pop()?.as_entity().ok_or(VmError::InvalidEntity)?;
                        (
                            entity,
                            Some(mirui::ui::widgets::CanvasOp::FillRect {
                                x,
                                y,
                                w,
                                h,
                                radius: Fixed::ZERO,
                                color,
                            }),
                        )
                    }
                    2 => {
                        let color = resolve_color(frame.pop()?)?;
                        let radius = frame.pop()?.as_fixed()?;
                        let h = frame.pop()?.as_fixed()?;
                        let w = frame.pop()?.as_fixed()?;
                        let y = frame.pop()?.as_fixed()?;
                        let x = frame.pop()?.as_fixed()?;
                        let entity = frame.pop()?.as_entity().ok_or(VmError::InvalidEntity)?;
                        (
                            entity,
                            Some(mirui::ui::widgets::CanvasOp::FillRect {
                                x,
                                y,
                                w,
                                h,
                                radius,
                                color,
                            }),
                        )
                    }
                    3 => {
                        let color = resolve_color(frame.pop()?)?;
                        let width = frame.pop()?.as_fixed()?;
                        let radius = frame.pop()?.as_fixed()?;
                        let h = frame.pop()?.as_fixed()?;
                        let w = frame.pop()?.as_fixed()?;
                        let y = frame.pop()?.as_fixed()?;
                        let x = frame.pop()?.as_fixed()?;
                        let entity = frame.pop()?.as_entity().ok_or(VmError::InvalidEntity)?;
                        (
                            entity,
                            Some(mirui::ui::widgets::CanvasOp::StrokeRect {
                                x,
                                y,
                                w,
                                h,
                                radius,
                                width,
                                color,
                            }),
                        )
                    }
                    4 => {
                        let color = resolve_color(frame.pop()?)?;
                        let r = frame.pop()?.as_fixed()?;
                        let cy = frame.pop()?.as_fixed()?;
                        let cx = frame.pop()?.as_fixed()?;
                        let entity = frame.pop()?.as_entity().ok_or(VmError::InvalidEntity)?;
                        (
                            entity,
                            Some(mirui::ui::widgets::CanvasOp::FillCircle { cx, cy, r, color }),
                        )
                    }
                    5 => {
                        let color = resolve_color(frame.pop()?)?;
                        let width = frame.pop()?.as_fixed()?;
                        let r = frame.pop()?.as_fixed()?;
                        let cy = frame.pop()?.as_fixed()?;
                        let cx = frame.pop()?.as_fixed()?;
                        let entity = frame.pop()?.as_entity().ok_or(VmError::InvalidEntity)?;
                        (
                            entity,
                            Some(mirui::ui::widgets::CanvasOp::StrokeCircle {
                                cx,
                                cy,
                                r,
                                width,
                                color,
                            }),
                        )
                    }
                    6 => {
                        let color = resolve_color(frame.pop()?)?;
                        let width = frame.pop()?.as_fixed()?;
                        let y2 = frame.pop()?.as_fixed()?;
                        let x2 = frame.pop()?.as_fixed()?;
                        let y1 = frame.pop()?.as_fixed()?;
                        let x1 = frame.pop()?.as_fixed()?;
                        let entity = frame.pop()?.as_entity().ok_or(VmError::InvalidEntity)?;
                        (
                            entity,
                            Some(mirui::ui::widgets::CanvasOp::Line {
                                x1,
                                y1,
                                x2,
                                y2,
                                width,
                                color,
                            }),
                        )
                    }
                    7 => {
                        let color = resolve_color(frame.pop()?)?;
                        let width = frame.pop()?.as_fixed()?;
                        let end_deg = frame.pop()?.as_fixed()?;
                        let start_deg = frame.pop()?.as_fixed()?;
                        let r = frame.pop()?.as_fixed()?;
                        let cy = frame.pop()?.as_fixed()?;
                        let cx = frame.pop()?.as_fixed()?;
                        let entity = frame.pop()?.as_entity().ok_or(VmError::InvalidEntity)?;
                        (
                            entity,
                            Some(mirui::ui::widgets::CanvasOp::Arc {
                                cx,
                                cy,
                                r,
                                start_deg,
                                end_deg,
                                width,
                                color,
                            }),
                        )
                    }
                    _ => return Err(VmError::TypeMismatch),
                };
                if !crate::runtime::is_entity_owned_by_module(world, entity, module_id) {
                    return Err(VmError::InvalidEntity);
                }
                const MAX_CANVAS_OPS: usize = 2048;
                let canvas = world
                    .get_mut::<mirui::ui::widgets::Canvas>(entity)
                    .ok_or(VmError::TypeMismatch)?;
                match op_opt {
                    None => canvas.clear(),
                    Some(op) => {
                        if canvas.ops.len() >= MAX_CANVAS_OPS {
                            return Err(VmError::ResourceLimitExceeded);
                        }
                        canvas.ops.push(op);
                    }
                }
                mirui::ui::property::invalidate_for_change(
                    world,
                    entity,
                    mirui::ui::property::PropertyChange::Visual,
                );
            }
            Op::ThemeOp => match inst.aux {
                0 => {
                    let color_val = frame.pop()?;
                    let themed = color_val.as_themed_color_with(|idx| view.get_str(idx))?;
                    let resolved = world
                        .resource::<mirui::ui::Theme>()
                        .map_or(mirui::types::Color::rgb(255, 255, 255), |t| {
                            themed.resolve(t)
                        });
                    frame.push(Val::color(resolved))?;
                }
                1 => {
                    let theme_id = world
                        .resource::<mirui::ui::Theme>()
                        .map_or("dark", |t| t.id().as_str());
                    let id_str = if theme_id == "dynamic" {
                        rt.active_palette_id.as_deref().unwrap_or("dynamic")
                    } else {
                        theme_id
                    };
                    let offset = u16::try_from(rt.scratch.len())
                        .map_err(|_| VmError::ScratchBufferOverflow)?;
                    let length =
                        u16::try_from(id_str.len()).map_err(|_| VmError::ScratchBufferOverflow)?;
                    rt.scratch.push_str_bounded(id_str)?;
                    frame.push(Val::scratch_str(offset, length))?;
                }
                2 => {
                    let name_val = frame.pop()?;
                    let name =
                        resolve_str_val(module_id, name_val, view, &rt.scratch, &rt.string_slots)?;
                    let theme_opt = world
                        .resource::<mirui::ui::theme::ThemeCatalog>()
                        .and_then(|cat| cat.iter().find(|t| t.id().as_str() == name).cloned())
                        .or_else(|| match name {
                            "dark" => Some(mirui::ui::Theme::dark()),
                            "light" => Some(mirui::ui::Theme::light()),
                            _ => None,
                        });
                    if let Some(theme) = theme_opt {
                        rt.active_palette_id = None;
                        let _ = mirui::ui::theme::apply_theme(world, theme);
                    }
                }
                3 => {
                    use mirui::ui::ColorToken;
                    let error = frame.pop()?.as_color()?;
                    let outline = frame.pop()?.as_color()?;
                    let on_surface_variant = frame.pop()?.as_color()?;
                    let on_surface = frame.pop()?.as_color()?;
                    let secondary = frame.pop()?.as_color()?;
                    let primary = frame.pop()?.as_color()?;
                    let surface_variant = frame.pop()?.as_color()?;
                    let surface = frame.pop()?.as_color()?;
                    let id_val = frame.pop()?;
                    let id_str =
                        resolve_str_val(module_id, id_val, view, &rt.scratch, &rt.string_slots)?;
                    if id_str.len() > 64 {
                        return Err(VmError::ScratchBufferOverflow);
                    }
                    let id_owned = alloc::string::String::from(id_str);
                    let theme = mirui::ui::Theme::dark()
                        .with_info(mirui::ui::theme::ThemeInfo::new(
                            "dynamic",
                            "Dynamic",
                            "Dynamic module palette",
                        ))
                        .with(ColorToken::Surface, surface)
                        .with(ColorToken::SurfaceVariant, surface_variant)
                        .with(ColorToken::Primary, primary)
                        .with(ColorToken::Secondary, secondary)
                        .with(ColorToken::OnSurface, on_surface)
                        .with(ColorToken::OnSurfaceVariant, on_surface_variant)
                        .with(ColorToken::Outline, outline)
                        .with(ColorToken::Error, error);
                    rt.active_palette_id = Some(id_owned);
                    mirui::ui::theme::apply_ephemeral_theme(world, theme);
                }
                _ => return Err(VmError::TypeMismatch),
            },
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
                let val = format_into_scratch(
                    &mut rt.scratch,
                    module_id,
                    view,
                    inst.imm,
                    &fmt_args[..argc],
                    &rt.string_slots,
                )?;
                frame.push(val)?;
            }
            Op::ApplyProp => {
                let val = frame.pop()?;
                let target_val = frame.pop()?;
                let entity = resolve_owned_entity(world, module_id, target_val, ctx)?;
                rt.apply_prop_by_id(
                    world, module_id, entity, inst.imm, val, view, &rt.arena, None,
                )?;
            }
            Op::ApplyTextScratch => {
                let text_val = frame.pop()?;
                let target_val = frame.pop()?;
                let entity = resolve_owned_entity(world, module_id, target_val, ctx)?;
                let text =
                    resolve_str_val(module_id, text_val, view, &rt.scratch, &rt.string_slots)?;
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
                if field == 4 {
                    frame.push(ctx.event_origin.map_or(Val::NONE, Val::from_entity))?;
                    continue;
                }
                let val = ctx
                    .event_fields
                    .get(field)
                    .copied()
                    .ok_or(VmError::TypeMismatch)?;
                frame.push(val)?;
            }
            Op::MountBlueprint => {
                let parent_val = frame.pop()?;
                let parent = resolve_mount_parent(world, module_id, parent_val, ctx)?;
                let mut compose_args = ctx.compose_args;
                let fwd_count = if inst.aux > 0 {
                    usize::from(inst.aux).min(8)
                } else {
                    usize::from(hdr.arity).saturating_sub(1).min(8)
                };
                for (i, slot) in compose_args.iter_mut().take(fwd_count).enumerate() {
                    *slot = frame.locals[1 + i];
                }
                let spawned = rt.mount_blueprint_nested(
                    world,
                    module_id,
                    parent,
                    inst.imm,
                    compose_args,
                    fuel,
                    depth + 1,
                )?;
                frame.push(Val::from_entity(spawned))?;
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
                let slot_id = rt.alloc_signal(module_id, init)?;
                frame.push(Val::signal(slot_id))?;
            }
            Op::SignalGet => {
                let sig_val = frame.pop()?;
                let slot_id = sig_val.as_signal_slot()?;
                let val = rt.signal_get(module_id, slot_id, inst.aux == 0)?;
                frame.push(val)?;
            }
            Op::SignalSet => {
                let new_val = frame.pop()?;
                let sig_val = frame.pop()?;
                let slot_id = sig_val.as_signal_slot()?;
                rt.signal_set(module_id, slot_id, new_val, inst.aux == 1)?;
            }
            Op::WrapErr => {
                let payload = frame.pop()?;
                frame.push(Val::wrap_err(payload))?;
            }
            Op::IsOk => {
                let val = frame.pop()?;
                frame.push(Val::bool(val.is_ok()))?;
            }
            Op::IsErr => {
                let val = frame.pop()?;
                frame.push(Val::bool(val.is_err()))?;
            }
            Op::UnwrapErr => {
                let val = frame.pop()?;
                if !val.is_err() {
                    return Err(VmError::TypeMismatch);
                }
                frame.push(val.unwrap_err())?;
            }
            Op::MakeEnumPayload => {
                let payload = frame.pop()?;
                frame.push(Val::enum_payload(inst.imm, payload)?)?;
            }
            Op::EnumDiscriminant => {
                let val = frame.pop()?;
                frame.push(Val::u32(val.enum_discriminant()?))?;
            }
            Op::EnumUnwrapPayload => {
                let val = frame.pop()?;
                frame.push(val.enum_unwrap_payload()?)?;
            }
            Op::StrNew => {
                let init_val = frame.pop()?;
                let slot_id = match init_val.tag_enum() {
                    Some(ValTag::ConstStr) => {
                        let s = view.get_str(init_val.flags).ok_or(VmError::TypeMismatch)?;
                        rt.alloc_string_slot(module_id, s)?
                    }
                    Some(ValTag::ScratchStr) => {
                        let mut buf = [0u8; crate::runtime::MAX_STRING_SLOT_BYTES];
                        let take = {
                            let s = rt
                                .scratch
                                .slice(init_val.data as u16, init_val.flags)
                                .ok_or(VmError::TypeMismatch)?;
                            let n = clamp_utf8_len_exec(s, buf.len());
                            buf[..n].copy_from_slice(&s.as_bytes()[..n]);
                            n
                        };
                        let s = core::str::from_utf8(&buf[..take])
                            .map_err(|_| VmError::TypeMismatch)?;
                        rt.alloc_string_slot(module_id, s)?
                    }
                    Some(ValTag::Handle) if init_val.as_string_slot().is_ok() => {
                        let src_id = init_val.as_string_slot()?;
                        let mut buf = [0u8; crate::runtime::MAX_STRING_SLOT_BYTES];
                        let take = {
                            let s = rt.string_get(module_id, src_id)?;
                            let n = clamp_utf8_len_exec(s, buf.len());
                            buf[..n].copy_from_slice(&s.as_bytes()[..n]);
                            n
                        };
                        let s = core::str::from_utf8(&buf[..take])
                            .map_err(|_| VmError::TypeMismatch)?;
                        rt.alloc_string_slot(module_id, s)?
                    }
                    Some(ValTag::Unit) => rt.alloc_string_slot(module_id, "")?,
                    _ => return Err(VmError::TypeMismatch),
                };
                frame.push(Val::string_slot(slot_id))?;
            }
            Op::StrAssign => {
                let src_val = frame.pop()?;
                let dst_val = frame.pop()?;
                let dst_slot = dst_val.as_string_slot()?;
                let _ = assign_str_val_into_slot(rt, module_id, view, dst_slot, src_val)?;
                frame.push(dst_val)?;
            }
            Op::StrPush => {
                let suffix_val = frame.pop()?;
                let dst_val = frame.pop()?;
                let dst_slot = dst_val.as_string_slot()?;
                let _ = push_str_val_into_slot(rt, module_id, view, dst_slot, suffix_val)?;
            }
            Op::StrClear => {
                let dst_val = frame.pop()?;
                let dst_slot = dst_val.as_string_slot()?;
                let _ = rt.string_clear_in_place(module_id, dst_slot)?;
            }
            Op::StrLen => {
                let val = frame.pop()?;
                let s = resolve_str_val(module_id, val, view, &rt.scratch, &rt.string_slots)?;
                frame.push(Val::u32(s.len() as u32))?;
            }
            Op::StrEq => {
                let b = frame.pop()?;
                let a = frame.pop()?;
                let sa = resolve_str_val(module_id, a, view, &rt.scratch, &rt.string_slots)?;
                let sb = resolve_str_val(module_id, b, view, &rt.scratch, &rt.string_slots)?;
                frame.push(Val::bool(sa == sb))?;
            }
            Op::I32ToU32 => {
                let v = frame.pop()?;
                match v.tag_enum() {
                    Some(ValTag::I32 | ValTag::U32) => frame.push(Val::u32(v.data))?,
                    _ => return Err(VmError::TypeMismatch),
                }
            }
            Op::U32ToI32 => {
                let v = frame.pop()?;
                match v.tag_enum() {
                    Some(ValTag::I32 | ValTag::U32) => frame.push(Val::i32(v.data as i32))?,
                    _ => return Err(VmError::TypeMismatch),
                }
            }
            Op::SaturatingAdd => {
                let b = frame.pop()?;
                let a = frame.pop()?;
                match (a.tag_enum(), b.tag_enum()) {
                    (Some(ValTag::I32), Some(ValTag::I32)) => {
                        frame.push(Val::i32(a.as_i32()?.saturating_add(b.as_i32()?)))?;
                    }
                    (Some(ValTag::U32), Some(ValTag::U32)) => {
                        frame.push(Val::u32(a.data.saturating_add(b.data)))?;
                    }
                    _ => return Err(VmError::TypeMismatch),
                }
            }
            Op::SaturatingSub => {
                let b = frame.pop()?;
                let a = frame.pop()?;
                match (a.tag_enum(), b.tag_enum()) {
                    (Some(ValTag::I32), Some(ValTag::I32)) => {
                        frame.push(Val::i32(a.as_i32()?.saturating_sub(b.as_i32()?)))?;
                    }
                    (Some(ValTag::U32), Some(ValTag::U32)) => {
                        frame.push(Val::u32(a.data.saturating_sub(b.data)))?;
                    }
                    _ => return Err(VmError::TypeMismatch),
                }
            }
            Op::BitNot => {
                let v = frame.pop()?;
                match v.tag_enum() {
                    Some(ValTag::I32) => frame.push(Val::i32(!v.as_i32()?))?,
                    Some(ValTag::U32) => frame.push(Val::u32(!v.data))?,
                    _ => return Err(VmError::TypeMismatch),
                }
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
    let slot_id = if aux == 0xff {
        if let Some(slot) = ctx.default_model_slot {
            slot
        } else {
            rt.get_module(module_id)
                .and_then(|m| m.model_slots.first().copied())
                .ok_or(VmError::ModelSlotNotFound)?
        }
    } else if aux >= 0x80 {
        let local_idx = usize::from(aux & 0x7f);
        if local_idx < MAX_LOCALS {
            let local = frame.locals[local_idx];
            if local.tag == ValTag::Handle as u8 && local.aux == HandleKind::ModelSlot as u8 {
                ModelSlotId(local.data)
            } else {
                return Err(VmError::ModelSlotNotFound);
            }
        } else {
            return Err(VmError::ModelSlotNotFound);
        }
    } else {
        rt.get_module(module_id)
            .and_then(|m| m.model_slots.get(usize::from(aux)).copied())
            .ok_or(VmError::ModelSlotNotFound)?
    };
    let slot = rt
        .get_model_slot(slot_id)
        .ok_or(VmError::ModelSlotNotFound)?;
    if slot.owner_module != Some(module_id) {
        return Err(VmError::ModelSlotNotFound);
    }
    Ok(slot_id)
}

fn decode_entity_with_ctx(val: Val, ctx: ExecContext) -> Result<Entity, VmError> {
    if let Some(approx) = val.as_entity() {
        if let Some(self_e) = ctx.self_entity
            && self_e.id == approx.id
            && (self_e.generation & 0x00ff_ffff) == approx.generation
        {
            return Ok(self_e);
        }
        return Ok(approx);
    }
    if val.tag == ValTag::Unit as u8
        && let Some(entity) = ctx.self_entity
    {
        return Ok(entity);
    }
    Err(VmError::InvalidEntity)
}

/// Resolve an entity targeted by `Op::ApplyProp` / `Op::ApplyTextScratch`:
/// must be alive AND owned by `module_id` (prevents sandbox escape to host root).
fn resolve_owned_entity(
    world: &World,
    module_id: ModuleId,
    val: Val,
    ctx: ExecContext,
) -> Result<Entity, VmError> {
    let entity = decode_entity_with_ctx(val, ctx)?;
    if !world.is_alive(entity) {
        return Err(VmError::InvalidEntity);
    }
    if !crate::runtime::is_entity_owned_by_module(world, entity, module_id) {
        return Err(VmError::InvalidEntity);
    }
    Ok(entity)
}

/// Resolve a parent entity for `Op::MountBlueprint`: allows the explicitly granted
/// host parent (`ctx.self_entity`) or any widget owned by `module_id`.
fn resolve_mount_parent(
    world: &World,
    module_id: ModuleId,
    val: Val,
    ctx: ExecContext,
) -> Result<Entity, VmError> {
    let entity = decode_entity_with_ctx(val, ctx)?;
    if !world.is_alive(entity) {
        return Err(VmError::InvalidEntity);
    }
    if ctx.self_entity == Some(entity)
        || crate::runtime::is_entity_owned_by_module(world, entity, module_id)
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

fn is_string_val(val: Val) -> bool {
    matches!(val.tag_enum(), Some(ValTag::ConstStr | ValTag::ScratchStr))
        || val.as_string_slot().is_ok()
}

fn assign_str_val_into_slot(
    rt: &mut VmRuntime,
    module_id: ModuleId,
    view: ModuleView<'_>,
    dst_slot: u32,
    src_val: Val,
) -> Result<bool, VmError> {
    match src_val.tag_enum() {
        Some(ValTag::ConstStr) => {
            let s = view.get_str(src_val.flags).ok_or(VmError::TypeMismatch)?;
            rt.string_assign_in_place(module_id, dst_slot, s)
        }
        Some(ValTag::ScratchStr) => {
            let start = src_val.data as usize;
            let len = usize::from(src_val.flags);
            let src = rt
                .scratch
                .slice(start as u16, len as u16)
                .ok_or(VmError::TypeMismatch)?;
            let slot = rt
                .string_slots
                .get_mut(dst_slot as usize)
                .and_then(|s| s.as_mut())
                .filter(|s| s.owner_module == module_id)
                .ok_or(VmError::TypeMismatch)?;
            let take = clamp_utf8_len_exec(src, crate::runtime::MAX_STRING_SLOT_BYTES);
            let slice = &src[..take];
            if slot.buf.as_str() == slice {
                return Ok(false);
            }
            slot.buf.clear();
            slot.buf.push_str(slice);
            Ok(true)
        }
        Some(ValTag::Handle) if src_val.as_string_slot().is_ok() => {
            let src_slot = src_val.as_string_slot()?;
            if src_slot == dst_slot {
                let _ = rt.string_get(module_id, dst_slot)?;
                return Ok(false);
            }
            let src_idx = src_slot as usize;
            let dst_idx = dst_slot as usize;
            if src_idx >= rt.string_slots.len() || dst_idx >= rt.string_slots.len() {
                return Err(VmError::TypeMismatch);
            }
            let (src_opt, dst_opt) = if src_idx < dst_idx {
                let (left, right) = rt.string_slots.split_at_mut(dst_idx);
                (&left[src_idx], &mut right[0])
            } else {
                let (left, right) = rt.string_slots.split_at_mut(src_idx);
                (&right[0], &mut left[dst_idx])
            };
            let src_slot_ref = src_opt
                .as_ref()
                .filter(|s| s.owner_module == module_id)
                .ok_or(VmError::TypeMismatch)?;
            let dst = dst_opt
                .as_mut()
                .filter(|s| s.owner_module == module_id)
                .ok_or(VmError::TypeMismatch)?;
            let src_s = src_slot_ref.buf.as_str();
            if dst.buf.as_str() == src_s {
                return Ok(false);
            }
            dst.buf.clear();
            dst.buf.push_str(src_s);
            Ok(true)
        }
        _ => Err(VmError::TypeMismatch),
    }
}

fn push_str_val_into_slot(
    rt: &mut VmRuntime,
    module_id: ModuleId,
    view: ModuleView<'_>,
    dst_slot: u32,
    suffix_val: Val,
) -> Result<bool, VmError> {
    match suffix_val.tag_enum() {
        Some(ValTag::ConstStr) => {
            let s = view
                .get_str(suffix_val.flags)
                .ok_or(VmError::TypeMismatch)?;
            rt.string_push_in_place(module_id, dst_slot, s)
        }
        Some(ValTag::ScratchStr) => {
            let src = rt
                .scratch
                .slice(suffix_val.data as u16, suffix_val.flags)
                .ok_or(VmError::TypeMismatch)?;
            let slot = rt
                .string_slots
                .get_mut(dst_slot as usize)
                .and_then(|s| s.as_mut())
                .filter(|s| s.owner_module == module_id)
                .ok_or(VmError::TypeMismatch)?;
            let rem = crate::runtime::MAX_STRING_SLOT_BYTES.saturating_sub(slot.buf.len());
            let take = clamp_utf8_len_exec(src, rem);
            if take == 0 {
                return Ok(false);
            }
            slot.buf.push_str(&src[..take]);
            Ok(true)
        }
        Some(ValTag::Handle) if suffix_val.as_string_slot().is_ok() => {
            let src_slot = suffix_val.as_string_slot()?;
            if src_slot == dst_slot {
                let mut buf = [0u8; crate::runtime::MAX_STRING_SLOT_BYTES];
                let take = {
                    let s = rt.string_get(module_id, src_slot)?;
                    let n = clamp_utf8_len_exec(s, buf.len());
                    buf[..n].copy_from_slice(&s.as_bytes()[..n]);
                    n
                };
                let s = core::str::from_utf8(&buf[..take]).map_err(|_| VmError::TypeMismatch)?;
                return rt.string_push_in_place(module_id, dst_slot, s);
            }
            let src_idx = src_slot as usize;
            let dst_idx = dst_slot as usize;
            if src_idx >= rt.string_slots.len() || dst_idx >= rt.string_slots.len() {
                return Err(VmError::TypeMismatch);
            }
            let (src_opt, dst_opt) = if src_idx < dst_idx {
                let (left, right) = rt.string_slots.split_at_mut(dst_idx);
                (&left[src_idx], &mut right[0])
            } else {
                let (left, right) = rt.string_slots.split_at_mut(src_idx);
                (&right[0], &mut left[dst_idx])
            };
            let src_slot_ref = src_opt
                .as_ref()
                .filter(|s| s.owner_module == module_id)
                .ok_or(VmError::TypeMismatch)?;
            let dst = dst_opt
                .as_mut()
                .filter(|s| s.owner_module == module_id)
                .ok_or(VmError::TypeMismatch)?;
            let src_s = src_slot_ref.buf.as_str();
            let rem = crate::runtime::MAX_STRING_SLOT_BYTES.saturating_sub(dst.buf.len());
            let take = clamp_utf8_len_exec(src_s, rem);
            if take == 0 {
                return Ok(false);
            }
            dst.buf.push_str(&src_s[..take]);
            Ok(true)
        }
        _ => Err(VmError::TypeMismatch),
    }
}

fn clamp_utf8_len_exec(s: &str, max_bytes: usize) -> usize {
    if s.len() <= max_bytes {
        return s.len();
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    end
}

pub(crate) fn format_into_scratch(
    scratch: &mut ScratchBuf,
    module_id: ModuleId,
    view: ModuleView<'_>,
    spec_idx: u16,
    args: &[Val],
    string_slots: &[Option<crate::runtime::DynamicStringSlot>],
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
                    Some(ValTag::ScratchStr) => {
                        scratch.copy_internal_slice(arg.data as u16, arg.flags)?;
                    }
                    Some(ValTag::Handle) if arg.as_string_slot().is_ok() => {
                        let sid = arg.as_string_slot()?;
                        let s = string_slots
                            .get(sid as usize)
                            .and_then(|o| o.as_ref())
                            .filter(|slot| slot.owner_module == module_id)
                            .map(|slot| slot.buf.as_str())
                            .ok_or(VmError::TypeMismatch)?;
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
    module_id: ModuleId,
    val: Val,
    view: ModuleView<'a>,
    scratch: &'a ScratchBuf,
    string_slots: &'a [Option<crate::runtime::DynamicStringSlot>],
) -> Result<&'a str, VmError> {
    match val.tag_enum() {
        Some(ValTag::ConstStr | ValTag::ScratchStr) => val.as_transient_str(view, scratch),
        Some(ValTag::Handle) if val.as_string_slot().is_ok() => {
            let sid = val.as_string_slot()?;
            string_slots
                .get(sid as usize)
                .and_then(|o| o.as_ref())
                .filter(|slot| slot.owner_module == module_id)
                .map(|slot| slot.buf.as_str())
                .ok_or(VmError::TypeMismatch)
        }
        _ => Err(VmError::TypeMismatch),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_val_to_prop(
    world: &mut World,
    module_id: ModuleId,
    entity: Entity,
    prop_id: PropId,
    val: Val,
    view: ModuleView<'_>,
    arena: &TempArena,
    scratch: &ScratchBuf,
    string_slots: &[Option<crate::runtime::DynamicStringSlot>],
    initial: Option<bool>,
) -> Result<(), VmError> {
    use mirui::ui::property::{Property, prop};
    macro_rules! binding {
        ($property:ident, $value:expr) => {{
            if let Some(initial) = initial {
                prop::$property::apply_binding(world, entity, $value, initial);
                return Ok(());
            }
        }};
    }
    macro_rules! numeric_bindings {
        ($convert:ident; $($property:ident),+) => {
            match prop_id {
                $(PropId::$property => binding!($property, val.$convert()?),)+
                _ => {}
            }
        };
    }
    numeric_bindings!(as_fixed; BorderWidth, BorderRadius, TranslateX, TranslateY, ScaleX, ScaleY, RotateDeg);
    numeric_bindings!(as_dimension; Width, Height, MinWidth, MaxWidth, MinHeight, MaxHeight, Left, Top, RowGap, ColumnGap);
    match prop_id {
        PropId::BackgroundColor => binding!(
            BackgroundColor,
            val.as_themed_color_with(|idx| view.get_str(idx))?
        ),
        PropId::BorderColor => binding!(
            BorderColor,
            val.as_themed_color_with(|idx| view.get_str(idx))?
        ),
        PropId::TextColor => binding!(
            TextColor,
            val.as_themed_color_with(|idx| view.get_str(idx))?
        ),
        PropId::ButtonNormalColor => binding!(
            ButtonNormalColor,
            val.as_themed_color_with(|idx| view.get_str(idx))?
        ),
        PropId::FontSize => binding!(
            FontSize,
            mirui::ui::FontSize::pixels(val.as_u32()?.min(u32::from(u16::MAX)) as u16)
        ),
        PropId::Visible => binding!(Visible, val.as_bool()?),
        PropId::Opacity => binding!(Opacity, val.as_u32()?.min(255) as u8),
        _ => {}
    }
    let dyn_val = match prop_id {
        PropId::TextContent
        | PropId::ImageSource
        | PropId::Class
        | PropId::FontFamily
        | PropId::Paragraph
        | PropId::PageTransition
        | PropId::MirrorSource
        | PropId::IconPath => DynamicPropValue::Str(resolve_str_val(
            module_id,
            val,
            view,
            scratch,
            string_slots,
        )?),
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
        PropId::Opacity
        | PropId::LazyListItems
        | PropId::AlignItems
        | PropId::JustifyContent
        | PropId::TabBarCount
        | PropId::TabBarSelected
        | PropId::ImageCompositeMode => DynamicPropValue::U32(val.as_u32()?),
        PropId::ProgressValue
        | PropId::SliderValue
        | PropId::SliderMin
        | PropId::SliderMax
        | PropId::TabBarIndicatorHeight
        | PropId::LazyListExtent
        | PropId::BorderWidth
        | PropId::TranslateX
        | PropId::TranslateY
        | PropId::ScaleX
        | PropId::ScaleY
        | PropId::RotateDeg
        | PropId::BorderRadius => DynamicPropValue::Fixed(val.as_fixed()?),
        PropId::BackgroundColor
        | PropId::BorderColor
        | PropId::TextColor
        | PropId::ButtonNormalColor
        | PropId::ButtonPressedColor
        | PropId::TabBarIndicatorColor
        | PropId::SliderTrackColor
        | PropId::SliderFillColor
        | PropId::SliderThumbColor
        | PropId::CheckboxUncheckedColor
        | PropId::CheckboxCheckedColor
        | PropId::SwitchOffColor
        | PropId::SwitchOnColor => {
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
            let dir = match val.as_u32()? {
                0 => mirui::ui::layout::FlexDirection::Row,
                1 => mirui::ui::layout::FlexDirection::Column,
                2 => mirui::ui::layout::FlexDirection::Stack,
                _ => return Err(VmError::TypeMismatch),
            };
            DynamicPropValue::FlexDirection(dir)
        }
        PropId::Transform => DynamicPropValue::Transform(val.as_transform(view, arena)?),
        PropId::Origin => {
            if val.tag_enum() != Some(ValTag::TempArena) {
                return Err(VmError::TypeMismatch);
            }
            let Some(TempValue::Origin(origin)) = arena.get(val.aux) else {
                return Err(VmError::TypeMismatch);
            };
            DynamicPropValue::Origin(*origin)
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
