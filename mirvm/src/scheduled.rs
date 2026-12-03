use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::rc::{Rc, Weak};
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use mirui::__macro_support::{
    DeferredCommands, ScopeWorldAccess, TimerSchedule, WorldToken, dynamic_deferred_system,
    dynamic_world_timer, reschedule_timer,
};

use mirui::app::{App, RendererFactory, Setup};
use mirui::core::timer::Timer;
use mirui::ecs::{
    CommandCommitError, CommandError, DeferredOperation, Entity, MonoClock, System, World,
};
use mirui::surface::Surface;
use mirui::ui::{StyleSheet, UiScope};

use crate::exec::ExecContext;
use crate::format::{
    ExportKind, INIT_HOST_MODEL, INIT_MODEL_SLOT, ModuleView, SystemDesc, TIMER_MODE_AFTER,
    TIMER_MODE_EVERY, TIMER_MODE_REPEAT, TIMER_MODE_UNTIL,
};
use crate::resources::sync_token_now;
use crate::runtime::{LoadedModule, VmComponentIndex, install_pending_effects};
use crate::val::{HandleKind, ValTag};
use crate::{ComposeTarget, FnId, Module, ModuleId, MountSpec, Val, VmError, VmRuntime};
use mirui_schema::ecs::BuiltinCompId;

/// An exported installer and its captured arguments.
/// A bare module ID, handle, or resource token selects the `setup` export.
#[derive(Clone, Debug)]
pub struct InstallSpec {
    mount: MountSpec,
    owner: Option<WorldToken>,
}

impl<T> From<T> for InstallSpec
where
    MountSpec: From<T>,
{
    fn from(spec: T) -> Self {
        let mut mount = MountSpec::from(spec);
        if let ComposeTarget::Named {
            namespace: None,
            entry,
        } = &mut mount.target
        {
            mount.target = ComposeTarget::Named {
                namespace: Some(core::mem::replace(entry, Cow::Borrowed("setup"))),
                entry: Cow::Borrowed("setup"),
            };
        }
        Self { mount, owner: None }
    }
}

impl From<ModuleId> for InstallSpec {
    fn from(id: ModuleId) -> Self {
        Self::from(ComposeTarget::from(id))
    }
}

/// A live module instance owned by the application that loaded it.
#[derive(Clone)]
pub struct ModuleHandle {
    id: ModuleId,
    live: Rc<RefCell<Option<Module>>>,
    owner: WorldToken,
}

impl core::fmt::Debug for ModuleHandle {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ModuleHandle")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl ModuleHandle {
    pub(crate) fn for_world(world: &World, id: ModuleId) -> Option<Self> {
        let module = world.resource::<VmRuntime>()?.get_module(id)?;
        Some(Self {
            id,
            live: Rc::clone(&module.live),
            owner: world.into(),
        })
    }

    pub fn id(&self) -> ModuleId {
        self.id
    }

    /// Mount an exported compose entry in the owning application.
    pub fn mount<E: Into<Cow<'static, str>>>(
        &self,
        entry: E,
    ) -> impl FnOnce(&mut UiScope<'_>) -> Entity + use<E> {
        self.mount_with(entry, &[])
    }

    /// Mount an exported compose entry with captured arguments.
    pub fn mount_with<E: Into<Cow<'static, str>>>(
        &self,
        entry: E,
        args: &[Val],
    ) -> impl FnOnce(&mut UiScope<'_>) -> Entity + use<E> {
        let owner = self.owner;
        let spec = MountSpec::from((ComposeTarget::Instance(self.id, entry.into()), args));
        let mount = crate::mount(spec);
        move |scope: &mut UiScope<'_>| {
            assert_eq!(
                owner,
                WorldToken::from(&*scope.__mirui_world()),
                "module belongs to another application"
            );
            mount(scope)
        }
    }

    /// Extract a native system from the current module revision.
    pub fn system(&self, name: &str) -> Result<System, VmError> {
        self.system_with(name, &[])
    }

    pub fn system_with(&self, name: &str, args: &[Val]) -> Result<System, VmError> {
        self.binding(name, args, ExportKind::System)?
            .into_system(self.owner)
    }

    /// Extract a native timer from the current module revision.
    pub fn timer(&self, name: &str) -> Result<Timer, VmError> {
        self.timer_with(name, &[])
    }

    pub fn timer_with(&self, name: &str, args: &[Val]) -> Result<Timer, VmError> {
        self.binding(name, args, ExportKind::Timer)?
            .into_timer(self.owner)
    }

    fn binding(
        &self,
        name: &str,
        args: &[Val],
        kind: ExportKind,
    ) -> Result<Rc<DynamicBinding>, VmError> {
        let live = self.live.borrow();
        let view = live
            .as_ref()
            .and_then(Module::view)
            .ok_or(VmError::ModuleNotFound)?;
        let (desc, signature) = lookup(view, name, kind, false)?;
        let resolved = resolve(view, None, desc, args, None)?;
        let spec = (
            ComposeTarget::Instance(self.id, Cow::Owned(name.into())),
            args,
        )
            .into();
        Ok(Rc::new(DynamicBinding::new(
            view, spec, kind, signature, resolved, None,
        )))
    }
}

impl From<&ModuleHandle> for ModuleId {
    fn from(handle: &ModuleHandle) -> Self {
        handle.id
    }
}

impl From<ModuleHandle> for ModuleId {
    fn from(handle: ModuleHandle) -> Self {
        handle.id
    }
}

impl From<&ModuleHandle> for InstallSpec {
    fn from(handle: &ModuleHandle) -> Self {
        Self {
            mount: MountSpec::from(ComposeTarget::from(handle.id)),
            owner: Some(handle.owner),
        }
    }
}

impl From<ModuleHandle> for InstallSpec {
    fn from(handle: ModuleHandle) -> Self {
        Self::from(&handle)
    }
}

macro_rules! install_handle_tuple {
    ([$($generic:tt)*] $($arg:ident : $ty:ty),+) => {
        impl<$($generic)*> From<(&ModuleHandle, $($ty),+)> for InstallSpec {
            fn from((handle, $($arg),+): (&ModuleHandle, $($ty),+)) -> Self {
                Self {
                    mount: MountSpec::from((handle.id, $($arg),+)),
                    owner: Some(handle.owner),
                }
            }
        }
    };
}

install_handle_tuple!([] entry: &'static str);
install_handle_tuple!([] entry: String);
install_handle_tuple!([A: crate::IntoVal] arg: A);
install_handle_tuple!([A: crate::IntoVal] entry: &'static str, arg: A);
install_handle_tuple!([] entry: &'static str, args: &[Val]);

enum SetupRegistration {
    System(Rc<DynamicBinding>, System),
    Timer(Rc<DynamicBinding>, Timer),
    StyleSheet(StyleSheet),
}

#[derive(Default)]
pub(crate) struct PendingInstall {
    registrations: Vec<SetupRegistration>,
    sheets: Vec<Option<StyleSheet>>,
}

impl PendingInstall {
    pub(crate) fn new_style_sheet(&mut self) -> Result<Val, VmError> {
        let index = u32::try_from(self.sheets.len()).map_err(|_| VmError::ScratchBufferOverflow)?;
        self.sheets.push(Some(StyleSheet::new()));
        Ok(Val::handle(HandleKind::InstallStyleSheet, index))
    }

    fn sheet_slot(&mut self, handle: Val) -> Result<&mut Option<StyleSheet>, VmError> {
        if handle.tag_enum() != Some(ValTag::Handle)
            || handle.aux != HandleKind::InstallStyleSheet as u8
        {
            return Err(VmError::TypeMismatch);
        }
        self.sheets
            .get_mut(handle.data as usize)
            .ok_or(VmError::TypeMismatch)
    }

    pub(crate) fn add_style_class(
        &mut self,
        handle: Val,
        view: ModuleView<'_>,
        descriptor: u16,
    ) -> Result<(), VmError> {
        let sheet = self
            .sheet_slot(handle)?
            .as_mut()
            .ok_or(VmError::TypeMismatch)?;
        let (name, rule) = crate::style_class::decode(view, descriptor)?;
        sheet.set(Cow::Owned(name.into()), rule);
        Ok(())
    }

    pub(crate) fn install_style_sheet(&mut self, handle: Val) -> Result<(), VmError> {
        let sheet = self
            .sheet_slot(handle)?
            .take()
            .ok_or(VmError::TypeMismatch)?;
        self.registrations
            .push(SetupRegistration::StyleSheet(sheet));
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct Resolved {
    desc: SystemDesc,
    args: [Val; 4],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Schedule {
    System(u8),
    Timer { mode: u8, period: u32, aux: u32 },
}

impl Schedule {
    fn from_desc(desc: SystemDesc) -> Self {
        if desc.timer {
            Self::Timer {
                mode: desc.slot,
                period: desc.timer_period_ms,
                aux: desc.timer_aux,
            }
        } else {
            Self::System(desc.slot)
        }
    }

    fn timer(self) -> Option<TimerSchedule> {
        let Self::Timer { mode, period, aux } = self else {
            return None;
        };
        Some(match mode {
            TIMER_MODE_AFTER => TimerSchedule::after(period),
            TIMER_MODE_EVERY => TimerSchedule::every(period),
            TIMER_MODE_REPEAT => {
                if aux == 0 {
                    return None;
                }
                TimerSchedule::repeat(aux, period)
            }
            TIMER_MODE_UNTIL => TimerSchedule::until(aux, period),
            _ => return None,
        })
    }
}

fn lookup(
    view: ModuleView<'_>,
    name: &str,
    kind: ExportKind,
    private: bool,
) -> Result<(SystemDesc, u64), VmError> {
    if let Some(export) = (0..view.export_count())
        .filter_map(|i| view.get_export(i))
        .find(|export| export.kind == kind && view.get_str(export.name_str_idx) == Some(name))
    {
        let desc = view
            .get_system(export.target_idx)
            .ok_or(VmError::FunctionNotFound)?;
        return Ok((desc, export.sig_hash));
    }
    if private {
        return (0..view.system_count())
            .filter_map(|i| view.get_system(i))
            .find(|desc| {
                !desc.install
                    && desc.timer == (kind == ExportKind::Timer)
                    && view.get_str(desc.name_str_idx) == Some(name)
            })
            .map(|desc| (desc, 0))
            .ok_or(VmError::FunctionNotFound);
    }
    Err(VmError::FunctionNotFound)
}

fn parameter_name(view: ModuleView<'_>, desc: SystemDesc, i: usize) -> Option<&str> {
    let index = desc.init_param_models[i];
    match desc.init_param_types[i] {
        INIT_MODEL_SLOT => view
            .iter_models()
            .nth(usize::from(index))
            .flatten()
            .and_then(|model| view.get_str(model.name_str_idx)),
        INIT_HOST_MODEL => view
            .get_import(index)
            .and_then(|import| view.get_str(import.name_str_idx)),
        _ => None,
    }
}

fn is_handle(arg: Val, kind: HandleKind) -> bool {
    arg.tag == ValTag::Handle as u8 && arg.aux == kind as u8
}

fn resolve(
    view: ModuleView<'_>,
    runtime: Option<(&VmRuntime, &LoadedModule)>,
    desc: SystemDesc,
    supplied: &[Val],
    previous: Option<&DynamicBinding>,
) -> Result<Resolved, VmError> {
    let mut args = [Val::UNIT; 4];
    let mut supplied = supplied.iter().copied().peekable();
    for (i, arg) in args
        .iter_mut()
        .enumerate()
        .take(usize::from(desc.init_param_count))
    {
        let index = desc.init_param_models[i];
        let tag = desc.init_param_types[i];
        let matches_signature = previous.is_none_or(|binding| {
            tag == binding.init_types[i]
                && parameter_name(view, desc, i) == binding.init_names[i].as_deref()
        });
        if !matches_signature {
            return Err(VmError::TypeMismatch);
        }
        *arg = match tag {
            INIT_MODEL_SLOT => {
                parameter_name(view, desc, i).ok_or(VmError::ModelSlotNotFound)?;
                let model = runtime
                    .map(|(_, loaded)| {
                        loaded
                            .model_slots
                            .get(usize::from(index))
                            .ok_or(VmError::ModelSlotNotFound)
                    })
                    .transpose()?;
                let expected = Val::handle(HandleKind::ModelSlot, model.map_or(0, |slot| slot.0));
                if supplied
                    .peek()
                    .is_some_and(|v| is_handle(*v, HandleKind::ModelSlot))
                {
                    let provided = supplied.next().expect("peeked argument");
                    if model.is_some() && provided != expected {
                        return Err(VmError::ModelSlotNotFound);
                    }
                }
                expected
            }
            INIT_HOST_MODEL => {
                let provided = supplied.next().ok_or(VmError::TypeMismatch)?;
                let expected = Val::handle(HandleKind::HostModel, u32::from(index));
                let name = parameter_name(view, desc, i).ok_or(VmError::TypeMismatch)?;
                if !is_handle(provided, HandleKind::HostModel)
                    || (previous.is_none() && provided != expected)
                {
                    return Err(VmError::TypeMismatch);
                }
                if let Some((rt, _)) = runtime {
                    rt.registry
                        .find_host_model(name)
                        .ok_or(VmError::ImportNotLinked { index })?;
                }
                expected
            }
            _ => {
                let provided = supplied
                    .next()
                    .filter(|v| v.tag == tag)
                    .ok_or(VmError::TypeMismatch)?;
                if tag == ValTag::ConstStr as u8 {
                    if let Some(binding) = previous {
                        let text = binding.init_strings[i]
                            .as_deref()
                            .ok_or(VmError::TypeMismatch)?;
                        let index = (0..view.string_count())
                            .find(|&idx| view.get_str(idx) == Some(text))
                            .ok_or(VmError::TypeMismatch)?;
                        *arg = Val::const_str(index);
                        continue;
                    }
                    view.get_str(provided.flags).ok_or(VmError::TypeMismatch)?;
                }
                if tag == ValTag::Enum as u8 {
                    if previous.is_none() && provided.flags != index {
                        return Err(VmError::TypeMismatch);
                    }
                    Val::enum_val(index, provided.data)
                } else {
                    provided
                }
            }
        };
    }
    if supplied.next().is_some()
        || previous.is_some_and(|p| p.init_param_count != desc.init_param_count)
    {
        return Err(VmError::TypeMismatch);
    }
    Ok(Resolved { desc, args })
}

/// The binding shared by the native system and timer callback adapters.
pub(crate) struct DynamicBinding {
    module: ModuleId,
    name: Cow<'static, str>,
    kind: ExportKind,
    schedule: Cell<Schedule>,
    system_slot: Option<mirui::ecs::SystemSlot>,
    supplied: [Val; 8],
    supplied_len: u8,
    init_param_count: u8,
    init_types: [u8; 4],
    init_names: [Option<Box<str>>; 4],
    init_strings: [Option<Box<str>>; 4],
    signature: u64,
    private: bool,
    module_position: Cell<Option<usize>>,
    revision: Cell<u64>,
    resolved: Cell<Option<Resolved>>,
    faulted: Cell<bool>,
    timer_entity: Cell<Option<Entity>>,
}

impl DynamicBinding {
    fn extract(world: &mut World, spec: MountSpec, kind: ExportKind) -> Result<Self, VmError> {
        let (target, supplied, supplied_len) = spec.into_parts();
        if supplied_len > 4 {
            return Err(VmError::TypeMismatch);
        }
        let (module, name) = match target {
            ComposeTarget::Instance(module, name) => (module, name),
            ComposeTarget::Named {
                namespace: Some(token),
                entry,
            } => (
                sync_token_now(world, &token).ok_or(VmError::ModuleNotFound)?,
                entry,
            ),
            ComposeTarget::Named {
                namespace: None, ..
            } => return Err(VmError::ModuleNotFound),
        };
        let rt = world
            .resource::<VmRuntime>()
            .ok_or(VmError::ModuleNotFound)?;
        let position = rt.module_position(module).ok_or(VmError::ModuleNotFound)?;
        let loaded = rt.module_at(position).ok_or(VmError::ModuleNotFound)?;
        let (desc, signature) = lookup(loaded.view(), &name, kind, false)?;
        Self::from_desc(
            rt,
            position,
            (
                ComposeTarget::Instance(module, name),
                &supplied[..usize::from(supplied_len)],
            )
                .into(),
            kind,
            desc,
            signature,
        )
    }

    fn from_desc(
        rt: &VmRuntime,
        position: usize,
        spec: MountSpec,
        kind: ExportKind,
        desc: SystemDesc,
        signature: u64,
    ) -> Result<Self, VmError> {
        let loaded = rt.module_at(position).ok_or(VmError::ModuleNotFound)?;
        let view = loaded.view();
        let resolved = resolve(view, Some((rt, loaded)), desc, spec.args(), None)?;
        Ok(Self::new(
            view,
            spec,
            kind,
            signature,
            resolved,
            Some((position, loaded.revision)),
        ))
    }

    fn new(
        view: ModuleView<'_>,
        spec: MountSpec,
        kind: ExportKind,
        signature: u64,
        resolved: Resolved,
        location: Option<(usize, u64)>,
    ) -> Self {
        let (target, supplied, supplied_len) = spec.into_parts();
        let ComposeTarget::Instance(module, name) = target else {
            unreachable!("dynamic binding requires a module instance");
        };
        let desc = resolved.desc;
        Self {
            module,
            name,
            kind,
            schedule: Cell::new(Schedule::from_desc(desc)),
            system_slot: desc.system_slot(),
            supplied,
            supplied_len,
            init_param_count: desc.init_param_count,
            init_types: desc.init_param_types,
            init_names: core::array::from_fn(|i| parameter_name(view, desc, i).map(Box::from)),
            init_strings: resolved.args.map(|arg| {
                if arg.tag == ValTag::ConstStr as u8 {
                    view.get_str(arg.flags).map(Box::from)
                } else {
                    None
                }
            }),
            signature,
            private: !desc.exported,
            module_position: Cell::new(location.map(|(position, _)| position)),
            revision: Cell::new(location.map_or(0, |(_, revision)| revision)),
            resolved: Cell::new(location.map(|_| resolved)),
            faulted: Cell::new(false),
            timer_entity: Cell::new(None),
        }
    }

    fn register_timer_entity(self: &Rc<Self>, world: &mut World, entity: Entity) {
        self.timer_entity.set(Some(entity));
        if let Some(loaded) = world
            .resource_mut::<VmRuntime>()
            .and_then(|rt| rt.get_module_mut(self.module))
        {
            loaded.timer_bindings.retain(|weak| weak.strong_count() > 0);
            let weak = Rc::downgrade(self);
            if !loaded
                .timer_bindings
                .iter()
                .any(|existing| existing.ptr_eq(&weak))
            {
                loaded.timer_bindings.push(weak);
            }
        }
    }

    fn rebind(&self, rt: &VmRuntime, loaded: &LoadedModule) -> Option<(Schedule, TimerSchedule)> {
        self.revision.set(loaded.revision);
        self.faulted.set(false);
        let result = lookup(loaded.view(), &self.name, self.kind, self.private).and_then(
            |(desc, signature)| {
                if signature != self.signature {
                    return Err(VmError::TypeMismatch);
                }
                resolve(
                    loaded.view(),
                    Some((rt, loaded)),
                    desc,
                    &self.supplied[..usize::from(self.supplied_len)],
                    Some(self),
                )
            },
        );
        match result {
            Ok(resolved) => {
                let next_schedule = Schedule::from_desc(resolved.desc);
                let timer_update = if next_schedule != self.schedule.get() {
                    if self.kind == ExportKind::Timer {
                        next_schedule
                            .timer()
                            .map(|timer_schedule| (next_schedule, timer_schedule))
                    } else {
                        mirui::warn!(target: "mirvm::scheduler", "module {} export {} changed system order; retaining installed slot", self.module.0, self.name);
                        None
                    }
                } else {
                    None
                };
                self.resolved.set(Some(resolved));
                timer_update
            }
            Err(error) => {
                self.resolved.set(None);
                mirui::warn!(target: "mirvm::scheduler", "module {} export {} could not rebind: {}", self.module.0, self.name, error);
                None
            }
        }
    }

    fn idle(&self, world: &World, desc: SystemDesc) -> bool {
        desc.required_builtins[..usize::from(desc.required_builtin_count)]
            .iter()
            .any(|&id| {
                BuiltinCompId::from_u16(u16::from(id)).is_some_and(|component| {
                    !world.has_any_by_id(crate::ecs_bridge::component_type_id(component))
                })
            })
            || desc.required_locals[..usize::from(desc.required_local_count)]
                .iter()
                .any(|&id| {
                    world
                        .resource::<VmComponentIndex>()
                        .is_none_or(|index| index.count(self.module, id) == 0)
                })
    }

    fn trap(&self, error: VmError) {
        self.faulted.set(true);
        mirui::warn!(target: "mirvm::scheduler", "module {} export {} faulted: {}", self.module.0, self.name, error);
    }

    fn tick(
        self: &Rc<Self>,
        world: &mut World,
        entity: Option<Entity>,
        mut commands: DeferredCommands<'_>,
    ) {
        if let Some(entity) = entity
            && self.timer_entity.get() != Some(entity)
        {
            self.register_timer_entity(world, entity);
        }
        let timer_update = {
            let loaded = world.resource::<VmRuntime>().and_then(|rt| {
                if let Some(loaded) = self
                    .module_position
                    .get()
                    .and_then(|position| rt.module_at(position))
                    .filter(|m| m.id == self.module)
                {
                    return Some((rt, loaded));
                }
                // Find the initial position or recover after compaction on unload.
                if self.module_position.get().is_none() && self.revision.get() != 0 {
                    return None;
                }
                let updated = rt.module_position(self.module);
                self.module_position.set(updated);
                Some((rt, rt.module_at(updated?)?))
            });
            let Some((rt, loaded)) = loaded else {
                if let Some(entity) = entity {
                    commands.despawn(entity);
                }
                return;
            };
            if self.revision.get() != loaded.revision {
                self.rebind(rt, loaded)
            } else {
                None
            }
        };
        if let (Some(entity), Some((next_schedule, timer_schedule))) = (entity, timer_update) {
            let now_ms = world.resource::<MonoClock>().map(|clock| clock.now_ms());
            if let Some(timer) = world.get_mut::<Timer>(entity) {
                reschedule_timer(timer, timer_schedule, now_ms);
                self.schedule.set(next_schedule);
            }
        }
        let Some(resolved) = self.resolved.get().filter(|_| !self.faulted.get()) else {
            return;
        };
        if self.idle(world, resolved.desc) {
            return;
        }
        let result = VmRuntime::with_runtime_checked(world, false, |rt, world| {
            let ctx = ExecContext {
                self_entity: entity,
                ..ExecContext::default()
            };
            match rt.run_staged(
                world,
                self.module,
                FnId(resolved.desc.fn_idx),
                &resolved.args[..usize::from(resolved.desc.init_param_count)],
                ctx,
            ) {
                Ok(_) => Ok(rt.has_staged_commands()),
                Err(error) => {
                    rt.discard_staged_commands();
                    Err(error)
                }
            }
        });
        match result {
            Ok(true) => commands.enqueue(CommitVmCommands(Rc::clone(self))),
            Ok(false) => flush_reactive(world),
            Err(error) => {
                self.trap(error);
                flush_reactive(world);
            }
        }
    }
}

fn flush_reactive(world: &mut World) {
    install_pending_effects(world);
    mirui::core::reactive::flush_signal_dirty(world);
}

// Native command batches finish synchronously after each callback. Leave the
// payloads in the runtime's reusable buffers until the native queue commits.
struct CommitVmCommands(Rc<DynamicBinding>);

impl DeferredOperation for CommitVmCommands {
    fn apply(self, world: &mut World) -> Result<(), CommandCommitError> {
        if let Err(error) = VmRuntime::with_runtime_checked(world, false, |rt, world| {
            rt.flush_staged_commands_direct(world)
        }) {
            self.0.trap(error);
        }
        flush_reactive(world);
        Ok(())
    }
}

impl VmRuntime {
    /// Extract an exported VM system for installation with the native scheduler.
    pub fn module_system(world: &mut World, spec: impl Into<MountSpec>) -> Result<System, VmError> {
        Rc::new(DynamicBinding::extract(
            world,
            spec.into(),
            ExportKind::System,
        )?)
        .into_system(&*world)
    }

    /// Extract an exported VM timer for installation with the native timer scheduler.
    pub fn module_timer(world: &mut World, spec: impl Into<MountSpec>) -> Result<Timer, VmError> {
        Rc::new(DynamicBinding::extract(
            world,
            spec.into(),
            ExportKind::Timer,
        )?)
        .into_timer(&*world)
    }
}

impl DynamicBinding {
    fn into_system(self: Rc<Self>, owner: impl Into<WorldToken>) -> Result<System, VmError> {
        let slot = self.system_slot.ok_or(VmError::TypeMismatch)?;
        Ok(dynamic_deferred_system(
            "mirvm::system",
            slot,
            owner,
            Rc::new(move |world, commands| {
                self.tick(world, None, commands);
                Ok::<(), CommandError>(())
            }),
        ))
    }

    fn into_timer(self: Rc<Self>, owner: impl Into<WorldToken>) -> Result<Timer, VmError> {
        let schedule = self.schedule.get().timer().ok_or(VmError::TypeMismatch)?;
        Ok(dynamic_world_timer(
            schedule,
            owner,
            Rc::new(move |world, entity, commands| {
                self.tick(world, Some(entity), commands);
                Ok(())
            }),
        ))
    }
}

/// Waits for a resource-managed module on the application thread.
#[must_use = "poll the pending module to obtain its result"]
pub struct PendingModule {
    slot: Rc<RefCell<PendingSlot>>,
    token: Cow<'static, str>,
    owner: WorldToken,
}

#[derive(Default)]
pub(crate) struct PendingSlot {
    result: Option<Result<ModuleHandle, VmError>>,
    waker: Option<Waker>,
}

pub(crate) type PendingWaiter = Weak<RefCell<PendingSlot>>;

impl PendingSlot {
    pub(crate) fn complete(&mut self, result: Result<ModuleHandle, VmError>) -> Option<Waker> {
        self.result = Some(result);
        self.waker.take()
    }
}

impl PendingModule {
    pub(crate) fn new(world: &mut World, token: Cow<'static, str>) -> Self {
        let slot = Rc::new(RefCell::new(PendingSlot::default()));
        if crate::resources::watch_module(world, &token, Rc::downgrade(&slot)) {
            sync_token_now(world, &token);
        } else {
            slot.borrow_mut().complete(Err(VmError::ModuleNotFound));
        }
        Self {
            slot,
            token,
            owner: WorldToken::from(&*world),
        }
    }

    /// Advance resource loading with the owning application's resource driver.
    pub fn poll_ready<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
    ) -> Poll<Result<ModuleHandle, VmError>> {
        assert_eq!(
            self.owner,
            WorldToken::from(&app.world),
            "module belongs to another application"
        );
        if self.slot.borrow().result.is_none() {
            mirui::app::plugins::ResourcePlugin::poll_manager::<Module>(&app.world);
            sync_token_now(&mut app.world, &self.token);
        }
        self.slot
            .borrow_mut()
            .result
            .take()
            .map_or(Poll::Pending, Poll::Ready)
    }
}

impl Future for PendingModule {
    type Output = Result<ModuleHandle, VmError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut slot = self.slot.borrow_mut();
        if let Some(result) = slot.result.take() {
            return Poll::Ready(result);
        }
        if slot
            .waker
            .as_ref()
            .is_none_or(|waker| !waker.will_wake(cx.waker()))
        {
            slot.waker = Some(cx.waker().clone());
        }
        Poll::Pending
    }
}

impl VmRuntime {
    pub(crate) fn stage_setup_registration(
        &mut self,
        world: &World,
        module: ModuleId,
        index: u16,
        args: &[Val],
    ) -> Result<(), VmError> {
        if self.pending_install.is_none() {
            return Err(VmError::PermissionDenied);
        }
        let position = self
            .module_position(module)
            .ok_or(VmError::ModuleNotFound)?;
        let loaded = self.module_at(position).ok_or(VmError::ModuleNotFound)?;
        let view = loaded.view();
        let desc = view
            .get_system(index)
            .filter(|desc| !desc.install)
            .ok_or(VmError::FunctionNotFound)?;
        let kind = if desc.timer {
            ExportKind::Timer
        } else {
            ExportKind::System
        };
        let name = view
            .get_str(desc.name_str_idx)
            .ok_or(VmError::FunctionNotFound)?;
        let signature = lookup(view, name, kind, true)?.1;
        let spec = (
            ComposeTarget::Instance(module, Cow::Owned(name.into())),
            args,
        )
            .into();
        let binding = Rc::new(DynamicBinding::from_desc(
            self, position, spec, kind, desc, signature,
        )?);
        let registration = binding.into_registration(world.into())?;
        self.pending_install
            .as_mut()
            .ok_or(VmError::PermissionDenied)?
            .registrations
            .push(registration);
        Ok(())
    }
}

impl VmRuntime {
    pub(crate) fn resync_module_timers(&mut self, world: &mut World, mod_pos: usize) {
        if let Some(loaded) = self.module_at_mut(mod_pos) {
            loaded.timer_bindings.retain(|weak| weak.strong_count() > 0);
        }
        let now_ms = world.resource::<MonoClock>().map(|clock| clock.now_ms());
        let Some(loaded) = self.module_at(mod_pos) else {
            return;
        };
        for idx in 0..loaded.timer_bindings.len() {
            let Some(binding) = loaded.timer_bindings[idx].upgrade() else {
                continue;
            };
            let Some(entity) = binding.timer_entity.get() else {
                continue;
            };
            let Some(timer) = world.get_mut::<Timer>(entity) else {
                continue;
            };
            if let Some((next_schedule, timer_schedule)) = binding.rebind(self, loaded) {
                reschedule_timer(timer, timer_schedule, now_ms);
                binding.schedule.set(next_schedule);
            }
        }
    }

    /// Register scheduler exports that need no host-supplied arguments.
    #[doc(hidden)]
    pub fn install_scheduler_exports<B: Surface, F: RendererFactory<B>>(
        app: &mut App<B, F>,
        module: ModuleId,
    ) -> Result<(), VmError> {
        let world = &app.world;
        let rt = world
            .resource::<VmRuntime>()
            .ok_or(VmError::ModuleNotFound)?;
        let position = rt.module_position(module).ok_or(VmError::ModuleNotFound)?;
        let loaded = rt.module_at(position).ok_or(VmError::ModuleNotFound)?;
        let view = loaded.view();
        let owner = WorldToken::from(world);
        let mut registrations = Vec::new();
        for export in (0..view.export_count()).filter_map(|i| view.get_export(i)) {
            if !matches!(export.kind, ExportKind::System | ExportKind::Timer) {
                continue;
            }
            let desc = view
                .get_system(export.target_idx)
                .ok_or(VmError::FunctionNotFound)?;
            if desc.init_param_types[..usize::from(desc.init_param_count)]
                .iter()
                .any(|&tag| tag != INIT_MODEL_SLOT)
            {
                continue;
            }
            let name = view
                .get_str(export.name_str_idx)
                .ok_or(VmError::FunctionNotFound)?;
            let spec = ComposeTarget::Instance(module, Cow::Owned(name.into())).into();
            let binding =
                DynamicBinding::from_desc(rt, position, spec, export.kind, desc, export.sig_hash)?;
            registrations.push(Rc::new(binding).into_registration(owner)?);
        }
        app.install(|setup| apply_registrations(setup, registrations));
        Ok(())
    }
}

#[derive(PartialEq, Eq)]
enum InstalledArg {
    Value(Val),
    String(Box<str>),
    HostModel(Box<str>),
}

pub(crate) struct InstalledExport {
    kind: ExportKind,
    name: String,
    args: [InstalledArg; 4],
    len: u8,
}

// Scalar enum captures use the discriminant. Their table index can move on reload.
fn installation_value(mut value: Val) -> Val {
    if value.tag_enum() == Some(ValTag::Enum) {
        value.flags = 0;
    }
    value
}

impl DynamicBinding {
    fn into_registration(self: Rc<Self>, owner: WorldToken) -> Result<SetupRegistration, VmError> {
        if self.kind == ExportKind::Timer {
            let timer = Rc::clone(&self).into_timer(owner)?;
            Ok(SetupRegistration::Timer(self, timer))
        } else {
            let system = Rc::clone(&self).into_system(owner)?;
            Ok(SetupRegistration::System(self, system))
        }
    }

    fn record_installation(&self, setup: &mut Setup<'_>) -> bool {
        let Some(resolved) = self.resolved.get() else {
            return false;
        };
        let Some(loaded) = setup
            .__mirui_world()
            .resource_mut::<VmRuntime>()
            .and_then(|rt| rt.get_module_mut(self.module))
        else {
            return false;
        };
        // String and host-import indexes may move on reload.
        let argument = |i: usize| {
            if let Some(text) = self.init_strings[i].as_deref() {
                InstalledArg::String(Box::from(text))
            } else if self.init_types[i] == INIT_HOST_MODEL {
                InstalledArg::HostModel(Box::from(
                    self.init_names[i].as_deref().expect("resolved host model"),
                ))
            } else {
                InstalledArg::Value(installation_value(resolved.args[i]))
            }
        };
        let len = self.init_param_count;
        if loaded.installed_exports.iter().any(|export| {
            export.kind == self.kind
                && export.name == self.name
                && export.len == len
                && (0..usize::from(len)).all(|i| match &export.args[i] {
                    InstalledArg::Value(value) => {
                        *value == installation_value(resolved.args[i])
                            && self.init_strings[i].is_none()
                            && self.init_types[i] != INIT_HOST_MODEL
                    }
                    InstalledArg::String(text) => self.init_strings[i].as_deref() == Some(text),
                    InstalledArg::HostModel(name) => {
                        self.init_types[i] == INIT_HOST_MODEL
                            && self.init_names[i].as_deref() == Some(name)
                    }
                })
        }) {
            return false;
        }
        loaded.installed_exports.push(InstalledExport {
            kind: self.kind,
            name: String::from(self.name.as_ref()),
            args: core::array::from_fn(argument),
            len,
        });
        true
    }
}

fn apply_registrations(setup: &mut Setup<'_>, registrations: Vec<SetupRegistration>) {
    for registration in registrations {
        match registration {
            SetupRegistration::System(binding, system) if binding.record_installation(setup) => {
                setup.add_system(system);
            }
            SetupRegistration::Timer(binding, timer) if binding.record_installation(setup) => {
                let entity = setup.add_timer(timer);
                binding.register_timer_entity(setup.__mirui_world(), entity);
            }
            SetupRegistration::StyleSheet(sheet) => {
                setup.with_style_sheet(sheet);
            }
            _ => {}
        }
    }
    flush_reactive(setup.__mirui_world());
}

pub(crate) fn install_module<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    spec: InstallSpec,
) -> Result<(), VmError> {
    let world = &mut app.world;
    if spec
        .owner
        .is_some_and(|owner| owner != WorldToken::from(&*world))
    {
        return Err(VmError::ModuleNotFound);
    }
    let registrations = VmRuntime::prepare_install(world, spec.mount)?;
    app.install(|setup| apply_registrations(setup, registrations));
    Ok(())
}

impl VmRuntime {
    fn prepare_install(
        world: &mut World,
        spec: MountSpec,
    ) -> Result<Vec<SetupRegistration>, VmError> {
        let binding = DynamicBinding::extract(world, spec, ExportKind::Install)?;
        let resolved = binding.resolved.get().ok_or(VmError::FunctionNotFound)?;
        let result = Self::with_runtime_checked(world, false, |rt, world| {
            rt.pending_install = Some(PendingInstall::default());
            let result = rt.run_staged(
                world,
                binding.module,
                FnId(resolved.desc.fn_idx),
                &resolved.args[..usize::from(resolved.desc.init_param_count)],
                ExecContext::default(),
            );
            let pending = rt.pending_install.take().ok_or(VmError::PermissionDenied)?;
            rt.discard_staged_commands();
            if result? != Val::UNIT {
                return Err(VmError::TypeMismatch);
            }
            Ok(pending.registrations)
        });
        if result.is_err() {
            flush_reactive(world);
        }
        result
    }
}
