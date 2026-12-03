use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::Cell;

use mirui::__macro_support::{
    DeferredCommands, TimerSchedule, dynamic_deferred_system, dynamic_world_timer,
};
use mirui::core::timer::Timer;
use mirui::ecs::{CommandCommitError, CommandError, DeferredOperation, Entity, System, World};
use mirui::ui::StyleSheet;

use crate::exec::ExecContext;
use crate::format::{
    ExportKind, INIT_HOST_MODEL, INIT_MODEL_SLOT, ModuleView, SystemDesc, TIMER_MODE_AFTER,
    TIMER_MODE_EVERY, TIMER_MODE_REPEAT, TIMER_MODE_UNTIL,
};
use crate::resources::sync_token_now;
use crate::runtime::{LoadedModule, install_pending_effects};
use crate::val::{HandleKind, ValTag};
use crate::{ComposeTarget, FnId, ModuleId, MountSpec, Val, VmComponentIndex, VmError, VmRuntime};
use mirui_schema::ecs::BuiltinCompId;

/// Export target and up to four installation-time arguments.
///
/// Accepts `(module_id, "export")`, `"token::export"`, and those targets with
/// additional scalar arguments or a slice of VM values.
#[derive(Clone, Debug)]
pub struct SystemExtractSpec(MountSpec);

impl<T> From<T> for SystemExtractSpec
where
    MountSpec: From<T>,
{
    fn from(spec: T) -> Self {
        Self(MountSpec::from(spec))
    }
}

/// An exported installer and its captured arguments.
/// A bare module ID selects the `setup` export.
#[derive(Clone, Debug)]
pub struct InstallSpec(MountSpec);

impl<T> From<T> for InstallSpec
where
    MountSpec: From<T>,
{
    fn from(spec: T) -> Self {
        Self(MountSpec::from(spec))
    }
}

impl From<ModuleId> for InstallSpec {
    fn from(module: ModuleId) -> Self {
        Self((module, "setup").into())
    }
}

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
            TIMER_MODE_REPEAT => TimerSchedule::repeat(aux, period),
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
    rt: &VmRuntime,
    loaded: &LoadedModule,
    desc: SystemDesc,
    supplied: &[Val],
    previous: Option<&DynamicBinding>,
) -> Result<Resolved, VmError> {
    let view = loaded.view();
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
                let model = loaded
                    .model_slots
                    .get(usize::from(index))
                    .ok_or(VmError::ModelSlotNotFound)?;
                let expected = Val::handle(HandleKind::ModelSlot, model.0);
                if supplied
                    .peek()
                    .is_some_and(|v| is_handle(*v, HandleKind::ModelSlot))
                    && supplied.next() != Some(expected)
                {
                    return Err(VmError::ModelSlotNotFound);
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
                rt.registry
                    .find_host_model(name)
                    .ok_or(VmError::ImportNotLinked { index })?;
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
struct DynamicBinding {
    module: ModuleId,
    name: Cow<'static, str>,
    kind: ExportKind,
    schedule: Schedule,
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
}

impl DynamicBinding {
    fn extract(
        world: &mut World,
        spec: SystemExtractSpec,
        kind: ExportKind,
    ) -> Result<Self, VmError> {
        let (target, supplied, supplied_len) = spec.0.into_parts();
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
            name,
            kind,
            desc,
            signature,
            supplied,
            supplied_len,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn from_desc(
        rt: &VmRuntime,
        position: usize,
        name: Cow<'static, str>,
        kind: ExportKind,
        desc: SystemDesc,
        signature: u64,
        supplied: [Val; 8],
        supplied_len: u8,
    ) -> Result<Self, VmError> {
        let loaded = rt.module_at(position).ok_or(VmError::ModuleNotFound)?;
        let view = loaded.view();
        let module = loaded.id;
        let resolved = resolve(
            rt,
            loaded,
            desc,
            &supplied[..usize::from(supplied_len)],
            None,
        )?;
        Ok(Self {
            module,
            name,
            kind,
            schedule: Schedule::from_desc(desc),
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
            module_position: Cell::new(Some(position)),
            revision: Cell::new(loaded.revision),
            resolved: Cell::new(Some(resolved)),
            faulted: Cell::new(false),
        })
    }

    fn rebind(&self, rt: &VmRuntime, loaded: &LoadedModule) {
        self.revision.set(loaded.revision);
        self.faulted.set(false);
        let result = lookup(loaded.view(), &self.name, self.kind, self.private).and_then(
            |(desc, signature)| {
                if signature != self.signature {
                    return Err(VmError::TypeMismatch);
                }
                resolve(
                    rt,
                    loaded,
                    desc,
                    &self.supplied[..usize::from(self.supplied_len)],
                    Some(self),
                )
            },
        );
        match result {
            Ok(resolved) => {
                if Schedule::from_desc(resolved.desc) != self.schedule {
                    mirui::warn!(target: "mirvm::scheduler", "module {} export {} changed order or timer schedule; retaining installed schedule", self.module.0, self.name);
                }
                self.resolved.set(Some(resolved));
            }
            Err(error) => {
                self.resolved.set(None);
                mirui::warn!(target: "mirvm::scheduler", "module {} export {} could not rebind: {}", self.module.0, self.name, error);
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
        let loaded = world.resource::<VmRuntime>().and_then(|rt| {
            let position = self.module_position.get()?;
            if let Some(loaded) = rt.module_at(position).filter(|m| m.id == self.module) {
                return Some((rt, loaded));
            }
            // Only compaction on unload can invalidate a cached module position.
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
            self.rebind(rt, loaded);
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
    pub fn module_system(
        world: &mut World,
        spec: impl Into<SystemExtractSpec>,
    ) -> Result<System, VmError> {
        Rc::new(DynamicBinding::extract(
            world,
            spec.into(),
            ExportKind::System,
        )?)
        .into_system(world)
    }

    /// Extract an exported VM timer for installation with the native timer scheduler.
    pub fn module_timer(
        world: &mut World,
        spec: impl Into<SystemExtractSpec>,
    ) -> Result<Timer, VmError> {
        Rc::new(DynamicBinding::extract(
            world,
            spec.into(),
            ExportKind::Timer,
        )?)
        .into_timer(world)
    }
}

impl DynamicBinding {
    fn into_system(self: Rc<Self>, world: &World) -> Result<System, VmError> {
        let slot = self
            .resolved
            .get()
            .and_then(|r| r.desc.system_slot())
            .ok_or(VmError::TypeMismatch)?;
        Ok(dynamic_deferred_system(
            "mirvm::system",
            slot,
            world,
            Rc::new(move |world, commands| {
                self.tick(world, None, commands);
                Ok::<(), CommandError>(())
            }),
        ))
    }

    fn into_timer(self: Rc<Self>, world: &World) -> Result<Timer, VmError> {
        let schedule = self.schedule.timer().ok_or(VmError::TypeMismatch)?;
        Ok(dynamic_world_timer(
            schedule,
            world,
            Rc::new(move |world, entity, commands| {
                self.tick(world, Some(entity), commands);
                Ok(())
            }),
        ))
    }
}

/// Shared state owned by a future. The module watcher holds only a weak reference.
pub(crate) struct PendingExtractSlot<T> {
    result: Option<Result<T, VmError>>,
    waker: Option<core::task::Waker>,
}

impl<T> PendingExtractSlot<T> {
    fn complete(&mut self, result: Result<T, VmError>) -> Option<core::task::Waker> {
        self.result = Some(result);
        self.waker.take()
    }

    fn take_result(&mut self) -> core::task::Poll<Result<T, VmError>> {
        match self.result.take() {
            Some(result) => core::task::Poll::Ready(result),
            None => core::task::Poll::Pending,
        }
    }
}

pub(crate) enum PendingExtraction {
    System(alloc::rc::Weak<core::cell::RefCell<PendingExtractSlot<System>>>),
    Timer(alloc::rc::Weak<core::cell::RefCell<PendingExtractSlot<Timer>>>),
}

macro_rules! pending_extract {
    ($name:ident, $ty:ty, $variant:ident, $extract:ident) => {
        /// Waits for a managed module export on the application thread.
        #[must_use = "poll the pending extraction to obtain its result"]
        pub struct $name {
            slot: Rc<core::cell::RefCell<PendingExtractSlot<$ty>>>,
            token: Option<Cow<'static, str>>,
        }

        impl $name {
            pub(crate) fn new(world: &mut World, spec: SystemExtractSpec) -> Self {
                let slot = Rc::new(core::cell::RefCell::new(PendingExtractSlot {
                    result: None,
                    waker: None,
                }));
                let token = match &spec.0.target {
                    ComposeTarget::Named {
                        namespace: Some(token),
                        ..
                    } => Some(token.clone()),
                    _ => None,
                };
                if let Some(token) = &token {
                    if crate::resources::watch_extraction(
                        world,
                        token,
                        spec.0,
                        PendingExtraction::$variant(Rc::downgrade(&slot)),
                    ) {
                        sync_token_now(world, token);
                    } else {
                        slot.borrow_mut().complete(Err(VmError::ModuleNotFound));
                    }
                } else {
                    slot.borrow_mut().complete(VmRuntime::$extract(world, spec));
                }
                Self { slot, token }
            }

            /// Advance resource loading using the application's resource driver.
            pub fn poll_ready<B: mirui::surface::Surface, F: mirui::app::RendererFactory<B>>(
                &mut self,
                app: &mut mirui::app::App<B, F>,
            ) -> core::task::Poll<Result<$ty, VmError>> {
                if self.slot.borrow().result.is_none()
                    && let Some(token) = &self.token
                {
                    mirui::app::plugins::ResourcePlugin::poll_manager::<crate::Module>(&app.world);
                    sync_token_now(&mut app.world, token);
                }
                self.slot.borrow_mut().take_result()
            }
        }

        impl core::future::Future for $name {
            type Output = Result<$ty, VmError>;

            fn poll(
                self: core::pin::Pin<&mut Self>,
                cx: &mut core::task::Context<'_>,
            ) -> core::task::Poll<Self::Output> {
                let mut slot = self.slot.borrow_mut();
                let result = slot.take_result();
                if result.is_pending()
                    && slot.waker.as_ref().is_none_or(|w| !w.will_wake(cx.waker()))
                {
                    slot.waker = Some(cx.waker().clone());
                }
                result
            }
        }
    };
}

pending_extract!(PendingSystem, System, System, module_system);
pending_extract!(PendingTimer, Timer, Timer, module_timer);

impl PendingExtraction {
    pub(crate) fn is_live(&self) -> bool {
        match self {
            Self::System(slot) => slot.strong_count() != 0,
            Self::Timer(slot) => slot.strong_count() != 0,
        }
    }

    pub(crate) fn complete(self, world: &mut World, spec: Result<MountSpec, VmError>) {
        let waker = match self {
            Self::System(slot) => slot.upgrade().and_then(|slot| {
                let result = spec.and_then(|spec| VmRuntime::module_system(world, spec));
                slot.borrow_mut().complete(result)
            }),
            Self::Timer(slot) => slot.upgrade().and_then(|slot| {
                let result = spec.and_then(|spec| VmRuntime::module_timer(world, spec));
                slot.borrow_mut().complete(result)
            }),
        };
        if let Some(waker) = waker {
            waker.wake();
        }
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
        let mut supplied = [Val::UNIT; 8];
        supplied[..args.len()].copy_from_slice(args);
        let signature = lookup(view, name, kind, true)?.1;
        let binding = Rc::new(DynamicBinding::from_desc(
            self,
            position,
            Cow::Owned(name.into()),
            kind,
            desc,
            signature,
            supplied,
            args.len() as u8,
        )?);
        let registration = if desc.timer {
            let timer = Rc::clone(&binding).into_timer(world)?;
            SetupRegistration::Timer(binding, timer)
        } else {
            let system = Rc::clone(&binding).into_system(world)?;
            SetupRegistration::System(binding, system)
        };
        self.pending_install
            .as_mut()
            .ok_or(VmError::PermissionDenied)?
            .registrations
            .push(registration);
        Ok(())
    }
}

pub(crate) fn install_module<B: mirui::surface::Surface, F: mirui::app::RendererFactory<B>>(
    app: &mut mirui::app::App<B, F>,
    spec: InstallSpec,
    mut register: impl FnMut(ExportKind, &str) -> bool,
) -> Result<(), VmError> {
    let binding = DynamicBinding::extract(
        &mut app.world,
        SystemExtractSpec(spec.0),
        ExportKind::Install,
    )?;
    let resolved = binding.resolved.get().ok_or(VmError::FunctionNotFound)?;
    let registrations = VmRuntime::with_runtime_checked(&mut app.world, false, |rt, world| {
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
    let result = registrations.map(|registrations| {
        app.install(|setup| {
            for registration in registrations {
                match registration {
                    SetupRegistration::System(binding, system) => {
                        if register(ExportKind::System, &binding.name) {
                            setup.add_system(system);
                        }
                    }
                    SetupRegistration::Timer(binding, timer) => {
                        if register(ExportKind::Timer, &binding.name) {
                            setup.add_timer(timer);
                        }
                    }
                    SetupRegistration::StyleSheet(sheet) => {
                        setup.with_style_sheet(sheet);
                    }
                }
            }
        });
    });
    flush_reactive(&mut app.world);
    result
}
