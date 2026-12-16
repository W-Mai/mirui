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
    CommandCommitError, CommandError, DeferredOperation, Entity, MonoClock, System, SystemId,
    SystemScheduler, SystemSlot, World,
};
use mirui::surface::Surface;
use mirui::ui::{StyleSheet, UiScope};

use crate::exec::ExecContext;
use crate::format::{
    ExportKind, INIT_MODEL_SLOT, ModuleView, SystemDesc, TIMER_MODE_AFTER, TIMER_MODE_EVERY,
    TIMER_MODE_REPEAT, TIMER_MODE_UNTIL,
};
use crate::resources::sync_token_now;
use crate::runtime::{LoadedModule, install_pending_effects, local_component_entities};
use crate::val::{HandleKind, ValTag};
use crate::{ComposeTarget, FnId, Module, ModuleId, MountSpec, Val, VmError, VmRuntime};
use mirui_schema::ecs::BuiltinCompId;

/// An exported installer and its captured arguments.
/// A bare module ID, handle, or resource token selects the `setup` export.
#[derive(Clone, Debug)]
pub struct InstallSpec {
    mount: CapturedMount,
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
        Self {
            mount: CapturedMount::Inline(mount),
            owner: None,
        }
    }
}

impl From<ModuleId> for InstallSpec {
    fn from(id: ModuleId) -> Self {
        Self::from(ComposeTarget::from(id))
    }
}

// A deferred mount or installer can outlive several revisions, even
// before its first invocation. Track only argument lists with pool indices.
type LiteralArgs = Cell<[Val; 8]>;

pub(crate) struct LiveModule {
    module: RefCell<Option<Module>>,
    captures: RefCell<Vec<Weak<LiteralArgs>>>,
}

#[derive(Clone, Debug)]
enum CapturedMount {
    Inline(MountSpec),
    Literals(ComposeTarget, Rc<LiteralArgs>, u8),
}

impl CapturedMount {
    fn into_spec(self) -> MountSpec {
        match self {
            Self::Inline(spec) => spec,
            Self::Literals(target, args, len) => {
                MountSpec::from((target, &args.get()[..usize::from(len)]))
            }
        }
    }
}

impl LiveModule {
    pub(crate) fn new(module: Module) -> Self {
        Self {
            module: RefCell::new(Some(module)),
            captures: RefCell::default(),
        }
    }

    fn capture(&self, spec: MountSpec) -> CapturedMount {
        if !spec.args().iter().any(|arg| arg.literal_index().is_some()) {
            return CapturedMount::Inline(spec);
        }
        let (target, args, len) = spec.into_parts();
        let args = Rc::new(Cell::new(args));
        let mut captures = self.captures.borrow_mut();
        captures.retain(|arg| arg.strong_count() > 0);
        captures.push(Rc::downgrade(&args));
        CapturedMount::Literals(target, args, len)
    }

    pub(crate) fn visit_captures(
        &self,
        mut visit: impl FnMut(Val) -> Result<(), VmError>,
    ) -> Result<(), VmError> {
        for args in self.captures.borrow().iter().filter_map(Weak::upgrade) {
            for value in args.get() {
                visit(value)?;
            }
        }
        Ok(())
    }

    pub(crate) fn clear(&self) {
        self.module.replace(None);
        self.captures.borrow_mut().clear();
    }

    pub(crate) fn replace(&self, module: &Module) {
        let current = self.module.borrow();
        if let (Some(old), Some(new)) = (current.as_ref().and_then(Module::view), module.view()) {
            let remap = |arg: Val| arg.remap_literal(old, new).unwrap_or(Val::UNIT);
            self.captures.borrow_mut().retain(|weak| {
                let Some(args) = weak.upgrade() else {
                    return false;
                };
                args.set(args.get().map(remap));
                true
            });
        }
        drop(current);
        self.module.replace(Some(module.clone()));
    }
}

/// A live module instance owned by the application that loaded it.
#[derive(Clone)]
pub struct ModuleHandle {
    id: ModuleId,
    live: Rc<LiveModule>,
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

    /// Return all `#[preview(...)]` descriptors exported by this loaded module.
    pub fn previews(&self) -> Vec<crate::resources::PreviewSummary> {
        self.live
            .module
            .borrow()
            .as_ref()
            .and_then(|module| {
                module
                    .view()
                    .map(crate::resources::PreviewSummary::from_view)
            })
            .unwrap_or_default()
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
        let mount = self.live.capture(spec);
        move |scope: &mut UiScope<'_>| {
            assert_eq!(
                owner,
                WorldToken::from(&*scope.__mirui_world()),
                "module belongs to another application"
            );
            crate::mount(mount.into_spec())(scope)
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
        let live = self.live.module.borrow();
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
            mount: CapturedMount::Inline(MountSpec::from(ComposeTarget::from(handle.id))),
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
                    mount: handle.live.capture(MountSpec::from((handle.id, $($arg),+))),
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
}

impl PendingInstall {
    /// Install a sheet built by native calls, moved out of its handle.
    pub(crate) fn install_native_style_sheet(&mut self, sheet: StyleSheet) {
        self.registrations
            .push(SetupRegistration::StyleSheet(sheet));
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
            _ => {
                let provided = supplied
                    .next()
                    .filter(|v| v.tag == tag)
                    .ok_or(VmError::TypeMismatch)?;
                if tag == ValTag::ConstStr as u8 {
                    view.get_str(provided.flags).ok_or(VmError::TypeMismatch)?;
                }
                if tag == ValTag::Enum as u8 {
                    if provided.flags != index {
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
        self.module_position.set(rt.module_position(self.module));
        self.revision.set(loaded.revision);
        self.faulted.set(false);
        let target = lookup(loaded.view(), &self.name, self.kind, self.private);
        // Installers and automatic exports reconcile their own registrations after
        // reload. A removed callback must go idle in the intervening tick. Manual
        // bindings (even to the same name) have no such owner to retire them.
        if matches!(target, Err(VmError::FunctionNotFound))
            && loaded
                .installed_exports
                .iter()
                .any(|export| core::ptr::eq(export.binding.as_ptr(), self))
        {
            self.resolved.set(None);
            return None;
        }
        let result = target.and_then(|(desc, signature)| {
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
        });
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
                    !world.has_any_by_id(crate::runtime::component_type_id(component))
                })
            })
            || desc.required_locals[..usize::from(desc.required_local_count)]
                .iter()
                .any(|&id| local_component_entities(world, self.module, id).is_empty())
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
            let mut expired = false;
            if let Some(timer) = world.get_mut::<Timer>(entity) {
                if reschedule_timer(timer, timer_schedule, now_ms) {
                    self.schedule.set(next_schedule);
                } else {
                    expired = true;
                }
            }
            if expired {
                let _ = world.remove::<Timer>(entity);
                return;
            }
        }
        let Some(resolved) = self.resolved.get().filter(|_| !self.faulted.get()) else {
            return;
        };
        if self.idle(world, resolved.desc) {
            return;
        }
        let result = VmRuntime::with_runtime_checked(world, |rt, world| {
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
        if let Err(error) = VmRuntime::with_runtime_checked(world, |rt, world| {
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
        let hook_binding = Rc::clone(&self);
        Ok(dynamic_world_timer(
            schedule,
            owner,
            Rc::new(move |world, entity, commands| {
                self.tick(world, Some(entity), commands);
                Ok(())
            }),
            Some(Rc::new(move |world, entity| {
                hook_binding.register_timer_entity(world, entity);
            })),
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
        let mut expired_entities: Vec<Entity> = Vec::new();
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
                if reschedule_timer(timer, timer_schedule, now_ms) {
                    binding.schedule.set(next_schedule);
                } else {
                    expired_entities.push(entity);
                }
            }
        }
        for entity in expired_entities {
            let _ = world.remove::<Timer>(entity);
        }
    }

    pub(crate) fn resync_module_systems(
        world: &mut World,
        systems: &mut SystemScheduler,
        module: ModuleId,
    ) {
        let mut updates: Vec<(SystemId, SystemSlot)> = Vec::new();
        let Some(rt) = world.resource_mut::<VmRuntime>() else {
            return;
        };
        let Some(pos) = rt.module_position(module) else {
            return;
        };
        let mut idx = 0;
        while idx
            < rt.module_at(pos)
                .map_or(0, |loaded| loaded.installed_exports.len())
        {
            let loaded = rt.module_at(pos).expect("module at pos");
            let export = &loaded.installed_exports[idx];
            if let (Some(system_id), Some(binding)) = (export.system_id, export.binding.upgrade()) {
                let _ = binding.rebind(rt, loaded);
                if let Some(resolved) = binding.resolved.get()
                    && let Some(new_slot) = resolved.desc.system_slot()
                    && export.slot != Some(new_slot)
                {
                    binding.schedule.set(Schedule::from_desc(resolved.desc));
                    updates.push((system_id, new_slot));
                    if let Some(loaded_mut) = rt.module_at_mut(pos) {
                        loaded_mut.installed_exports[idx].slot = Some(new_slot);
                    }
                }
            }
            idx += 1;
        }
        for (system_id, slot) in updates {
            let _ = systems.reprioritize(system_id, slot.priority());
        }
    }

    pub(crate) fn remove_module_systems(
        world: &mut World,
        systems: &mut SystemScheduler,
        module: ModuleId,
    ) {
        let Some(rt) = world.resource_mut::<VmRuntime>() else {
            return;
        };
        let Some(loaded) = rt.get_module_mut(module) else {
            return;
        };
        for export in &mut loaded.installed_exports {
            if let Some(system_id) = export.system_id.take() {
                let _ = systems.remove(system_id);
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
        app.install(|setup| apply_registrations(setup, module, "", registrations, true));
        Ok(())
    }
}

pub(crate) fn cleanup_unloaded_module(world: &mut World, loaded: &mut LoadedModule) {
    for weak in loaded.timer_bindings.drain(..) {
        if let Some(binding) = weak.upgrade()
            && let Some(entity) = binding.timer_entity.take()
            && world.is_alive(entity)
        {
            world.despawn(entity);
        }
    }
    for export in loaded.installed_exports.drain(..) {
        if let Some(entity) = export.timer_entity
            && world.is_alive(entity)
        {
            world.despawn(entity);
        }
    }
    if let Some(sheet) = world.resource_mut::<StyleSheet>() {
        for (_, class_name) in loaded.installed_classes.drain(..) {
            sheet.remove(&class_name);
        }
    } else {
        loaded.installed_classes.clear();
    }
}

pub(crate) struct InstalledExport {
    installer: String,
    kind: ExportKind,
    name: String,
    signature: u64,
    slot: Option<SystemSlot>,
    args: [Val; 4],
    len: u8,
    system_id: Option<SystemId>,
    timer_entity: Option<Entity>,
    binding: Weak<DynamicBinding>,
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

    fn matches_export(&self, resolved: Resolved, export: &InstalledExport) -> bool {
        let len = self.init_param_count;
        export.kind == self.kind
            && export.name == self.name
            && export.signature == self.signature
            && export.len == len
            && (0..usize::from(len)).all(|i| export.args[i] == resolved.args[i])
    }

    fn installed_record(
        self: &Rc<Self>,
        installer: &str,
        resolved: Resolved,
        system_id: Option<SystemId>,
        timer_entity: Option<Entity>,
    ) -> InstalledExport {
        let argument = |i: usize| {
            if i >= usize::from(self.init_param_count) {
                Val::UNIT
            } else {
                resolved.args[i]
            }
        };
        InstalledExport {
            installer: String::from(installer),
            kind: self.kind,
            name: String::from(self.name.as_ref()),
            signature: self.signature,
            slot: self.system_slot,
            args: core::array::from_fn(argument),
            len: self.init_param_count,
            system_id,
            timer_entity,
            binding: Rc::downgrade(self),
        }
    }
}

fn export_is_alive(world: &World, export: &InstalledExport) -> bool {
    match export.kind {
        ExportKind::System => export.system_id.is_some() && export.binding.strong_count() > 0,
        ExportKind::Timer => export
            .timer_entity
            .is_some_and(|entity| world.has::<Timer>(entity)),
        _ => false,
    }
}

fn apply_registrations(
    setup: &mut Setup<'_>,
    module_id: ModuleId,
    installer: &str,
    registrations: Vec<SetupRegistration>,
    retire_missing_installers: bool,
) {
    let mut existing = {
        let Some(loaded) = setup
            .__mirui_world()
            .resource_mut::<VmRuntime>()
            .and_then(|rt| rt.get_module_mut(module_id))
        else {
            return;
        };
        core::mem::take(&mut loaded.installed_exports)
    };
    let mut claimed = alloc::vec![false; existing.len()];
    let mut kept: Vec<InstalledExport> = Vec::new();
    let mut new_classes: Vec<Box<str>> = Vec::new();

    for registration in registrations {
        match registration {
            SetupRegistration::System(binding, system) => {
                let Some(resolved) = binding.resolved.get() else {
                    continue;
                };
                if kept
                    .iter()
                    .any(|export| binding.matches_export(resolved, export))
                {
                    continue;
                }
                if retire_missing_installers
                    && existing.iter().enumerate().any(|(idx, export)| {
                        !claimed[idx]
                            && !export.installer.is_empty()
                            && binding.matches_export(resolved, export)
                            && export_is_alive(setup.__mirui_world(), export)
                    })
                {
                    continue;
                }
                let matched = existing.iter().enumerate().position(|(idx, export)| {
                    !claimed[idx]
                        && (export.installer == installer
                            || (!retire_missing_installers && export.installer.is_empty()))
                        && binding.matches_export(resolved, export)
                        && export_is_alive(setup.__mirui_world(), export)
                });
                if let Some(idx) = matched {
                    claimed[idx] = true;
                    let mut entry = core::mem::replace(
                        &mut existing[idx],
                        InstalledExport {
                            installer: String::new(),
                            kind: ExportKind::System,
                            name: String::new(),
                            signature: 0,
                            slot: None,
                            args: [Val::UNIT; 4],
                            len: 0,
                            system_id: None,
                            timer_entity: None,
                            binding: Weak::new(),
                        },
                    );
                    entry.installer = String::from(installer);
                    if let (Some(system_id), Some(new_slot)) =
                        (entry.system_id, binding.system_slot)
                        && entry.slot != Some(new_slot)
                    {
                        let _ = setup
                            .__mirui_systems()
                            .reprioritize(system_id, new_slot.priority());
                        entry.slot = Some(new_slot);
                        if let Some(live_binding) = entry.binding.upgrade() {
                            live_binding.schedule.set(binding.schedule.get());
                        }
                    }
                    kept.push(entry);
                } else {
                    let system_id = setup.__add_managed_system(system);
                    kept.push(binding.installed_record(installer, resolved, Some(system_id), None));
                }
            }
            SetupRegistration::Timer(binding, timer) => {
                let Some(resolved) = binding.resolved.get() else {
                    continue;
                };
                if kept
                    .iter()
                    .any(|export| binding.matches_export(resolved, export))
                {
                    continue;
                }
                if retire_missing_installers
                    && existing.iter().enumerate().any(|(idx, export)| {
                        !claimed[idx]
                            && !export.installer.is_empty()
                            && binding.matches_export(resolved, export)
                            && export_is_alive(setup.__mirui_world(), export)
                    })
                {
                    continue;
                }
                let matched = existing.iter().enumerate().position(|(idx, export)| {
                    !claimed[idx]
                        && (export.installer == installer
                            || (!retire_missing_installers && export.installer.is_empty()))
                        && binding.matches_export(resolved, export)
                        && export_is_alive(setup.__mirui_world(), export)
                });
                if let Some(idx) = matched {
                    claimed[idx] = true;
                    let mut entry = core::mem::replace(
                        &mut existing[idx],
                        InstalledExport {
                            installer: String::new(),
                            kind: ExportKind::Timer,
                            name: String::new(),
                            signature: 0,
                            slot: None,
                            args: [Val::UNIT; 4],
                            len: 0,
                            system_id: None,
                            timer_entity: None,
                            binding: Weak::new(),
                        },
                    );
                    entry.installer = String::from(installer);
                    kept.push(entry);
                } else {
                    let entity = setup.add_timer(timer);
                    kept.push(binding.installed_record(installer, resolved, None, Some(entity)));
                }
            }
            SetupRegistration::StyleSheet(sheet) => {
                for name in sheet.class_names() {
                    if !new_classes.iter().any(|existing| existing.as_ref() == name) {
                        new_classes.push(Box::from(name));
                    }
                }
                setup.with_style_sheet(sheet);
            }
        }
    }

    let live_installers: Vec<String> = if retire_missing_installers {
        setup
            .__mirui_world()
            .resource::<VmRuntime>()
            .and_then(|rt| rt.get_module(module_id))
            .map(|loaded| {
                let view = loaded.view();
                (0..view.export_count())
                    .filter_map(|i| view.get_export(i))
                    .filter(|e| e.kind == ExportKind::Install)
                    .filter_map(|e| view.get_str(e.name_str_idx).map(String::from))
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let mut final_exports = Vec::with_capacity(existing.len() + kept.len());
    for (idx, export) in existing.into_iter().enumerate() {
        if claimed[idx] {
            continue;
        }
        let belongs_to_this = export.installer == installer;
        let missing_installer = retire_missing_installers
            && !export.installer.is_empty()
            && !live_installers.iter().any(|name| name == &export.installer);
        if belongs_to_this || missing_installer {
            if let Some(system_id) = export.system_id {
                let _ = setup.__mirui_systems().remove(system_id);
            }
            if let Some(entity) = export.timer_entity
                && setup.__mirui_world().is_alive(entity)
            {
                setup.__mirui_world().despawn(entity);
            }
        } else {
            final_exports.push(export);
        }
    }
    final_exports.extend(kept);

    let mut dropped_classes: Vec<Box<str>> = Vec::new();
    if let Some(loaded) = setup
        .__mirui_world()
        .resource_mut::<VmRuntime>()
        .and_then(|rt| rt.get_module_mut(module_id))
    {
        loaded.installed_exports = final_exports;
        let mut retained_classes = Vec::new();
        for (owner, class_name) in loaded.installed_classes.drain(..) {
            let belongs_to_this = owner == installer;
            let missing_installer = retire_missing_installers
                && !owner.is_empty()
                && !live_installers.iter().any(|name| name == &owner);
            if belongs_to_this {
                if !new_classes
                    .iter()
                    .any(|c| c.as_ref() == class_name.as_ref())
                {
                    dropped_classes.push(class_name);
                }
            } else if missing_installer {
                dropped_classes.push(class_name);
            } else {
                retained_classes.push((owner, class_name));
            }
        }
        for class_name in new_classes {
            retained_classes.push((String::from(installer), class_name));
        }
        loaded.installed_classes = retained_classes;
    }

    if !dropped_classes.is_empty()
        && let Some(sheet) = setup.__mirui_world().resource_mut::<StyleSheet>()
    {
        for class_name in dropped_classes {
            sheet.remove(&class_name);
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
    let (module_id, installer, registrations) =
        VmRuntime::prepare_install(world, spec.mount.into_spec())?;
    app.install(|setup| apply_registrations(setup, module_id, &installer, registrations, false));
    Ok(())
}

impl VmRuntime {
    fn prepare_install(
        world: &mut World,
        spec: MountSpec,
    ) -> Result<(ModuleId, String, Vec<SetupRegistration>), VmError> {
        let binding = DynamicBinding::extract(world, spec, ExportKind::Install)?;
        let module_id = binding.module;
        let installer = String::from(binding.name.as_ref());
        let resolved = binding.resolved.get().ok_or(VmError::FunctionNotFound)?;
        let result = Self::with_runtime_checked(world, |rt, world| {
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
            Ok((module_id, installer, pending.registrations))
        });
        if result.is_err() {
            flush_reactive(world);
        }
        result
    }
}
#[cfg(test)]
mod deferred_arguments {
    use super::*;
    use crate::format::ModuleBuilder;

    #[test]
    fn uninvoked_handle_arguments_follow_reloads_and_unpin_on_drop() {
        let make = |text: &str| {
            let mut b = ModuleBuilder::new();
            let index = b.add_str(text);
            (
                Module::from_mrvm(b.encode()).unwrap(),
                Val::const_str(index),
            )
        };
        let (first, val) = make("warm");
        let mut world = World::new();
        let id = VmRuntime::instantiate_module(&mut world, &first).unwrap();
        let handle = ModuleHandle::for_world(&world, id).unwrap();
        let args = [val, Val::enum_payload(7, val).unwrap()];
        let installer = InstallSpec::from((&handle, "setup", args.as_slice()));
        let deferred = handle.mount_with("later", &args);
        for text in ["cold", "cool", "warm", "hot"] {
            let (next, _) = make(text);
            VmRuntime::reload_module(&mut world, id, &next).unwrap();
            let vm = world.resource::<VmRuntime>().unwrap();
            let loaded = vm.get_module(id).unwrap();
            let captured = installer.clone().mount.into_spec();
            for value in captured.args() {
                assert_eq!(
                    loaded.view().get_str(value.literal_index().unwrap()),
                    Some("warm")
                );
            }
            assert_eq!(
                loaded.module.retained_bytes(),
                if text == "warm" { 0 } else { 8 }
            );
        }
        drop((deferred, installer));
        VmRuntime::reload_module(&mut world, id, &make("cold").0).unwrap();
        let vm = world.resource::<VmRuntime>().unwrap();
        assert_eq!(vm.get_module(id).unwrap().module.retained_bytes(), 0);
    }
}
