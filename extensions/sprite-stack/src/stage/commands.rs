use super::{Members, Membership, StackStageHandle, members};
use crate::{StackVisual, StackVisualInput, visual::OnModelRetirement};
use alloc::rc::Rc;
use mirui::{
    __macro_support::DeferredCommands,
    core::{model::BindingOwner, reactive::Effect},
    ecs::{CommandCommitError, DeferredOperation, Entity, IntoBundle, World},
};

/// StackStage operations on Mirui's deferred command batch.
pub trait StackStageCommands<'queue> {
    fn stage<'a>(&'a mut self, stage: &'a StackStageHandle) -> StageCommands<'a, 'queue>;
}

impl<'queue> StackStageCommands<'queue> for DeferredCommands<'queue> {
    fn stage<'a>(&'a mut self, stage: &'a StackStageHandle) -> StageCommands<'a, 'queue> {
        StageCommands {
            commands: self,
            stage,
        }
    }
}

/// Target stage for a group of ECS operations.
pub struct StageCommands<'a, 'queue> {
    commands: &'a mut DeferredCommands<'queue>,
    stage: &'a StackStageHandle,
}

impl StageCommands<'_, '_> {
    /// Create an entity and attach its visual during command commit.
    pub fn spawn<B: IntoBundle + 'static>(
        &mut self,
        bundle: B,
        visual: impl Into<StackVisualInput>,
    ) {
        self.commands.enqueue(Spawn {
            stage: self.stage.clone(),
            bundle,
            visual: visual.into(),
        });
    }

    /// Attach a visual to an existing entity from the current World.
    pub fn attach(&mut self, entity: Entity, visual: impl Into<StackVisualInput>) {
        self.commands.enqueue(Attach {
            stage: self.stage.clone(),
            entity,
            visual: visual.into(),
        });
    }

    /// Move an existing stage member and its visual to this stage.
    pub fn transfer(&mut self, entity: Entity) {
        self.commands.enqueue(Transfer {
            stage: self.stage.clone(),
            entity,
        });
    }
}

/// Native command fragment exposing `stage.attach` and `stage.transfer`.
#[doc(hidden)]
#[allow(non_camel_case_types)]
pub struct __native_commands_StageCommands(());

impl __native_commands_StageCommands {
    fn attach<A: mirui::api::NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        use mirui::api::{ApiType, ApiValue};
        let stage_slots = <StackStageHandle as ApiType>::SLOTS;
        let entity_slots = <Entity as ApiType>::SLOTS;
        let visual_slots = <StackVisualInput as ApiType>::SLOTS;
        mirui::api::__check_slots::<A>(stage_slots + entity_slots + visual_slots, args.len())?;
        mirui::api::__check_slots::<A>(0, out.len())?;
        let stage = <StackStageHandle as ApiValue>::read::<A>(cx, &args[..stage_slots], 0)?;
        let entity = <Entity as ApiValue>::read::<A>(
            cx,
            &args[stage_slots..stage_slots + entity_slots],
            stage_slots,
        )?;
        let visual = <StackVisualInput as ApiValue>::read::<A>(
            cx,
            &args[stage_slots + entity_slots..],
            stage_slots + entity_slots,
        )?;
        let mut commands = A::commands(cx)?;
        commands.stage(&stage).attach(entity, visual);
        Ok(())
    }

    fn transfer<A: mirui::api::NativeAbi>(
        cx: &mut A::Cx<'_>,
        args: &[A::Slot],
        out: &mut [A::Slot],
    ) -> Result<(), A::Trap> {
        use mirui::api::{ApiType, ApiValue};
        let stage_slots = <StackStageHandle as ApiType>::SLOTS;
        let entity_slots = <Entity as ApiType>::SLOTS;
        mirui::api::__check_slots::<A>(stage_slots + entity_slots, args.len())?;
        mirui::api::__check_slots::<A>(0, out.len())?;
        let stage = <StackStageHandle as ApiValue>::read::<A>(cx, &args[..stage_slots], 0)?;
        let entity = <Entity as ApiValue>::read::<A>(
            cx,
            &args[stage_slots..stage_slots + entity_slots],
            stage_slots,
        )?;
        let mut commands = A::commands(cx)?;
        commands.stage(&stage).transfer(entity);
        Ok(())
    }
}

impl mirui::api::NativeFragment for __native_commands_StageCommands {
    type Desc = &'static [mirui::api::FnDesc];
    const DESC: &'static [mirui::api::FnDesc] = &[
        mirui::api::FnDesc {
            name: "stage.attach",
            receiver: mirui::api::Receiver::None,
            params: &[
                mirui::api::ParamDesc {
                    name: "stage",
                    ty: mirui::api::TyRef::Ref(&<StackStageHandle as mirui::api::ApiType>::TY),
                },
                mirui::api::ParamDesc {
                    name: "entity",
                    ty: <Entity as mirui::api::ApiType>::TY,
                },
                mirui::api::ParamDesc {
                    name: "visual",
                    ty: mirui::api::TyRef::Into(&<StackVisualInput as mirui::api::ApiType>::TY),
                },
            ],
            ret: mirui::api::TyRef::Unit,
            caps: mirui::api::Caps::COMMANDS,
            is_const: false,
            erased: &[],
        },
        mirui::api::FnDesc {
            name: "stage.transfer",
            receiver: mirui::api::Receiver::None,
            params: &[
                mirui::api::ParamDesc {
                    name: "stage",
                    ty: mirui::api::TyRef::Ref(&<StackStageHandle as mirui::api::ApiType>::TY),
                },
                mirui::api::ParamDesc {
                    name: "entity",
                    ty: <Entity as mirui::api::ApiType>::TY,
                },
            ],
            ret: mirui::api::TyRef::Unit,
            caps: mirui::api::Caps::COMMANDS,
            is_const: false,
            erased: &[],
        },
    ];

    fn thunks<A: mirui::api::NativeAbi>() -> &'static [mirui::api::Thunk<A>] {
        const {
            &[
                Self::attach::<A> as mirui::api::Thunk<A>,
                Self::transfer::<A>,
            ]
        }
    }
}

fn finish_mount(
    world: &mut World,
    entity: Entity,
    stage: Rc<Members>,
    owner: BindingOwner,
    effect: Option<Effect>,
) {
    let visual = world
        .get_mut::<StackVisual>(entity)
        .expect("installed visual");
    visual.membership = Some(Membership {
        members: stage.clone(),
        entity,
        _effect: effect,
    });
    stage.insert(entity, owner);
    stage.publish();
}

struct Spawn<B> {
    stage: StackStageHandle,
    bundle: B,
    visual: StackVisualInput,
}

impl<B: IntoBundle + 'static> DeferredOperation for Spawn<B> {
    fn apply(self, world: &mut World) -> Result<(), CommandCommitError> {
        let (stage, owner) = members(&self.stage, world)?;
        stage.check_capacity()?;
        self.visual.check(world)?;
        let entity = world.spawn_empty();
        self.bundle.spawn_into(world, entity);
        if !world.is_alive(entity) {
            return Err(CommandCommitError::MissingTarget { entity });
        }
        // The visual argument owns the live stage attachment.
        world.remove::<StackVisual>(entity);
        let effect = match self
            .visual
            .install(world, entity, OnModelRetirement::Despawn)
        {
            Ok(effect) => effect,
            Err(error) => {
                world.despawn(entity);
                return Err(error);
            }
        };
        finish_mount(world, entity, stage, owner, effect);
        Ok(())
    }
}

struct Attach {
    stage: StackStageHandle,
    entity: Entity,
    visual: StackVisualInput,
}

impl DeferredOperation for Attach {
    fn apply(self, world: &mut World) -> Result<(), CommandCommitError> {
        let entity = self.entity;
        if !world.is_alive(entity) {
            return Err(CommandCommitError::MissingTarget { entity });
        }
        if world.has::<StackVisual>(entity) {
            return Err(CommandCommitError::OperationRejected {
                operation: "occupied stack visual",
            });
        }
        let (stage, owner) = members(&self.stage, world)?;
        stage.check_capacity()?;
        self.visual.check(world)?;
        let effect = self
            .visual
            .install(world, entity, OnModelRetirement::Detach)?;
        finish_mount(world, entity, stage, owner, effect);
        Ok(())
    }
}

struct Transfer {
    stage: StackStageHandle,
    entity: Entity,
}

impl DeferredOperation for Transfer {
    fn apply(self, world: &mut World) -> Result<(), CommandCommitError> {
        let entity = self.entity;
        if !world.is_alive(entity) {
            return Err(CommandCommitError::MissingTarget { entity });
        }
        let (stage, owner) = members(&self.stage, world)?;
        let source = world
            .get::<StackVisual>(entity)
            .and_then(|visual| visual.membership.as_ref())
            .ok_or(CommandCommitError::MissingSource {
                entity,
                source: "stack stage member",
            })?;
        if Rc::ptr_eq(&stage, &source.members) {
            return Ok(());
        }
        stage.check_capacity()?;
        let source = world
            .get_mut::<StackVisual>(entity)
            .and_then(|visual| visual.membership.as_mut())
            .expect("checked stage member");
        let previous = core::mem::replace(&mut source.members, stage.clone());
        previous.remove(entity);
        stage.insert(entity, owner);
        previous.publish();
        stage.publish();
        Ok(())
    }
}
