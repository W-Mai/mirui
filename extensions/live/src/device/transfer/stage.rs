//! A foreground preview has one explicit mount. The host owns it until
//! the selected entry and its first frame both succeed.

use alloc::{boxed::Box, format, string::String};
use mirui::app::{App, RendererFactory, StepOutcome};
use mirui::core::resource::SharedBytes;
use mirui::ecs::Entity;
use mirui::surface::Surface;
use mirui::ui::despawn_subtree;
use mirvm::format::{ExportKind, INIT_MODEL_SLOT, ModuleView, PREVIEW_NONE_STR};
use mirvm::{MirvmAppExt, Module, ModuleId, MountId, VmError, VmRuntime};

use super::checkpoint::Checkpoint;
use super::{AppearanceService, LivePollReport};

pub(super) struct Stage {
    module: Module,
    id: ModuleId,
    shell: Entity,
    mount: Option<MountId>,
    index: u16,
}

pub(super) struct Entry<'a> {
    pub name: &'a str,
    theme: Option<&'a str>,
    locale: Option<&'a str>,
}

impl<'a> Entry<'a> {
    pub fn get(module: &'a Module, index: u16) -> Option<Self> {
        let view = module.view()?;
        if let Some(pv) = view.get_preview(index) {
            let opt = |i| {
                if i == PREVIEW_NONE_STR {
                    None
                } else {
                    view.get_str(i)
                }
            };
            Some(Self {
                name: view.get_str(pv.fn_name_str_idx)?,
                theme: opt(pv.theme_str_idx),
                locale: opt(pv.locale_str_idx),
            })
        } else if index == 0 && view.preview_count() == 0 {
            let compose = (0..view.export_count())
                .filter_map(|i| view.get_export(i))
                .find(|e| e.kind == ExportKind::Compose)?;
            Some(Self {
                name: view.get_str(compose.name_str_idx)?,
                theme: None,
                locale: None,
            })
        } else {
            None
        }
    }

    pub fn apply<B: Surface, F: RendererFactory<B>>(
        &self,
        app: &mut App<B, F>,
        appearance: &AppearanceService,
    ) {
        appearance.apply_preview_metadata(app, self.theme, self.locale);
    }
}

pub(super) fn probe_module(runtime: &VmRuntime, bytes: &SharedBytes) -> Result<Module, String> {
    let module = Module::from_mirx_with(bytes.clone(), &runtime.limits)
        .map_err(|e| format!("invalid mirx: {e}"))?;
    runtime.check_native_imports(&module).map_err(|err| {
        // Leave space for four-byte characters in the 200-byte status message.
        if let Some(view) = module.view() {
            let namespace = |index| view.get_str(view.get_native_dep(index)?.namespace_str_idx);
            match err {
                VmError::NativeDependencyMismatch { index } => {
                    if let Some(name) = namespace(index) {
                        return format!("missing or incompatible native API {name:.40}");
                    }
                }
                VmError::ImportNotLinked { index } => {
                    if let Some(call) = view.get_native_import(index)
                        && let Some(name) = namespace(call.dependency)
                    {
                        return format!("cannot link native call {name:.40}#{}", call.local_id);
                    }
                }
                _ => {}
            }
        }
        format!("{err}")
    })?;
    Ok(module)
}

#[mirui::compose]
fn stage_shell() -> Entity {
    use mirui::prelude::*;
    // Transparent full-viewport passthrough so user modules control their own
    // background bleed, `[IgnoreSafeArea]`, and `[ConcentricRadius]` directly
    // against `App`'s root surface without an opaque gray frame.
    ui! {
        Stack (
            width: Dimension::FULL,
            height: Dimension::FULL,
            padding: 0,
            align: AlignItems::Stretch
        )
    }
}

fn install<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    id: ModuleId,
    view: ModuleView<'_>,
) -> Result<(), Failure> {
    for i in 0..view.export_count() {
        let export = view.get_export(i).ok_or(VmError::FunctionNotFound)?;
        if export.kind != ExportKind::Install {
            continue;
        }
        let desc = view
            .get_system(export.target_idx)
            .ok_or(VmError::FunctionNotFound)?;
        if desc.init_param_types[..usize::from(desc.init_param_count)]
            .iter()
            .all(|&tag| tag == INIT_MODEL_SLOT)
        {
            let name = view
                .get_str(export.name_str_idx)
                .ok_or(VmError::FunctionNotFound)?;
            app.install_module((id, String::from(name)))
                .map_err(|e| Failure(format!("install {name}: {e}")))?;
        }
    }
    VmRuntime::install_scheduler_exports(app, id)?;
    Ok(())
}

#[derive(Debug)]
pub(super) struct Failure(pub String);
impl From<VmError> for Failure {
    fn from(error: VmError) -> Self {
        Self(format!("{error}"))
    }
}

fn present<B: Surface, F: RendererFactory<B>>(
    app: &mut App<B, F>,
    id: ModuleId,
    shell: Entity,
    report: &mut LivePollReport,
) -> Result<(), Failure> {
    app.prepare_text_layout()
        .map_err(|e| Failure(format!("text layout: {e:?}")))?;
    app.request_redraw();
    let step = app.try_step();
    report.step = Some(step);
    let vm = app
        .world
        .resource_mut::<VmRuntime>()
        .ok_or(VmError::ModuleNotFound)?;
    if let Some(trap) = vm.take_last_trap().filter(|t| t.module == id.0) {
        return Err(VmError::Trap(Box::new(trap)).into());
    }
    match step {
        Ok(StepOutcome::Presented) => {
            if !app
                .world
                .get::<mirui::ui::Children>(shell)
                .is_some_and(|c| c.0.iter().any(|&e| app.world.is_alive(e)))
            {
                return Err(Failure(String::from("preview mounted no content")));
            }
            Ok(())
        }
        Ok(other) => Err(Failure(format!("no preview frame: {other:?}"))),
        Err(err) => Err(Failure(format!("render: {err:?}"))),
    }
}

impl Stage {
    pub fn id(&self) -> Option<ModuleId> {
        self.mount.map(|_| self.id)
    }
    pub fn index(&self) -> u16 {
        self.index
    }
    pub fn entry(&self, index: u16) -> Option<Entry<'_>> {
        Entry::get(&self.module, index)
    }
    pub fn module_name(&self) -> Option<&str> {
        self.module.view()?.module_name()
    }

    /// Reload matches slots by model name. A complete replacement of those
    /// slots can release the old app even if the editor kept the same token.
    pub fn shares_models(&self, runtime: &VmRuntime, next: &ModuleView<'_>) -> bool {
        if next.model_count() == 0 {
            return runtime
                .module_model_slots(self.id)
                .is_some_and(<[_]>::is_empty);
        }
        next.iter_models().flatten().any(|model| {
            next.get_str(model.name_str_idx)
                .is_some_and(|name| runtime.find_model_slot(self.id, name).is_some())
        })
    }

    pub fn detach<B: Surface, F: RendererFactory<B>>(&mut self, app: &mut App<B, F>) {
        if let Some(id) = self.mount.take() {
            VmRuntime::unmount(&mut app.world, id);
        }
    }

    fn mount<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
        index: u16,
    ) -> Result<(), Failure> {
        let name = self.entry(index).ok_or(VmError::FunctionNotFound)?.name;
        self.mount = Some(VmRuntime::mount(
            &mut app.world,
            self.shell,
            self.id,
            name,
            &[],
        )?);
        Ok(())
    }

    /// Instantiate directly from the checked package. A token cache would
    /// keep a rejected candidate pinned after rollback.
    pub fn start<B: Surface, F: RendererFactory<B>>(
        app: &mut App<B, F>,
        token: &str,
        module: Module,
        index: u16,
        checkpoint: Option<&Checkpoint>,
        report: &mut LivePollReport,
    ) -> Result<Self, Failure> {
        // `LiveHost::attach_with_profile` has already installed the configured `VmRuntime`.
        // Use `instantiate_installed` so firmware builds never pull in `NativeProfile::default`.
        let id = VmRuntime::instantiate_installed(&mut app.world, &module, Some(token))?;
        let previous = app.root();
        let root = app.spawn_root().id();
        let shell = app.compose(root, stage_shell());
        let mut stage = Self {
            module,
            id,
            shell,
            mount: None,
            index,
        };
        let result = (|| {
            if let Some(saved) = checkpoint {
                saved.restore(&mut app.world, id)?;
            }
            stage.mount(app, index)?;
            stage.prepare(app, report)
        })();
        if let Err(error) = result {
            app.unload_module(id);
            if let Some(old) = previous {
                app.set_root(old);
            } else {
                app.detach_root();
            }
            despawn_subtree(&mut app.world, root);
            return Err(error);
        }
        if let Some(old) = previous {
            despawn_subtree(&mut app.world, old);
        }
        Ok(stage)
    }

    fn prepare<B: Surface, F: RendererFactory<B>>(
        &self,
        app: &mut App<B, F>,
        report: &mut LivePollReport,
    ) -> Result<(), Failure> {
        install(
            app,
            self.id,
            self.module.view().ok_or(VmError::MissingModuleChunk)?,
        )?;
        present(app, self.id, self.shell, report)
    }

    // Restore the previous entry after a rejected upload or preview change.
    pub fn recover<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
        report: &mut LivePollReport,
    ) -> Result<(), Failure> {
        if self.mount.is_none() {
            self.mount(app, self.index)?;
        }
        let result = self.prepare(app, report);
        if result.is_err() {
            self.detach(app);
        }
        result
    }

    pub fn select<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
        index: u16,
        report: &mut LivePollReport,
    ) -> Result<(), Failure> {
        if index != self.index || self.mount.is_none() {
            self.detach(app);
            self.mount(app, index)?;
        }
        if let Err(e) = present(app, self.id, self.shell, report) {
            self.detach(app);
            return Err(e);
        }
        self.index = index;
        Ok(())
    }

    pub fn replace<B: Surface, F: RendererFactory<B>>(
        &mut self,
        app: &mut App<B, F>,
        module: Module,
        index: u16,
        report: &mut LivePollReport,
    ) -> Result<(), Failure> {
        let entry = Entry::get(&module, index).ok_or(VmError::FunctionNotFound)?;
        if self
            .entry(self.index)
            .is_none_or(|old| old.name != entry.name)
        {
            self.detach(app);
        }
        let id = self.id;
        let mount = VmRuntime::activate_reload(app, id, &module, |app| {
            let mount = match self.mount {
                Some(mount) => mount,
                None => VmRuntime::mount(&mut app.world, self.shell, id, entry.name, &[])?,
            };
            install(app, id, module.view().ok_or(VmError::MissingModuleChunk)?)?;
            present(app, id, self.shell, report)?;
            Ok::<_, Failure>(mount)
        })?;
        self.mount = Some(mount);
        self.module = module;
        self.index = index;
        Ok(())
    }

    pub fn retire<B: Surface, F: RendererFactory<B>>(self, app: &mut App<B, F>) {
        app.unload_module(self.id);
    }
}
