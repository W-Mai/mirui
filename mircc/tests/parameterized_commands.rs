//! End-to-end tests for parameterized command chains (`commands.stage(&stage).transfer(..)`,
//! `commands.stage(&stage).attach(..)`, value-argument accessors, and error diagnostics).

use mircc::Compiler;
use mirui::api::NativeApi;
use mirui::app::App;
use mirvm::runtime::{MirvmAppExt, VmRuntime};

mod ext_stage {
    use mirui::__macro_support::DeferredCommands;
    use mirui::ecs::{CommandCommitError, DeferredOperation, Entity, World};

    #[mirui::model(export)]
    #[derive(Clone)]
    pub struct Stage {
        #[observe]
        pub id: i32,
    }

    #[mirui::model]
    impl Stage {
        pub fn new(id: i32) -> Self {
            Self { id }
        }
    }

    #[mirui::component]
    #[mirui::native(component)]
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Marker {
        pub stage_id: i32,
        pub tag: i32,
    }

    #[mirui::native(resource(writable))]
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Log {
        pub attached: i32,
        pub transferred: i32,
        pub sent_channel: i32,
        pub sent_value: i32,
    }

    pub trait StageCommandsExt<'queue> {
        fn stage<'a>(&'a mut self, stage: &'a StageHandle) -> StageCmds<'a, 'queue>;
        fn channel<'a>(&'a mut self, channel: i32) -> ChannelCmds<'a, 'queue>;
    }

    impl<'queue> StageCommandsExt<'queue> for DeferredCommands<'queue> {
        fn stage<'a>(&'a mut self, stage: &'a StageHandle) -> StageCmds<'a, 'queue> {
            StageCmds {
                commands: self,
                stage,
            }
        }
        fn channel<'a>(&'a mut self, channel: i32) -> ChannelCmds<'a, 'queue> {
            ChannelCmds {
                commands: self,
                channel,
            }
        }
    }

    pub struct StageCmds<'a, 'queue> {
        commands: &'a mut DeferredCommands<'queue>,
        stage: &'a StageHandle,
    }

    impl StageCmds<'_, '_> {
        pub fn attach(&mut self, entity: Entity, tag: i32) {
            self.commands.enqueue(AttachOp {
                stage_id: self.stage.id(),
                entity,
                tag,
            });
        }

        pub fn transfer(&mut self, entity: Entity) {
            self.commands.enqueue(TransferOp {
                stage_id: self.stage.id(),
                entity,
            });
        }
    }

    pub struct ChannelCmds<'a, 'queue> {
        commands: &'a mut DeferredCommands<'queue>,
        channel: i32,
    }

    impl ChannelCmds<'_, '_> {
        pub fn send(&mut self, value: i32) {
            self.commands.enqueue(SendOp {
                channel: self.channel,
                value,
            });
        }
    }

    struct AttachOp {
        stage_id: i32,
        entity: Entity,
        tag: i32,
    }

    impl DeferredOperation for AttachOp {
        fn apply(self, world: &mut World) -> Result<(), CommandCommitError> {
            world.insert(
                self.entity,
                Marker {
                    stage_id: self.stage_id,
                    tag: self.tag,
                },
            );
            if let Some(log) = world.resource_mut::<Log>() {
                log.attached = self.stage_id * 100 + self.tag;
            }
            Ok(())
        }
    }

    struct TransferOp {
        stage_id: i32,
        entity: Entity,
    }

    impl DeferredOperation for TransferOp {
        fn apply(self, world: &mut World) -> Result<(), CommandCommitError> {
            if let Some(m) = world.get_mut::<Marker>(self.entity) {
                m.stage_id = self.stage_id;
            }
            if let Some(log) = world.resource_mut::<Log>() {
                log.transferred = self.stage_id;
            }
            Ok(())
        }
    }

    struct SendOp {
        channel: i32,
        value: i32,
    }

    impl DeferredOperation for SendOp {
        fn apply(self, world: &mut World) -> Result<(), CommandCommitError> {
            if let Some(log) = world.resource_mut::<Log>() {
                log.sent_channel = self.channel;
                log.sent_value = self.value;
            }
            Ok(())
        }
    }

    #[doc(hidden)]
    #[allow(non_camel_case_types)]
    pub struct __native_commands_StageCmds(());

    impl __native_commands_StageCmds {
        fn attach<A: mirui::api::NativeAbi>(
            cx: &mut A::Cx<'_>,
            args: &[A::Slot],
            out: &mut [A::Slot],
        ) -> Result<(), A::Trap> {
            use mirui::api::{ApiType, ApiValue};
            let s0 = <StageHandle as ApiType>::SLOTS;
            let s1 = <Entity as ApiType>::SLOTS;
            let s2 = <i32 as ApiType>::SLOTS;
            mirui::api::__check_slots::<A>(s0 + s1 + s2, args.len())?;
            mirui::api::__check_slots::<A>(0, out.len())?;
            let stage = <StageHandle as ApiValue>::read::<A>(cx, &args[..s0], 0)?;
            let entity = <Entity as ApiValue>::read::<A>(cx, &args[s0..s0 + s1], s0)?;
            let tag = <i32 as ApiValue>::read::<A>(cx, &args[s0 + s1..], s0 + s1)?;
            let mut commands = A::commands(cx)?;
            commands.stage(&stage).attach(entity, tag);
            Ok(())
        }

        fn transfer<A: mirui::api::NativeAbi>(
            cx: &mut A::Cx<'_>,
            args: &[A::Slot],
            out: &mut [A::Slot],
        ) -> Result<(), A::Trap> {
            use mirui::api::{ApiType, ApiValue};
            let s0 = <StageHandle as ApiType>::SLOTS;
            let s1 = <Entity as ApiType>::SLOTS;
            mirui::api::__check_slots::<A>(s0 + s1, args.len())?;
            mirui::api::__check_slots::<A>(0, out.len())?;
            let stage = <StageHandle as ApiValue>::read::<A>(cx, &args[..s0], 0)?;
            let entity = <Entity as ApiValue>::read::<A>(cx, &args[s0..], s0)?;
            let mut commands = A::commands(cx)?;
            commands.stage(&stage).transfer(entity);
            Ok(())
        }

        fn send<A: mirui::api::NativeAbi>(
            cx: &mut A::Cx<'_>,
            args: &[A::Slot],
            out: &mut [A::Slot],
        ) -> Result<(), A::Trap> {
            use mirui::api::{ApiType, ApiValue};
            let s0 = <i32 as ApiType>::SLOTS;
            let s1 = <i32 as ApiType>::SLOTS;
            mirui::api::__check_slots::<A>(s0 + s1, args.len())?;
            mirui::api::__check_slots::<A>(0, out.len())?;
            let channel = <i32 as ApiValue>::read::<A>(cx, &args[..s0], 0)?;
            let value = <i32 as ApiValue>::read::<A>(cx, &args[s0..], s0)?;
            let mut commands = A::commands(cx)?;
            commands.channel(channel).send(value);
            Ok(())
        }
    }

    impl mirui::api::NativeFragment for __native_commands_StageCmds {
        type Desc = &'static [mirui::api::FnDesc];
        const DESC: &'static [mirui::api::FnDesc] = &[
            mirui::api::FnDesc {
                name: "stage.attach",
                receiver: mirui::api::Receiver::None,
                params: &[
                    mirui::api::ParamDesc {
                        name: "stage",
                        ty: mirui::api::TyRef::Ref(&<StageHandle as mirui::api::ApiType>::TY),
                    },
                    mirui::api::ParamDesc {
                        name: "entity",
                        ty: <Entity as mirui::api::ApiType>::TY,
                    },
                    mirui::api::ParamDesc {
                        name: "tag",
                        ty: <i32 as mirui::api::ApiType>::TY,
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
                        ty: mirui::api::TyRef::Ref(&<StageHandle as mirui::api::ApiType>::TY),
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
            mirui::api::FnDesc {
                name: "channel.send",
                receiver: mirui::api::Receiver::None,
                params: &[
                    mirui::api::ParamDesc {
                        name: "channel",
                        ty: <i32 as mirui::api::ApiType>::TY,
                    },
                    mirui::api::ParamDesc {
                        name: "value",
                        ty: <i32 as mirui::api::ApiType>::TY,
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
                    Self::send::<A>,
                ]
            }
        }
    }

    mirui::native_manifest! {
        pub ExtStage;
        version = 1;
        types: [Marker, Log];
        resources: [Log];
        commands: [StageCmds];
        components: [Marker];
        models: [Stage];
    }
}

#[test]
fn parameterized_command_chains_pass_accessor_args_to_native_thunks() {
    let src = r#"
use parameterized_commands::{Marker, Stage};
use mirui::ecs::Entity;

#[model]
pub struct Holder {
    pub stage_a: model!(owned Stage),
    pub stage_b: model!(owned Stage),
    #[observe]
    pub step: i32,
}

#[model]
impl Holder {
    pub fn new() -> Self {
        Self {
            stage_a: Stage::new(3).into(),
            stage_b: Stage::new(7).into(),
            step: 0,
        }
    }

    pub fn advance(&mut self) {
        self.step += 1;
    }
}

#[compose(export)]
pub fn panel() -> Entity {
    ui! {
        View (id: "target")
    }
}

#[system(export)]
pub fn drive(
    holder: model!(Holder),
    q: query!(Entity, Marker),
    commands: commands!(),
) {
    let stage_a = holder.stage_a();
    let stage_b = holder.stage_b();
    let stage_b_ref = &stage_b;
    for (e, _) in q {
        if holder.step() == 0 {
            commands.stage(&stage_a).attach(e, 19);
            commands.channel(4).send(99);
        } else {
            commands.stage(stage_b_ref).transfer(e);
        }
    }
    holder.advance();
}
"#;

    let compiler = Compiler::new().with_api(ext_stage::ExtStage::description());
    let compiled = compiler
        .compile_str(src)
        .unwrap_or_else(|e| panic!("compile failed: {e}"));
    let module = mirvm::Module::from_mrvm(compiled.mrvm_bytes).expect("verify module");

    let mut app = App::headless(16, 16);
    app.with_default_widgets();
    app.world.insert_resource(ext_stage::Log::default());
    app.world.insert_resource(
        VmRuntime::new()
            .with_native_api::<ext_stage::ExtStage>()
            .unwrap(),
    );
    let root = app.spawn_root().id();
    let handle = app.load_module(&module).expect("load module");
    VmRuntime::mount(&mut app.world, root, handle.id(), "panel", &[]).expect("mount");
    app.step();
    let target = app
        .world
        .resource::<mirui::ui::IdMap>()
        .and_then(|map| map.get("target"))
        .expect("target entity");
    app.world.insert(
        target,
        ext_stage::Marker {
            stage_id: 0,
            tag: 0,
        },
    );
    app.add_system(handle.system("drive").unwrap());

    // Step 1: runs `commands.stage(&stage_a).attach(e, 19)` and `commands.channel(4).send(99)`.
    app.step();
    let m1 = *app.world.get::<ext_stage::Marker>(target).unwrap();
    let log1 = *app.world.resource::<ext_stage::Log>().unwrap();
    assert_eq!(
        m1,
        ext_stage::Marker {
            stage_id: 3,
            tag: 19
        }
    );
    assert_eq!(log1.attached, 319);
    assert_eq!(log1.sent_channel, 4);
    assert_eq!(log1.sent_value, 99);
    assert_eq!(log1.transferred, 0);

    // Step 2: runs `commands.stage(stage_b_ref).transfer(e)` with stage_b (id = 7).
    app.step();
    let m2 = *app.world.get::<ext_stage::Marker>(target).unwrap();
    let log2 = *app.world.resource::<ext_stage::Log>().unwrap();
    assert_eq!(
        m2,
        ext_stage::Marker {
            stage_id: 7,
            tag: 19
        }
    );
    assert_eq!(log2.transferred, 7);
}

#[test]
fn parameterized_command_chain_rejects_wrong_arity_and_unknown_name() {
    let compiler = Compiler::new().with_api(ext_stage::ExtStage::description());

    let wrong_arity = r#"
use parameterized_commands::Marker;
use mirui::ecs::Entity;

#[system]
pub fn bad(q: query!(Entity, Marker), commands: commands!()) {
    for (e, _) in q {
        commands.stage().transfer(e);
    }
}
"#;
    let err = compiler
        .compile_str(wrong_arity)
        .expect_err("missing stage argument must be rejected");
    assert!(
        err.to_string().contains("argument"),
        "expected arity diagnostic, got: {err}"
    );

    let unknown = r#"
use parameterized_commands::Marker;
use mirui::ecs::Entity;

#[system]
pub fn bad(q: query!(Entity, Marker), commands: commands!()) {
    for (e, _) in q {
        commands.stage(1).nonexistent(e);
    }
}
"#;
    let err = compiler
        .compile_str(unknown)
        .expect_err("unknown command chain must be rejected");
    assert!(
        err.to_string().contains("stage.nonexistent"),
        "expected unknown command diagnostic, got: {err}"
    );
}
