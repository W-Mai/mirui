//! First-class [`Module`] resource value, [`ModuleResourcesPlugin`], and
//! single-entry declarative [`mount`] / [`try_mount`] aligned with mirui's `.mirx`
//! resource model.
//!
//! Mirrors `Texture::from_mirx` + `ImageResourcesPlugin` + `ResourceManager`:
//! - **Direct / Typed path**: [`Module::from_mirx`] / [`Module::from_mrvm`] and
//!   [`Module::probe_mirx`] validate `ChunkType::MODULE` without assuming the module
//!   contains UI (`#[compose]`), supporting pure `#[model]` / `#[timer]` modules.
//! - **Managed Dynamic path**: [`ModuleResourcesPlugin`] installs
//!   `ResourceManager<Module>` with `ProbeLoader` support, host bridge registrations,
//!   named byte-provider bindings via `ResourcePlugin`, optional desktop file-watch
//!   triggers (`watch_file`), bounded value/probe caches, and automatic hot-reload
//!   synchronization whenever `manager.reload(token)` publishes a new module revision.
//! - **Declarative UI Mounting**: [`mount`] returns a standard
//!   `impl FnOnce(&mut UiScope<'_>) -> Entity` closure usable directly in `ui! { ... }`
//!   and `app.compose(...)`, gracefully rendering a sci-fi diagnostic failure frame on
//!   error instead of panicking; [`try_mount`] returns `Result<Entity, VmError>`.

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::RefCell;
use core::fmt::Display;
use core::task::Poll;

use mirui::__macro_support::ScopeWorldAccess as _;
use mirui::app::plugin::Plugin;
use mirui::app::plugins::ResourcePlugin;
use mirui::core::cache::{Handle, HasSize, MaxSize};
use mirui::core::reactive::Signal;
use mirui::core::resource::{
    FormatMatch, HasProbe, LoadContext, LoadError, LoadInput, Loader, ProbeLoader, ResourceManager,
    SourceBinding,
};
use mirui::core::time::clock_now_ns;
use mirui::ecs::{Entity, World};
use mirui::types::{Color, Dimension, Fixed};
use mirui::ui::layout::Padding;
use mirui::ui::theme::ThemedColor;
use mirui::ui::widgets::Text;
use mirui::ui::{FontSize, Style, UiScope, despawn_subtree};
use mirui_schema::widget::DefaultStyle;

use crate::error::VmError;
use crate::format::{CapabilityMask, ExportKind, ModuleView, VerifyLimits, verify_module};
use crate::linker::{ModuleRegistry, spawn_widget_entity};
use crate::runtime::{ModuleId, VmRuntime};
use crate::val::{IntoVal, Val};
use mirui::core::resource::SharedBytes;

const DEFAULT_VALUES_BUDGET: MaxSize = MaxSize::Bytes(256 * 1024);
const DEFAULT_PROBES_BUDGET: MaxSize = MaxSize::Count(256);
const DEFAULT_MAX_SOURCE_BYTES: usize = 512 * 1024;
const MIRX_MAGIC: [u8; 4] = *b"MIRX";

/// Decoded summary of one `#[preview(...)]` variant in a loaded module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewSummary {
    pub name: String,
    pub fn_name: String,
    pub fn_idx: u16,
    pub width: u16,
    pub height: u16,
    pub theme: Option<String>,
    pub locale: Option<String>,
    pub install: Option<String>,
    pub scale_q8: u16,
    pub screen_radius: u16,
    pub screen_insets: [u16; 4],
    pub safe_insets: Option<[u16; 4]>,
    pub color_format: Option<u8>,
}

impl PreviewSummary {
    pub fn from_view(view: ModuleView<'_>) -> Vec<Self> {
        view.iter_previews()
            .filter_map(|desc| {
                let name = view.get_str(desc.name_str_idx)?;
                let fn_name = view.get_str(desc.fn_name_str_idx)?;
                let opt_str = |idx: u16| {
                    if idx == crate::format::PREVIEW_NONE_STR {
                        None
                    } else {
                        view.get_str(idx).map(String::from)
                    }
                };
                Some(Self {
                    name: String::from(name),
                    fn_name: String::from(fn_name),
                    fn_idx: desc.fn_idx,
                    width: desc.width,
                    height: desc.height,
                    theme: opt_str(desc.theme_str_idx),
                    locale: opt_str(desc.locale_str_idx),
                    install: opt_str(desc.install_str_idx),
                    scale_q8: desc.scale_q8,
                    screen_radius: desc.screen_radius,
                    screen_insets: desc.screen_insets,
                    safe_insets: desc.safe_insets_opt(),
                    color_format: desc.color_format_opt(),
                })
            })
            .collect()
    }
}

/// Metadata probed from `ChunkType::MODULE` without instantiating any runtime state or assuming UI exports.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModuleMeta {
    pub module_name: Option<String>,
    pub abi_fingerprint: u64,
    pub capabilities: CapabilityMask,
    pub composes: Vec<String>,
    pub previews: Vec<PreviewSummary>,
    pub installs: Vec<String>,
    pub systems: Vec<String>,
    pub timers: Vec<String>,
    pub models: Vec<String>,
    pub timer_count: u16,
    pub system_count: u16,
    pub bundle_asset_count: u16,
}

impl ModuleMeta {
    pub const fn empty() -> Self {
        Self {
            module_name: None,
            abi_fingerprint: 0,
            capabilities: CapabilityMask::NONE,
            composes: Vec::new(),
            previews: Vec::new(),
            installs: Vec::new(),
            systems: Vec::new(),
            timers: Vec::new(),
            models: Vec::new(),
            timer_count: 0,
            system_count: 0,
            bundle_asset_count: 0,
        }
    }

    pub fn from_view(view: ModuleView<'_>) -> Self {
        let mut composes = Vec::new();
        let mut installs = Vec::new();
        let mut systems = Vec::new();
        let mut timers = Vec::new();
        let timer_count = (0..view.system_count())
            .filter_map(|i| view.get_system(i))
            .filter(|desc| desc.timer)
            .count() as u16;
        let system_count = (0..view.system_count())
            .filter_map(|i| view.get_system(i))
            .filter(|desc| !desc.timer && !desc.install)
            .count() as u16;
        for export in (0..view.export_count()).filter_map(|i| view.get_export(i)) {
            let names = match export.kind {
                ExportKind::Compose => &mut composes,
                ExportKind::Install => &mut installs,
                ExportKind::System => &mut systems,
                ExportKind::Timer => &mut timers,
                ExportKind::Model | ExportKind::Preview => continue,
            };
            if let Some(name) = view.get_str(export.name_str_idx) {
                names.push(String::from(name));
            }
        }
        let previews = PreviewSummary::from_view(view);
        let mut models = Vec::new();
        for model in view.iter_models().flatten() {
            if let Some(name) = view.get_str(model.name_str_idx) {
                models.push(String::from(name));
            }
        }
        Self {
            module_name: view.module_name().map(String::from),
            abi_fingerprint: view.abi_fingerprint,
            capabilities: view.capabilities,
            composes,
            previews,
            installs,
            systems,
            timers,
            models,
            timer_count,
            system_count,
            bundle_asset_count: view.bundle_asset_count(),
        }
    }

    /// Returns `true` if the module exports at least one `#[compose]` or `#[preview]` entry.
    pub fn has_ui(&self) -> bool {
        !self.composes.is_empty() || !self.previews.is_empty()
    }

    pub fn has_compose(&self, name: &str) -> bool {
        self.composes.iter().any(|c| c == name)
    }

    pub fn has_system(&self, name: &str) -> bool {
        self.systems.iter().any(|entry| entry == name)
    }

    pub fn has_timer(&self, name: &str) -> bool {
        self.timers.iter().any(|entry| entry == name)
    }

    pub fn has_install(&self, name: &str) -> bool {
        self.installs.iter().any(|entry| entry == name)
    }

    pub fn has_model(&self, name: &str) -> bool {
        self.models.iter().any(|m| m == name)
    }
}

impl HasSize for ModuleMeta {
    fn cache_size(&self) -> usize {
        let mut size = size_of::<Self>() + self.module_name.as_ref().map_or(0, String::capacity);
        for names in [
            &self.composes,
            &self.installs,
            &self.systems,
            &self.timers,
            &self.models,
        ] {
            size += names.capacity() * size_of::<String>();
            size += names.iter().map(String::capacity).sum::<usize>();
        }
        size += self.previews.capacity() * size_of::<PreviewSummary>();
        for preview in &self.previews {
            size += preview.name.capacity() + preview.fn_name.capacity();
            for name in [&preview.theme, &preview.locale, &preview.install]
                .into_iter()
                .flatten()
            {
                size += name.capacity();
            }
        }
        size
    }
}

// Immutable verification proof for this exact byte owner and policy. A
// stricter consumer must verify again before using a prebuilt resource.
#[derive(Debug, PartialEq, Eq)]
struct Package {
    bytes: SharedBytes,
    code: core::ops::Range<usize>,
    limits: VerifyLimits,
}

/// Validated `mirvm` module resource value, aligned with `Texture::from_mirx`
/// and `Font::from_mirx`.
///
/// May hold a `.mirx` container (with optional co-packaged `FONT`/`IMAGE`/`VECTOR`/`META`
/// assets) or a standalone `MRVM` payload. Static `&'static [u8]` modules remain strictly
/// zero-copy throughout load and execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    package: Option<Rc<Package>>,
    pub(crate) retained: Option<Rc<crate::format::RetainedStrings>>,
}

impl Module {
    /// Empty sentinel value used as the fallback entry in `ResourceManager<Module>`.
    pub const fn empty() -> Self {
        Self {
            package: None,
            retained: None,
        }
    }

    /// Validate a `.mirx` container (`&'static [u8]`, `Vec<u8>`, or `Rc<[u8]>`) using
    /// default [`VerifyLimits`].
    pub fn from_mirx(bytes: impl Into<SharedBytes>) -> Result<Self, VmError> {
        Self::from_mirx_with(bytes, &VerifyLimits::default())
    }

    /// Validate a `.mirx` container (`&'static [u8]`, `Vec<u8>`, or `Rc<[u8]>`) using
    /// explicit [`VerifyLimits`].
    pub fn from_mirx_with(
        bytes: impl Into<SharedBytes>,
        limits: &VerifyLimits,
    ) -> Result<Self, VmError> {
        let bytes = bytes.into();
        let (off, len) = locate_mrvm_in_mirx(bytes.as_slice())?;
        let _ = verify_module(&bytes.as_slice()[off..off + len], limits)?;
        Ok(Self {
            package: Some(Rc::new(Package {
                bytes,
                code: off..off + len,
                limits: *limits,
            })),
            retained: None,
        })
    }

    /// Validate a standalone `MRVM` bytecode buffer (`&'static [u8]`, `Vec<u8>`, or `Rc<[u8]>`)
    /// using default [`VerifyLimits`].
    pub fn from_mrvm(bytes: impl Into<SharedBytes>) -> Result<Self, VmError> {
        Self::from_mrvm_with(bytes, &VerifyLimits::default())
    }

    /// Validate a standalone `MRVM` bytecode buffer (`&'static [u8]`, `Vec<u8>`, or `Rc<[u8]>`)
    /// using explicit [`VerifyLimits`].
    pub fn from_mrvm_with(
        bytes: impl Into<SharedBytes>,
        limits: &VerifyLimits,
    ) -> Result<Self, VmError> {
        let bytes = bytes.into();
        let _ = verify_module(bytes.as_slice(), limits)?;
        let len = bytes.as_slice().len();
        Ok(Self {
            package: Some(Rc::new(Package {
                bytes,
                code: 0..len,
                limits: *limits,
            })),
            retained: None,
        })
    }

    /// Probe module metadata from a `.mirx` container without instantiating runtime state.
    pub fn probe_mirx(bytes: &[u8]) -> Result<ModuleMeta, VmError> {
        Self::probe_mirx_with(bytes, &VerifyLimits::default())
    }

    /// Probe module metadata with explicit [`VerifyLimits`].
    pub fn probe_mirx_with(bytes: &[u8], limits: &VerifyLimits) -> Result<ModuleMeta, VmError> {
        let (off, len) = locate_mrvm_in_mirx(bytes)?;
        let view = verify_module(&bytes[off..off + len], limits)?;
        Ok(ModuleMeta::from_view(view))
    }

    pub const fn is_empty(&self) -> bool {
        self.package.is_none()
    }

    pub fn is_container(&self) -> bool {
        self.package.as_ref().is_some_and(|p| p.code.start != 0)
    }

    pub fn raw_bytes(&self) -> &[u8] {
        self.package.as_ref().map_or(&[], |p| p.bytes.as_slice())
    }

    pub(crate) fn payload(&self, bytes: &[u8]) -> Result<SharedBytes, VmError> {
        self.package
            .as_ref()
            .and_then(|p| p.bytes.subslice(bytes))
            .ok_or(VmError::Container)
    }

    pub fn mrvm_slice(&self) -> &[u8] {
        self.package
            .as_ref()
            .map_or(&[], |p| &p.bytes[p.code.clone()])
    }

    pub fn view(&self) -> Option<ModuleView<'_>> {
        let package = self.package.as_ref()?;
        let mut view =
            crate::format::verify_module_unchecked_slice(&package.bytes[package.code.clone()]);
        view.retained = self.retained.as_deref();
        Some(view)
    }

    pub(crate) fn verified_view(&self, limits: &VerifyLimits) -> Result<ModuleView<'_>, VmError> {
        if let Some(package) = &self.package
            && package.limits == *limits
        {
            return self.view().ok_or(VmError::ModuleNotFound);
        }
        Ok(verify_module(self.mrvm_slice(), limits)?)
    }

    pub(crate) fn retained_bytes(&self) -> usize {
        self.retained.as_deref().map_or(0, |pool| pool.bytes())
    }

    pub fn meta(&self) -> ModuleMeta {
        self.view()
            .map(ModuleMeta::from_view)
            .unwrap_or_else(ModuleMeta::empty)
    }

    pub fn module_name(&self) -> Option<&str> {
        self.view().and_then(|v| v.module_name())
    }
}

impl HasSize for Module {
    fn cache_size(&self) -> usize {
        self.package
            .as_ref()
            .map_or(0, |p| {
                p.bytes
                    .buffer_bytes()
                    .saturating_add(core::mem::size_of::<Package>())
            })
            .saturating_add(self.retained_bytes())
            .max(1)
    }
}

impl HasProbe for Module {
    type Meta = ModuleMeta;

    fn extract_meta(&self) -> ModuleMeta {
        self.meta()
    }
}

const BUNDLE_STANDARD_CRITICAL_CHUNKS: &[mirx::ChunkType] = &[
    mirx::ChunkType::IMAGE,
    mirx::ChunkType::FRAMES,
    mirx::ChunkType::VECTOR,
    mirx::ChunkType::FONT,
    mirx::ChunkType::META,
    mirx::ChunkType::PALETTE,
];

fn locate_mrvm_in_mirx(mirx_bytes: &[u8]) -> Result<(usize, usize), VmError> {
    let read_options =
        mirx::reader::ReadOptions::new().with_critical_chunks(BUNDLE_STANDARD_CRITICAL_CHUNKS);
    let reader = mirx::Reader::open_for::<mirx::module::ModuleView<'_>>(mirx_bytes, &read_options)
        .map_err(|_| VmError::Container)?;
    let chunk = reader
        .primary()
        .filter(|c| c.chunk_type() == mirx::ChunkType::MODULE)
        .or_else(|| reader.chunks_of(mirx::ChunkType::MODULE).next())
        .ok_or(VmError::MissingModuleChunk)?;
    let _ = chunk
        .module()
        .map_err(|_| VmError::Container)?
        .ok_or(VmError::MissingModuleChunk)?;
    let range = chunk.payload_range();
    Ok((range.start, range.len()))
}

/// Token-driven `.mirx` module loader mirroring `mirui::render::texture::MirxLoader`.
///
/// Accepts closures returning static `&'static [u8]`, owned `Vec<u8>`, or `Rc<[u8]>`
/// (supporting both `include_bytes!` and runtime `mircc` compilation).
pub struct ModuleLoader<F> {
    fetch: F,
    limits: VerifyLimits,
    max_bytes: usize,
}

impl<F, B> ModuleLoader<F>
where
    F: Fn(&str) -> Option<B> + 'static,
    B: Into<SharedBytes>,
{
    pub fn new(fetch: F) -> Self {
        Self {
            fetch,
            limits: VerifyLimits::default(),
            max_bytes: DEFAULT_MAX_SOURCE_BYTES,
        }
    }

    /// Reject an oversized source before parsing the container or allocating verifier buffers.
    pub const fn with_max_source_bytes(mut self, bytes: usize) -> Self {
        self.max_bytes = bytes;
        self
    }

    pub const fn with_limits(mut self, limits: VerifyLimits) -> Self {
        self.limits = limits;
        self
    }
}

impl<F, B> Loader<Module> for ModuleLoader<F>
where
    F: Fn(&str) -> Option<B> + 'static,
    B: Into<SharedBytes>,
{
    type State = Option<Module>;

    fn recognize(&self, input: LoadInput<'_>) -> FormatMatch {
        match input {
            LoadInput::Token(_) => FormatMatch::Match,
            LoadInput::Bytes { .. } => FormatMatch::NoMatch,
        }
    }

    fn poll_load(
        &self,
        state: &mut Self::State,
        cx: &mut LoadContext<'_>,
    ) -> Poll<Result<Module, LoadError>> {
        if let Some(module) = state.take() {
            return Poll::Ready(Ok(module));
        }
        let Some(bytes) = (self.fetch)(cx.token()) else {
            return Poll::Ready(Err(LoadError::NotMine));
        };
        let res = load_package(bytes, &self.limits, self.max_bytes)
            .map_err(|_| LoadError::Failed("invalid mirx module"));
        Poll::Ready(res)
    }
}

impl<F, B> ProbeLoader<Module> for ModuleLoader<F>
where
    F: Fn(&str) -> Option<B> + 'static,
    B: Into<SharedBytes>,
{
    fn poll_probe(
        &self,
        state: &mut Self::State,
        cx: &mut LoadContext<'_>,
    ) -> Poll<Result<ModuleMeta, LoadError>> {
        let module = core::task::ready!(self.poll_load(state, cx))?;
        keep_probe(state, module)
    }
}

fn load_package(
    bytes: impl Into<SharedBytes>,
    limits: &VerifyLimits,
    max_bytes: usize,
) -> Result<Module, VmError> {
    let bytes = bytes.into();
    if bytes.len() > max_bytes {
        return Err(VmError::ResourceLimitExceeded);
    }
    Module::from_mirx_with(bytes, limits)
}

// A request can be promoted to a value while its probe is being polled.
// Its state is reset on completion, cancellation or a generation change.
fn keep_probe(state: &mut Option<Module>, module: Module) -> Poll<Result<ModuleMeta, LoadError>> {
    let meta = module.meta();
    *state = Some(module);
    Poll::Ready(Ok(meta))
}

/// Fallible token loader used by [`ModuleResourcesPlugin::with_byte_loader`]
/// so runtime compilers (like `mircc`) can report rich error strings to `on_sync`
/// while `ResourceManager<Module>` preserves the previous cached value.
struct FallibleModuleLoader<F> {
    fetch: F,
    limits: VerifyLimits,
    max_bytes: usize,
    errors: Rc<RefCell<Vec<(String, String, u64)>>>,
}

#[inline]
fn elapsed_us_since(start_ns: u64) -> u64 {
    clock_now_ns().saturating_sub(start_ns) / 1_000
}

impl<F, B, E> Loader<Module> for FallibleModuleLoader<F>
where
    F: Fn(&str, usize) -> Option<Result<B, E>> + 'static,
    B: Into<SharedBytes>,
    E: Display,
{
    type State = Option<Module>;

    fn recognize(&self, input: LoadInput<'_>) -> FormatMatch {
        match input {
            LoadInput::Token(_) => FormatMatch::Match,
            LoadInput::Bytes { .. } => FormatMatch::NoMatch,
        }
    }

    fn poll_load(
        &self,
        state: &mut Self::State,
        cx: &mut LoadContext<'_>,
    ) -> Poll<Result<Module, LoadError>> {
        if let Some(module) = state.take() {
            return Poll::Ready(Ok(module));
        }
        let start_ns = clock_now_ns();
        let Some(outcome) = (self.fetch)(cx.token(), self.max_bytes) else {
            return Poll::Ready(Err(LoadError::NotMine));
        };
        let elapsed_us = elapsed_us_since(start_ns);
        match outcome {
            Ok(bytes) => match load_package(bytes, &self.limits, self.max_bytes) {
                Ok(module) => Poll::Ready(Ok(module)),
                Err(err) => {
                    self.errors.borrow_mut().push((
                        String::from(cx.token()),
                        format!("verify failed: {err}"),
                        elapsed_us,
                    ));
                    Poll::Ready(Err(LoadError::Failed("invalid mirx module")))
                }
            },
            Err(err) => {
                self.errors.borrow_mut().push((
                    String::from(cx.token()),
                    err.to_string(),
                    elapsed_us,
                ));
                Poll::Ready(Err(LoadError::Failed("module compile failed")))
            }
        }
    }
}

impl<F, B, E> ProbeLoader<Module> for FallibleModuleLoader<F>
where
    F: Fn(&str, usize) -> Option<Result<B, E>> + 'static,
    B: Into<SharedBytes>,
    E: Display,
{
    fn poll_probe(
        &self,
        state: &mut Self::State,
        cx: &mut LoadContext<'_>,
    ) -> Poll<Result<ModuleMeta, LoadError>> {
        let Some(outcome) = (self.fetch)(cx.token(), self.max_bytes) else {
            return Poll::Ready(Err(LoadError::NotMine));
        };
        let bytes = outcome.map_err(|_| LoadError::Failed("module compile failed"))?;
        let module = load_package(bytes, &self.limits, self.max_bytes)
            .map_err(|_| LoadError::Failed("invalid mirx module"))?;
        keep_probe(state, module)
    }
}

/// Byte-source `.mirx` module decoder bound to `ResourcePlugin` `AssetProvider` sources.
pub struct SourceModuleLoader {
    limits: VerifyLimits,
    max_bytes: usize,
}

impl SourceModuleLoader {
    pub const fn new(limits: VerifyLimits, max_bytes: usize) -> Self {
        Self { limits, max_bytes }
    }
}

#[derive(Default)]
pub struct SourceMirxReadState {
    buf: Vec<u8>,
    probed: Option<Module>,
}

impl Loader<Module> for SourceModuleLoader {
    type State = SourceMirxReadState;

    fn recognize(&self, input: LoadInput<'_>) -> FormatMatch {
        match input {
            LoadInput::Token(_) => FormatMatch::NoMatch,
            LoadInput::Bytes { prefix, .. } => {
                if prefix.len() < MIRX_MAGIC.len() {
                    FormatMatch::Need(MIRX_MAGIC.len())
                } else if prefix[..MIRX_MAGIC.len()] == MIRX_MAGIC {
                    FormatMatch::Match
                } else {
                    FormatMatch::NoMatch
                }
            }
        }
    }

    fn poll_load(
        &self,
        state: &mut Self::State,
        cx: &mut LoadContext<'_>,
    ) -> Poll<Result<Module, LoadError>> {
        if let Some(module) = state.probed.take() {
            return Poll::Ready(Ok(module));
        }
        if state.buf.is_empty() {
            let info = cx
                .source_info()
                .ok_or(LoadError::Failed("missing source metadata"))?;
            if info.consistency != mirui::core::resource::SourceConsistency::Stable {
                return Poll::Ready(Err(LoadError::Failed("unstable module source")));
            }
            let len = info
                .len
                .and_then(|len| usize::try_from(len).ok())
                .ok_or(LoadError::Failed("missing or invalid module length"))?;
            if len == 0 || len > self.max_bytes {
                return Poll::Ready(Err(LoadError::Failed("module exceeds max_bytes budget")));
            }
            if let Some(mapping) = cx.take_mapping()? {
                return Poll::Ready(
                    load_package(mapping, &self.limits, self.max_bytes)
                        .map_err(|_| LoadError::Failed("invalid mirx module")),
                );
            }
            state
                .buf
                .try_reserve_exact(len)
                .map_err(|_| LoadError::Failed("module buffer allocation failed"))?;
            state.buf.resize(len, 0);
        }
        core::task::ready!(cx.poll_read_exact(0, &mut state.buf))?;
        Poll::Ready(
            load_package(
                core::mem::take(&mut state.buf),
                &self.limits,
                self.max_bytes,
            )
            .map_err(|_| LoadError::Failed("invalid mirx module")),
        )
    }
}

impl ProbeLoader<Module> for SourceModuleLoader {
    fn poll_probe(
        &self,
        state: &mut Self::State,
        cx: &mut LoadContext<'_>,
    ) -> Poll<Result<ModuleMeta, LoadError>> {
        let module = core::task::ready!(self.poll_load(state, cx))?;
        keep_probe(&mut state.probed, module)
    }
}

/// Event emitted to [`ModuleResourcesPlugin::on_sync`] whenever a managed token
/// instantiates, hot-reloads, or fails to compile/verify.
#[derive(Clone, Debug)]
pub struct ModuleSyncEvent {
    pub token: String,
    pub module_id: Option<ModuleId>,
    pub is_reload: bool,
    pub mirx_len: usize,
    pub elapsed_us: u64,
    pub error: Option<String>,
}

/// Callback fired when [`ModuleResourcesPlugin`] instantiates, hot-reloads, or
/// reports a loader error for a managed token.
pub type SyncOutcomeCallback = Rc<dyn Fn(&ModuleSyncEvent) + 'static>;

struct ManagedToken {
    token: Rc<str>,
    last_handle: Option<Handle<Module>>,
    module_id: Option<ModuleId>,
    _signal: Rc<Signal<()>>,
}

struct PendingMount {
    parent: Entity,
    placeholder: Entity,
    token: String,
    entry: String,
    args: [Val; 8],
    arg_len: u8,
}

mod file_watcher {
    use alloc::string::String;
    use alloc::vec::Vec;

    #[cfg(all(feature = "std", not(target_arch = "wasm32")))]
    mod imp {
        use alloc::string::String;
        use alloc::vec::Vec;
        use std::path::{Path, PathBuf};
        use std::time::SystemTime;

        use mirui::core::time::clock_now_ns;

        const DEFAULT_POLL_INTERVAL_NS: u64 = 120_000_000;

        struct WatchedFile {
            token: String,
            path: PathBuf,
            last_mtime: Option<SystemTime>,
            last_len: Option<u64>,
        }

        fn file_stamp(path: &Path) -> (Option<SystemTime>, Option<u64>) {
            match std::fs::metadata(path) {
                Ok(m) => (m.modified().ok(), Some(m.len())),
                Err(_) => (None, None),
            }
        }

        pub(crate) struct WatchList {
            entries: Vec<(String, PathBuf)>,
        }

        impl WatchList {
            pub(crate) fn new() -> Self {
                Self {
                    entries: Vec::new(),
                }
            }

            pub(crate) fn push(&mut self, token: String, path: PathBuf) {
                self.entries.push((token, path));
            }

            pub(crate) fn drain_into(
                &mut self,
                watcher: &mut FileWatcher,
                mut on_token: impl FnMut(&str),
            ) {
                for (token, path) in self.entries.drain(..) {
                    on_token(&token);
                    watcher.watch(token, path);
                }
            }
        }

        pub(crate) struct FileWatcher {
            files: Vec<WatchedFile>,
            poll_interval_ns: u64,
            last_poll_ns: u64,
        }

        impl FileWatcher {
            pub(crate) fn new() -> Self {
                Self::new_at(clock_now_ns())
            }

            pub(crate) fn new_at(now_ns: u64) -> Self {
                Self {
                    files: Vec::new(),
                    poll_interval_ns: DEFAULT_POLL_INTERVAL_NS,
                    last_poll_ns: now_ns,
                }
            }

            pub(crate) fn watch(&mut self, token: String, path: PathBuf) {
                let (last_mtime, last_len) = file_stamp(&path);
                self.files.push(WatchedFile {
                    token,
                    path,
                    last_mtime,
                    last_len,
                });
            }

            pub(crate) fn poll_changed(&mut self) -> Vec<String> {
                self.poll_changed_at(clock_now_ns())
            }

            pub(crate) fn poll_changed_at(&mut self, now_ns: u64) -> Vec<String> {
                if self.files.is_empty() {
                    return Vec::new();
                }
                if now_ns.saturating_sub(self.last_poll_ns) < self.poll_interval_ns {
                    return Vec::new();
                }
                self.last_poll_ns = now_ns;
                let mut changed = Vec::new();
                for watch in &mut self.files {
                    let (mtime, len) = file_stamp(&watch.path);
                    if mtime != watch.last_mtime || len != watch.last_len {
                        watch.last_mtime = mtime;
                        watch.last_len = len;
                        changed.push(watch.token.clone());
                    }
                }
                changed
            }
        }
    }

    #[cfg(not(all(feature = "std", not(target_arch = "wasm32"))))]
    mod imp {
        use alloc::string::String;
        use alloc::vec::Vec;

        pub(crate) struct WatchList;

        impl WatchList {
            #[inline]
            pub(crate) fn new() -> Self {
                Self
            }

            #[inline]
            pub(crate) fn drain_into(
                &mut self,
                _watcher: &mut FileWatcher,
                _on_token: impl FnMut(&str),
            ) {
            }
        }

        pub(crate) struct FileWatcher;

        impl FileWatcher {
            #[inline]
            pub(crate) fn new() -> Self {
                Self
            }

            #[inline]
            pub(crate) fn poll_changed(&mut self) -> Vec<String> {
                Vec::new()
            }
        }

        // Guarantee zero memory overhead on no_std MCU and wasm32 targets.
        const _: () = assert!(
            core::mem::size_of::<WatchList>() == 0 && core::mem::size_of::<FileWatcher>() == 0
        );
    }

    pub(super) use imp::{FileWatcher, WatchList};

    #[inline]
    pub(super) fn poll_world(sync: &mut super::ModuleSyncState) -> Vec<String> {
        sync.file_watcher.poll_changed()
    }
}

/// Per-`World` synchronization bridge connecting `ResourceManager<Module>`
/// to [`VmRuntime`].
pub(crate) struct ModuleSyncState {
    max_source_bytes: usize,
    managed: Vec<ManagedToken>,
    pending_mounts: Vec<PendingMount>,
    pending_modules: Vec<PendingRequest>,
    on_sync: Vec<SyncOutcomeCallback>,
    loader_errors: Rc<RefCell<Vec<(String, String, u64)>>>,
    file_watcher: file_watcher::FileWatcher,
}

impl ModuleSyncState {
    fn new(
        loader_errors: Rc<RefCell<Vec<(String, String, u64)>>>,
        max_source_bytes: usize,
    ) -> Self {
        Self {
            max_source_bytes,
            managed: Vec::new(),
            pending_mounts: Vec::new(),
            pending_modules: Vec::new(),
            on_sync: Vec::new(),
            loader_errors,
            file_watcher: file_watcher::FileWatcher::new(),
        }
    }

    fn ensure_watched(&mut self, manager: &ResourceManager<Module>, token: &str) {
        if self.managed.iter().any(|m| m.token.as_ref() == token) {
            return;
        }
        let signal = manager.subscribe(token);
        self.managed.push(ManagedToken {
            token: Rc::from(token),
            last_handle: None,
            module_id: None,
            _signal: signal,
        });
    }

    /// Keep watching the token. Its next published revision must create
    /// a new instance because the previous id has been retired.
    pub(crate) fn forget_instance(world: &World, id: ModuleId) {
        if let Some(sync) = world.resource::<RefCell<Self>>() {
            for entry in &mut sync.borrow_mut().managed {
                if entry.module_id == Some(id) {
                    entry.module_id = None;
                }
            }
        }
    }

    pub(crate) fn module_id_for_token(&self, token: &str) -> Option<ModuleId> {
        self.managed
            .iter()
            .find(|m| m.token.as_ref() == token)
            .and_then(|m| m.module_id)
    }
}

#[cfg(all(feature = "std", not(target_arch = "wasm32")))]
fn read_module_file(path: &std::path::Path, max_bytes: usize) -> std::io::Result<Vec<u8>> {
    use std::io::{Error, ErrorKind, Read};
    let mut file = std::fs::File::open(path)?;
    let len = usize::try_from(file.metadata()?.len())
        .ok()
        .filter(|len| *len <= max_bytes)
        .ok_or_else(|| Error::new(ErrorKind::InvalidData, "module exceeds source budget"))?;
    let mut data = Vec::new();
    data.try_reserve_exact(len)
        .map_err(|_| ErrorKind::OutOfMemory)?;
    data.resize(len, 0);
    file.read_exact(&mut data)?;
    if file.read(&mut [0])? != 0 {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "module length changed during read",
        ));
    }
    Ok(data)
}

type ModuleLoaderConfig = Box<
    dyn FnOnce(
            &ResourceManager<Module>,
            VerifyLimits,
            usize,
            Rc<RefCell<Vec<(String, String, u64)>>>,
        ) + 'static,
>;
type RegistryConfig = Box<dyn FnOnce(&mut ModuleRegistry) + 'static>;

enum SeedEntry {
    Bytes(Cow<'static, str>, SharedBytes),
    Prebuilt(Cow<'static, str>, Module),
}

/// Installs `ResourceManager<Module>` + [`VmRuntime`] synchronization,
/// mirroring `mirui::app::plugins::ImageResourcesPlugin`.
///
/// **Inserts**
/// - resource: `ResourceManager<Module>`
/// - resource: `VmRuntime` (if not already present)
/// - tick hook (`on_tick`): owner-thread loader polling, watched-file polling,
///   and `VmRuntime` instantiate/reload sync
/// - start hook (`on_start`): binds named byte providers from `ResourcePlugin`
pub struct ModuleResourcesPlugin {
    profile: crate::NativeProfile,
    values_budget: MaxSize,
    probes_budget: MaxSize,
    limits: Option<VerifyLimits>,
    max_source_bytes: usize,
    seeds: Vec<SeedEntry>,
    loaders: Vec<ModuleLoaderConfig>,
    registry_configs: Vec<RegistryConfig>,
    host_reflectors: Vec<Rc<dyn crate::inspect::HostModelReflector>>,
    sources: Vec<SourceBinding>,
    on_sync: Vec<SyncOutcomeCallback>,
    watched_files: file_watcher::WatchList,
    last_frame_tick_ns: Option<u64>,
}

impl Default for ModuleResourcesPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl ModuleResourcesPlugin {
    pub fn new() -> Self {
        Self::from_profile(crate::NativeProfile::default())
    }

    /// Initialize the VM with selected calls before resolving any resources.
    /// Use the default plugin to reuse a VM that is already installed.
    ///
    /// # Panics
    ///
    /// Installing an explicit selection on an existing VM would invalidate
    /// linked modules, so plugin setup rejects it.
    pub fn from_profile(profile: crate::NativeProfile) -> Self {
        Self {
            profile,
            values_budget: DEFAULT_VALUES_BUDGET,
            probes_budget: DEFAULT_PROBES_BUDGET,
            limits: None,
            max_source_bytes: DEFAULT_MAX_SOURCE_BYTES,
            seeds: Vec::new(),
            loaders: Vec::new(),
            registry_configs: Vec::new(),
            host_reflectors: Vec::new(),
            sources: Vec::new(),
            on_sync: Vec::new(),
            watched_files: file_watcher::WatchList::new(),
            last_frame_tick_ns: None,
        }
    }

    pub fn with_values_budget(mut self, budget: MaxSize) -> Self {
        self.values_budget = budget;
        self
    }

    pub fn with_probes_budget(mut self, budget: MaxSize) -> Self {
        self.probes_budget = budget;
        self
    }

    pub fn with_verify_limits(mut self, limits: VerifyLimits) -> Self {
        self.limits = Some(limits);
        self
    }

    /// Bound built-in sources before reading and every managed module before activation.
    /// Custom loaders control their own temporary buffers.
    pub fn with_max_source_bytes(mut self, bytes: usize) -> Self {
        self.max_source_bytes = bytes;
        self
    }

    /// Register a `.mirx` module under `token` from `&'static [u8]`, `Vec<u8>`, or `Rc<[u8]>`.
    pub fn with_mirx(
        mut self,
        token: impl Into<Cow<'static, str>>,
        bytes: impl Into<SharedBytes>,
    ) -> Self {
        self.seeds
            .push(SeedEntry::Bytes(token.into(), bytes.into()));
        self
    }

    /// Register an already-validated [`Module`] under `token`.
    pub fn with_static(mut self, token: impl Into<Cow<'static, str>>, module: Module) -> Self {
        self.seeds.push(SeedEntry::Prebuilt(token.into(), module));
        self
    }

    /// Bind module tokens to a named byte provider installed via `ResourcePlugin`.
    pub fn with_source(
        mut self,
        name: &'static str,
        resolve: impl Fn(&str) -> Option<Cow<'static, str>> + 'static,
    ) -> Self {
        self.sources.push(SourceBinding::new(name, resolve));
        self
    }

    /// Configure custom [`Loader<Module>`] / [`ProbeLoader<Module>`] entries.
    pub fn with_loader<L>(mut self, configure: L) -> Self
    where
        L: FnOnce(&ResourceManager<Module>) + 'static,
    {
        self.loaders
            .push(Box::new(move |manager, _, _, _| configure(manager)));
        self
    }

    /// Install a fallible token-to-bytes loader (ideal for runtime `mircc` compilation)
    /// that surfaces rich compile/verify errors to [`Self::on_sync`] while
    /// `ResourceManager<Module>` preserves the previous cached module.
    ///
    /// Uses the final [`Self::with_verify_limits`] configured on this plugin regardless
    /// of builder call order.
    pub fn with_byte_loader<F, B, E>(self, fetch: F) -> Self
    where
        F: Fn(&str) -> Option<Result<B, E>> + 'static,
        B: Into<SharedBytes>,
        E: Display + 'static,
    {
        self.byte_loader(move |token, _| fetch(token))
    }

    fn byte_loader<F, B, E>(mut self, fetch: F) -> Self
    where
        F: Fn(&str, usize) -> Option<Result<B, E>> + 'static,
        B: Into<SharedBytes>,
        E: Display + 'static,
    {
        self.loaders
            .push(Box::new(move |manager, limits, max_bytes, errors| {
                manager.add_probed_loader(FallibleModuleLoader {
                    fetch,
                    limits,
                    max_bytes,
                    errors,
                });
            }));
        self
    }

    /// Register a [`mirui::api::NativeApi`] description and thunk table in
    /// `VmRuntime`'s [`ModuleRegistry`].
    ///
    /// Panics during plugin setup if the description is malformed or another
    /// description with the same namespace is already registered.
    pub fn with_native_api<N: mirui::api::NativeApi>(mut self) -> Self {
        self.registry_configs.push(Box::new(|reg| {
            reg.register_native::<N>().unwrap_or_else(|err| {
                panic!(
                    "ModuleResourcesPlugin: failed to register native API `{}`: {err:?}",
                    const { N::BINDING.description.namespace }
                )
            });
        }));
        self
    }

    /// Register a runtime-loaded [`mirui::api::ApiDescription`] with an explicit
    /// thunk table (used by preview hosts that auto-stub `.mrapi` extensions).
    #[doc(hidden)]
    pub fn with_native_parts(
        mut self,
        desc: &'static mirui::api::ApiDescription,
        thunks: Vec<crate::native::NativeThunk>,
    ) -> Self {
        self.registry_configs.push(Box::new(move |reg| {
            let _ = reg.register_native_parts(desc, thunks);
        }));
        self
    }

    /// Register a runtime-loaded [`mirui::api::ApiDescription`] backed by a
    /// stateful [`crate::native::DynamicNativeHandler`].
    pub fn with_dynamic_native_api(
        mut self,
        desc: &'static mirui::api::ApiDescription,
        handler: Box<dyn crate::native::DynamicNativeHandler>,
    ) -> Self {
        self.registry_configs.push(Box::new(move |reg| {
            let _ = reg.register_dynamic_native(desc, handler);
        }));
        self
    }

    /// Register an opt-in [`crate::inspect::HostModelReflector`] on `VmRuntime`.
    pub fn with_host_reflector(
        mut self,
        reflector: Rc<dyn crate::inspect::HostModelReflector>,
    ) -> Self {
        self.host_reflectors.push(reflector);
        self
    }

    /// Register a standalone [`mirui::api::ModuleAsset`] decoder in `VmRuntime`'s
    /// [`ModuleRegistry`] (matching [`VmRuntime::with_asset`]).
    pub fn with_asset<A: mirui::api::ModuleAsset>(mut self) -> Self {
        self.registry_configs.push(Box::new(|reg| {
            reg.register_asset::<A>();
        }));
        self
    }

    /// Watch a file on disk and automatically call `ResourceManager<Module>::reload(token)`
    /// whenever its modification timestamp or byte length changes.
    #[cfg(all(feature = "std", not(target_arch = "wasm32")))]
    pub fn watch_file(
        mut self,
        token: impl Into<String>,
        path: impl Into<std::path::PathBuf>,
    ) -> Self {
        self.watched_files.push(token.into(), path.into());
        self
    }

    /// Load a `.mirx` module from `path` on disk under `token` and automatically
    /// hot-reload whenever the file changes.
    #[cfg(all(feature = "std", not(target_arch = "wasm32")))]
    pub fn with_watched_file(
        self,
        token: impl Into<Cow<'static, str>>,
        path: impl Into<std::path::PathBuf>,
    ) -> Self {
        let token_cow = token.into();
        let token_owned = token_cow.into_owned();
        let path = path.into();
        let loader_token = token_owned.clone();
        let loader_path = path.clone();
        self.byte_loader(move |requested, max_bytes| {
            if requested == loader_token {
                Some(
                    read_module_file(&loader_path, max_bytes).map_err(|err| {
                        format!("failed to read `{}`: {err}", loader_path.display())
                    }),
                )
            } else {
                None
            }
        })
        .watch_file(token_owned, path)
    }

    /// Load a `.mirx` module from `path` on disk under `token` with automatic
    /// hot-reload, falling back to `fallback` (e.g. `include_bytes!(...)`) when
    /// `path` does not exist yet on disk.
    #[cfg(all(feature = "std", not(target_arch = "wasm32")))]
    pub fn with_watched_file_fallback(
        self,
        token: impl Into<Cow<'static, str>>,
        path: impl Into<std::path::PathBuf>,
        fallback: impl Into<SharedBytes>,
    ) -> Self {
        let token_cow = token.into();
        let token_owned = token_cow.into_owned();
        let path = path.into();
        let fallback = fallback.into();
        let loader_token = token_owned.clone();
        let loader_path = path.clone();
        self.byte_loader(move |requested, max_bytes| {
            if requested == loader_token {
                match read_module_file(&loader_path, max_bytes) {
                    Ok(bytes) => Some(Ok(SharedBytes::from(bytes))),
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                        Some(Ok(fallback.clone()))
                    }
                    Err(err) => Some(Err(format!(
                        "failed to read `{}`: {err}",
                        loader_path.display()
                    ))),
                }
            } else {
                None
            }
        })
        .watch_file(token_owned, path)
    }

    /// Register a callback notified whenever a managed token instantiates,
    /// hot-reloads, or reports a loader error.
    pub fn on_sync(mut self, callback: impl Fn(&ModuleSyncEvent) + 'static) -> Self {
        self.on_sync.push(Rc::new(callback));
        self
    }

    /// Look up the live [`ModuleId`] instantiated for a managed resource `token`,
    /// synchronously resolving and instantiating it if ready in `ResourceManager<Module>`.
    #[doc(hidden)]
    pub fn resolve_module_id(world: &mut World, token: &str) -> Option<ModuleId> {
        sync_token_now(world, token)
    }
}

impl Plugin for ModuleResourcesPlugin {
    fn build(&mut self, app: &mut mirui::app::PluginContext<'_>) {
        VmRuntime::ensure_installed_with(app.world, self.profile);
        let limits = self.limits.unwrap_or_else(|| {
            app.world
                .resource::<VmRuntime>()
                .map(|rt| rt.limits)
                .unwrap_or_default()
        });
        self.limits = Some(limits);
        if let Some(rt) = app.world.resource_mut::<VmRuntime>() {
            rt.limits = limits;
            for configure in self.registry_configs.drain(..) {
                configure(&mut rt.registry);
            }
            for reflector in self.host_reflectors.drain(..) {
                rt.register_host_reflector(reflector);
            }
        }

        let manager = ResourceManager::<Module>::new(self.values_budget, Module::empty())
            .with_probes(self.probes_budget, ModuleMeta::empty());

        let loader_errors = Rc::new(RefCell::new(Vec::new()));
        let mut seeded_tokens = Vec::new();
        for entry in self.seeds.drain(..) {
            let (token, module) = match entry {
                SeedEntry::Bytes(token, bytes) => {
                    let module = load_package(bytes, &limits, self.max_source_bytes)
                        .unwrap_or_else(|err| {
                            panic!("ModuleResourcesPlugin: bad mirx for {token:?}: {err}")
                        });
                    (token, module)
                }
                SeedEntry::Prebuilt(token, module) => {
                    assert!(
                        module.raw_bytes().len() <= self.max_source_bytes,
                        "module exceeds source budget"
                    );
                    (token, module)
                }
            };
            let token_owned = token.into_owned();
            manager.add_static(token_owned.clone(), module);
            seeded_tokens.push(token_owned);
        }
        for configure in self.loaders.drain(..) {
            configure(
                &manager,
                limits,
                self.max_source_bytes,
                Rc::clone(&loader_errors),
            );
        }

        let mut sync = ModuleSyncState::new(loader_errors, self.max_source_bytes);
        sync.on_sync.append(&mut self.on_sync);
        for token in &seeded_tokens {
            sync.ensure_watched(&manager, token);
        }
        let mut watcher = file_watcher::FileWatcher::new();
        self.watched_files.drain_into(&mut watcher, |token| {
            sync.ensure_watched(&manager, token);
        });
        sync.file_watcher = watcher;

        app.world.insert_resource(manager);
        app.world.insert_resource(RefCell::new(sync));

        // Eagerly instantiate pre-seeded static modules so first-frame `ui!` composition
        // sees them immediately before the first `app.step()`.
        for token in &seeded_tokens {
            let _ = sync_token_now(app.world, token);
        }
    }

    fn name(&self) -> &'static str {
        "ModuleResourcesPlugin"
    }

    fn on_start(&mut self, world: &mut World) {
        if !self.sources.is_empty()
            && let Some(manager) = world.resource::<ResourceManager<Module>>()
        {
            manager.add_probed_loader(SourceModuleLoader::new(
                self.limits.unwrap_or_default(),
                self.max_source_bytes,
            ));
        }
        ResourcePlugin::bind_manager_sources::<Module>(world, core::mem::take(&mut self.sources))
            .expect("unknown module byte source");
    }

    fn on_tick(&mut self, world: &mut World) {
        let now = world
            .resource::<mirui::ecs::MonoClock>()
            .map_or_else(clock_now_ns, mirui::ecs::MonoClock::now_ns);
        if let Some(last) = self.last_frame_tick_ns.replace(now) {
            VmRuntime::advance_frames(world, now.saturating_sub(last));
        }
        poll_watched_files(world);
        ResourcePlugin::poll_manager::<Module>(world);
        sync_all_managed_tokens(world);
    }
}

#[inline(never)]
fn poll_watched_files(world: &mut World) {
    let changed_tokens: Vec<String> = {
        let Some(sync_cell) = world.resource::<RefCell<ModuleSyncState>>() else {
            return;
        };
        let Ok(mut sync) = sync_cell.try_borrow_mut() else {
            return;
        };
        file_watcher::poll_world(&mut sync)
    };
    if changed_tokens.is_empty() {
        return;
    }
    if let Some(manager) = world.resource::<ResourceManager<Module>>() {
        for token in changed_tokens {
            let _ = manager.reload(&token);
        }
    }
}

/// Synchronize a single managed token immediately (used for pre-seeded tokens and
/// synchronous `mirvm::mount("token::entry")` resolution).
pub(crate) fn sync_token_now(world: &mut World, token: &str) -> Option<ModuleId> {
    {
        let manager = world.resource::<ResourceManager<Module>>()?;
        let sync_cell = world.resource::<RefCell<ModuleSyncState>>()?;
        let Ok(mut sync) = sync_cell.try_borrow_mut() else {
            return None;
        };
        sync.ensure_watched(manager, token);
    }
    sync_all_managed_tokens(world);
    world
        .resource::<RefCell<ModuleSyncState>>()
        .and_then(|s| s.try_borrow().ok()?.module_id_for_token(token))
}

struct PendingRequest {
    token: String,
    waiter: crate::scheduled::PendingWaiter,
}

pub(crate) fn watch_module(
    world: &World,
    token: &str,
    waiter: crate::scheduled::PendingWaiter,
) -> bool {
    let Some(manager) = world.resource::<ResourceManager<Module>>() else {
        return false;
    };
    let Some(sync) = world.resource::<RefCell<ModuleSyncState>>() else {
        return false;
    };
    let Ok(mut sync) = sync.try_borrow_mut() else {
        return false;
    };
    sync.ensure_watched(manager, token);
    sync.pending_modules
        .retain(|request| request.waiter.strong_count() != 0);
    sync.pending_modules.push(PendingRequest {
        token: token.into(),
        waiter,
    });
    true
}

fn finish_pending_modules(world: &mut World, errors: &[ModuleSyncEvent]) {
    let mut index = 0;
    loop {
        let ready = {
            let Some(sync) = world.resource::<RefCell<ModuleSyncState>>() else {
                return;
            };
            let mut sync = sync.borrow_mut();
            let Some(request) = sync.pending_modules.get(index) else {
                return;
            };
            if request.waiter.strong_count() == 0 {
                sync.pending_modules.swap_remove(index);
                continue;
            }
            let token = request.token.as_str();
            let outcome = if let Some(id) = sync.module_id_for_token(token) {
                Ok(id)
            } else if errors.iter().any(|event| event.token == token)
                || world
                    .resource::<ResourceManager<Module>>()
                    .is_some_and(|manager| manager.is_failed(token))
                || sync
                    .managed
                    .iter()
                    .any(|entry| entry.token.as_ref() == token && entry.last_handle.is_some())
            {
                Err(VmError::ModuleNotFound)
            } else {
                index += 1;
                continue;
            };
            (sync.pending_modules.swap_remove(index), outcome)
        };
        let (request, outcome) = ready;
        if let Some(slot) = request.waiter.upgrade() {
            let result = outcome.and_then(|id| {
                crate::ModuleHandle::for_world(world, id).ok_or(VmError::ModuleNotFound)
            });
            let waker = slot.borrow_mut().complete(result);
            if let Some(waker) = waker {
                waker.wake();
            }
        }
    }
}

fn emit_sync_events(callbacks: &[SyncOutcomeCallback], events: &[ModuleSyncEvent]) {
    for event in events {
        for cb in callbacks {
            cb(event);
        }
    }
}

#[inline(never)]
fn sync_all_managed_tokens(world: &mut World) {
    let has_work = world
        .resource::<RefCell<ModuleSyncState>>()
        .and_then(|cell| cell.try_borrow().ok())
        .is_some_and(|sync| {
            !sync.managed.is_empty()
                || !sync.pending_mounts.is_empty()
                || !sync.loader_errors.borrow().is_empty()
        });
    if !has_work {
        return;
    }
    // 1. Drain any fallible loader errors and snapshot callbacks WITHOUT holding
    //    any RefCell borrow while invoking user `on_sync` callbacks.
    let (error_events, callbacks): (Vec<ModuleSyncEvent>, Vec<SyncOutcomeCallback>) = {
        let Some(sync_cell) = world.resource::<RefCell<ModuleSyncState>>() else {
            return;
        };
        let Ok(sync) = sync_cell.try_borrow() else {
            return;
        };
        let pending_errors = core::mem::take(&mut *sync.loader_errors.borrow_mut());
        let pending_errors_present = !pending_errors.is_empty();
        let events = pending_errors
            .into_iter()
            .map(|(token, msg, elapsed_us)| {
                let module_id = sync.module_id_for_token(&token);
                ModuleSyncEvent {
                    is_reload: module_id.is_some(),
                    module_id,
                    token,
                    mirx_len: 0,
                    elapsed_us,
                    error: Some(msg),
                }
            })
            .collect();
        let callbacks = if pending_errors_present {
            sync.on_sync.clone()
        } else {
            Vec::new()
        };
        (events, callbacks)
    };
    if !error_events.is_empty() {
        emit_sync_events(&callbacks, &error_events);
    }

    // Read each watched entry before calling resolve, which can invoke a loader.
    // Managed entries are append-only, so their indices stay stable.
    let (changes, max_source_bytes) = {
        let Some(sync_cell) = world.resource::<RefCell<ModuleSyncState>>() else {
            return;
        };
        let Some(manager) = world.resource::<ResourceManager<Module>>() else {
            return;
        };
        let Ok(mut sync) = sync_cell.try_borrow_mut() else {
            return;
        };
        sync.pending_mounts
            .retain(|p| world.is_alive(p.parent) && world.is_alive(p.placeholder));
        let count = sync.managed.len();
        let max_source_bytes = sync.max_source_bytes;
        drop(sync);

        let mut changes = Vec::new();
        for index in 0..count {
            let (token, prev_handle, module_id) = {
                let sync = sync_cell.borrow();
                let entry = &sync.managed[index];
                (
                    Rc::clone(&entry.token),
                    entry.last_handle.clone(),
                    entry.module_id,
                )
            };
            let current = manager.resolve(&token);
            if !current.is_empty()
                && !prev_handle
                    .as_ref()
                    .is_some_and(|prev| core::ptr::eq(&**prev, &*current))
            {
                changes.push((token, current, module_id));
            }
        }
        (changes, max_source_bytes)
    };

    for (token, handle, existing_id) in changes {
        let start_ns = clock_now_ns();
        let mirx_len = handle.raw_bytes().len();
        let is_reload = existing_id.is_some();
        let outcome: Result<ModuleId, VmError> = match existing_id {
            _ if mirx_len > max_source_bytes => Err(VmError::ResourceLimitExceeded),
            None => VmRuntime::instantiate_installed(world, &handle, Some(&token)),
            Some(mod_id) => {
                VmRuntime::reload_module_with_namespace(world, mod_id, &handle, Some(&token))
                    .map(|()| mod_id)
            }
        };
        let elapsed_us = elapsed_us_since(start_ns);

        let mut ready_pending: Vec<PendingMount> = Vec::new();
        let (event, cbs) = {
            let Some(sync_cell) = world.resource::<RefCell<ModuleSyncState>>() else {
                continue;
            };
            let Ok(mut sync) = sync_cell.try_borrow_mut() else {
                continue;
            };
            if let Some(entry) = sync.managed.iter_mut().find(|m| m.token == token) {
                match &outcome {
                    Ok(id) => {
                        entry.last_handle = Some(handle);
                        entry.module_id = Some(*id);
                    }
                    Err(_) => {
                        entry.last_handle = Some(handle);
                    }
                }
            }
            let event = match &outcome {
                Ok(mod_id) => {
                    let mut i = 0;
                    while i < sync.pending_mounts.len() {
                        if sync.pending_mounts[i].token == token.as_ref() {
                            ready_pending.push(sync.pending_mounts.remove(i));
                        } else {
                            i += 1;
                        }
                    }
                    ModuleSyncEvent {
                        token: String::from(token.as_ref()),
                        module_id: Some(*mod_id),
                        is_reload,
                        mirx_len,
                        elapsed_us,
                        error: None,
                    }
                }
                Err(err) => ModuleSyncEvent {
                    token: String::from(token.as_ref()),
                    module_id: existing_id,
                    is_reload,
                    mirx_len,
                    elapsed_us,
                    error: Some(format!("reload failed: {err}")),
                },
            };
            (event, sync.on_sync.clone())
        };
        emit_sync_events(&cbs, &[event]);

        if let Ok(mod_id) = outcome {
            for pending in ready_pending {
                if !world.is_alive(pending.parent) || !world.is_alive(pending.placeholder) {
                    continue;
                }
                let args = &pending.args[..usize::from(pending.arg_len)];
                let mount_res = VmRuntime::mount_module_at(
                    world,
                    pending.parent,
                    mod_id,
                    &pending.entry,
                    args,
                    Some(pending.placeholder),
                );
                if let Err(err) = mount_res {
                    let label = format!("{}::{}", pending.token, pending.entry);
                    let err_frame =
                        spawn_error_frame(world, pending.parent, &label, &err.to_string());
                    if world.is_alive(pending.placeholder) {
                        let position =
                            mirui::__macro_support::written_position(world, pending.placeholder);
                        mirui::__macro_support::set_written_position(world, err_frame, position);
                    }
                    // Position the failure frame right where the placeholder stood.
                    if let Some(children) = world.get_mut::<mirui::ui::Children>(pending.parent)
                        && let Some(ph_pos) =
                            children.0.iter().position(|e| *e == pending.placeholder)
                        && let Some(err_pos) = children.0.iter().position(|e| *e == err_frame)
                        && err_pos > ph_pos
                    {
                        children.0.remove(err_pos);
                        children.0.insert(ph_pos, err_frame);
                    }
                }
                if world.is_alive(pending.placeholder) {
                    despawn_subtree(world, pending.placeholder);
                }
            }
        }
    }
    finish_pending_modules(world, &error_events);
}

/// Target descriptor for declarative [`mount`] and [`try_mount`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ComposeTarget {
    /// Mount from a specific loaded module instance (multi-instance safe).
    Instance(ModuleId, Cow<'static, str>),
    /// Mount by optional module namespace (`"ns::entry"`) or unique bare entry (`"entry"`).
    Named {
        namespace: Option<Cow<'static, str>>,
        entry: Cow<'static, str>,
    },
}

impl ComposeTarget {
    pub fn instance(module_id: ModuleId, entry: impl Into<Cow<'static, str>>) -> Self {
        Self::Instance(module_id, entry.into())
    }

    pub fn named(
        namespace: impl Into<Cow<'static, str>>,
        entry: impl Into<Cow<'static, str>>,
    ) -> Self {
        Self::Named {
            namespace: Some(namespace.into()),
            entry: entry.into(),
        }
    }

    fn display_label(&self) -> String {
        match self {
            Self::Instance(id, entry) => format!("mod#{}::{entry}", id.0),
            Self::Named {
                namespace: Some(ns),
                entry,
            } => format!("{ns}::{entry}"),
            Self::Named {
                namespace: None,
                entry,
            } => String::from(entry.as_ref()),
        }
    }
}

impl From<ModuleId> for ComposeTarget {
    fn from(module: ModuleId) -> Self {
        Self::Instance(module, Cow::Borrowed("setup"))
    }
}

impl From<(ModuleId, &'static str)> for ComposeTarget {
    fn from((module_id, entry): (ModuleId, &'static str)) -> Self {
        Self::Instance(module_id, Cow::Borrowed(entry))
    }
}

impl From<(ModuleId, String)> for ComposeTarget {
    fn from((module_id, entry): (ModuleId, String)) -> Self {
        Self::Instance(module_id, Cow::Owned(entry))
    }
}

impl From<&'static str> for ComposeTarget {
    fn from(spec: &'static str) -> Self {
        if let Some((ns, entry)) = spec.split_once("::") {
            Self::Named {
                namespace: Some(Cow::Borrowed(ns)),
                entry: Cow::Borrowed(entry),
            }
        } else {
            Self::Named {
                namespace: None,
                entry: Cow::Borrowed(spec),
            }
        }
    }
}

impl From<String> for ComposeTarget {
    fn from(spec: String) -> Self {
        if let Some((ns, entry)) = spec.split_once("::") {
            Self::Named {
                namespace: Some(Cow::Owned(String::from(ns))),
                entry: Cow::Owned(String::from(entry)),
            }
        } else {
            Self::Named {
                namespace: None,
                entry: Cow::Owned(spec),
            }
        }
    }
}

/// Zero-heap-allocation argument specification for [`mount`] and [`try_mount`] —
/// stores up to 8 inline `Val` arguments on the stack.
#[derive(Clone, Debug)]
pub struct MountSpec {
    pub target: ComposeTarget,
    args: [Val; 8],
    arg_len: u8,
}

impl MountSpec {
    pub(crate) fn into_parts(self) -> (ComposeTarget, [Val; 8], u8) {
        (self.target, self.args, self.arg_len)
    }
    fn from_slice(target: ComposeTarget, slice: &[Val]) -> Self {
        let mut args = [Val::UNIT; 8];
        let len = slice.len().min(8);
        args[..len].copy_from_slice(&slice[..len]);
        Self {
            target,
            args,
            arg_len: len as u8,
        }
    }

    pub fn args(&self) -> &[Val] {
        &self.args[..usize::from(self.arg_len)]
    }
}

impl From<ComposeTarget> for MountSpec {
    fn from(target: ComposeTarget) -> Self {
        Self {
            target,
            args: [Val::UNIT; 8],
            arg_len: 0,
        }
    }
}

impl From<&'static str> for MountSpec {
    fn from(spec: &'static str) -> Self {
        Self::from(ComposeTarget::from(spec))
    }
}

impl From<String> for MountSpec {
    fn from(spec: String) -> Self {
        Self::from(ComposeTarget::from(spec))
    }
}

impl From<(ModuleId, &'static str)> for MountSpec {
    fn from(pair: (ModuleId, &'static str)) -> Self {
        Self::from(ComposeTarget::from(pair))
    }
}

impl From<(ModuleId, String)> for MountSpec {
    fn from(pair: (ModuleId, String)) -> Self {
        Self::from(ComposeTarget::from(pair))
    }
}

impl<T: Into<ComposeTarget>, A: IntoVal> From<(T, A)> for MountSpec {
    fn from((target, a): (T, A)) -> Self {
        Self::from_slice(target.into(), &[a.into_val()])
    }
}

impl<T: Into<ComposeTarget>, A: IntoVal, B: IntoVal> From<(T, A, B)> for MountSpec {
    fn from((target, a, b): (T, A, B)) -> Self {
        Self::from_slice(target.into(), &[a.into_val(), b.into_val()])
    }
}

impl<T: Into<ComposeTarget>, A: IntoVal, B: IntoVal, C: IntoVal> From<(T, A, B, C)> for MountSpec {
    fn from((target, a, b, c): (T, A, B, C)) -> Self {
        Self::from_slice(target.into(), &[a.into_val(), b.into_val(), c.into_val()])
    }
}

impl<T: Into<ComposeTarget>, A: IntoVal, B: IntoVal, C: IntoVal, D: IntoVal> From<(T, A, B, C, D)>
    for MountSpec
{
    fn from((target, a, b, c, d): (T, A, B, C, D)) -> Self {
        Self::from_slice(
            target.into(),
            &[a.into_val(), b.into_val(), c.into_val(), d.into_val()],
        )
    }
}

impl<A: IntoVal> From<(ModuleId, &'static str, A)> for MountSpec {
    fn from((module_id, entry, a): (ModuleId, &'static str, A)) -> Self {
        Self::from_slice(ComposeTarget::from((module_id, entry)), &[a.into_val()])
    }
}

impl<A: IntoVal, B: IntoVal> From<(ModuleId, &'static str, A, B)> for MountSpec {
    fn from((module_id, entry, a, b): (ModuleId, &'static str, A, B)) -> Self {
        Self::from_slice(
            ComposeTarget::from((module_id, entry)),
            &[a.into_val(), b.into_val()],
        )
    }
}

impl<A: IntoVal, B: IntoVal, C: IntoVal> From<(ModuleId, &'static str, A, B, C)> for MountSpec {
    fn from((module_id, entry, a, b, c): (ModuleId, &'static str, A, B, C)) -> Self {
        Self::from_slice(
            ComposeTarget::from((module_id, entry)),
            &[a.into_val(), b.into_val(), c.into_val()],
        )
    }
}

impl<A: IntoVal, B: IntoVal, C: IntoVal, D: IntoVal> From<(ModuleId, &'static str, A, B, C, D)>
    for MountSpec
{
    fn from((module_id, entry, a, b, c, d): (ModuleId, &'static str, A, B, C, D)) -> Self {
        Self::from_slice(
            ComposeTarget::from((module_id, entry)),
            &[a.into_val(), b.into_val(), c.into_val(), d.into_val()],
        )
    }
}

impl<T: Into<ComposeTarget>, const N: usize> From<(T, [Val; N])> for MountSpec {
    fn from((target, args): (T, [Val; N])) -> Self {
        Self::from_slice(target.into(), &args)
    }
}

impl<T: Into<ComposeTarget>> From<(T, &[Val])> for MountSpec {
    fn from((target, args): (T, &[Val])) -> Self {
        Self::from_slice(target.into(), args)
    }
}

impl<const N: usize> From<(ModuleId, &'static str, [Val; N])> for MountSpec {
    fn from((module_id, entry, args): (ModuleId, &'static str, [Val; N])) -> Self {
        Self::from_slice(ComposeTarget::from((module_id, entry)), &args)
    }
}

impl From<(ModuleId, &'static str, &[Val])> for MountSpec {
    fn from((module_id, entry, args): (ModuleId, &'static str, &[Val])) -> Self {
        Self::from_slice(ComposeTarget::from((module_id, entry)), args)
    }
}

/// Declaratively mount a `mirvm` exported `#[compose]` inside `ui! { ... }` or
/// `app.compose(parent, ...)`.
///
/// Never panics: if the module or compose entry is unavailable or fails at runtime,
/// logs a warning and renders a sci-fi rectangular diagnostic failure frame in place.
/// For explicit error handling, use [`try_mount`].
pub fn mount(spec: impl Into<MountSpec>) -> impl FnOnce(&mut UiScope<'_>) -> Entity {
    let spec = spec.into();
    move |scope: &mut UiScope<'_>| {
        let parent = scope.__mirui_parent();
        let world = scope.__mirui_world();
        let label = spec.target.display_label();
        match try_mount_target(world, parent, spec.target, &spec.args, spec.arg_len) {
            Ok(entity) => entity,
            Err(err) => spawn_error_frame(world, parent, &label, &err.to_string()),
        }
    }
}

/// Fallible counterpart to [`mount`] returning `Result<Entity, VmError>` inside a
/// `UiScope` closure without spawning a fallback error box.
pub fn try_mount(
    spec: impl Into<MountSpec>,
) -> impl FnOnce(&mut UiScope<'_>) -> Result<Entity, VmError> {
    let spec = spec.into();
    move |scope: &mut UiScope<'_>| {
        let parent = scope.__mirui_parent();
        let world = scope.__mirui_world();
        try_mount_target(world, parent, spec.target, &spec.args, spec.arg_len)
    }
}

/// Spawn a sci-fi rectangular diagnostic failure frame when [`mount`] cannot
/// resolve or execute a dynamic module, preventing panics inside `ui!`.
pub(crate) fn spawn_error_frame(
    world: &mut World,
    parent: Entity,
    target: &str,
    reason: &str,
) -> Entity {
    mirui::warn!(
        target: "mirvm::mount",
        "mirvm::mount({target}) failed: {reason}"
    );
    let frame = spawn_widget_entity(world, parent, DefaultStyle::Column, |w, e| {
        if let Some(style) = w.get_mut::<Style>(e) {
            style.bg_color = Some(ThemedColor::Raw(Color::rgba(28, 12, 18, 245)));
            style.border_color = Some(ThemedColor::Raw(Color::rgb(235, 76, 94)));
            style.border_width = Fixed::from_int(2);
            style.border_radius = Fixed::from_int(6);
            style.layout.padding = Padding::hv_px(12, 8);
            style.layout.row_gap = Dimension::px(4);
            style.layout.column_gap = Dimension::px(4);
            style.layout.min_width = Dimension::px(140);
            style.layout.min_height = Dimension::px(42);
        }
    });
    // Header line: high-contrast fault tag (readable over dark crimson on both light & dark themes)
    spawn_widget_entity(world, frame, DefaultStyle::Plain, |w, e| {
        w.insert(e, Text::new(String::from("[MRVM // MOUNT FAULT]")));
        if let Some(style) = w.get_mut::<Style>(e) {
            style.text_color = Some(ThemedColor::Raw(Color::rgb(255, 114, 128)));
            style.font_size = FontSize::pixels(11);
        }
    });
    // Target + error detail line: explicit high-contrast light ink so light theme OnSurface never turns dark-on-dark
    spawn_widget_entity(world, frame, DefaultStyle::Plain, |w, e| {
        w.insert(e, Text::new(format!("{target} :: {reason}")));
        if let Some(style) = w.get_mut::<Style>(e) {
            style.text_color = Some(ThemedColor::Raw(Color::rgb(245, 232, 236)));
            style.font_size = FontSize::pixels(10);
        }
    });
    frame
}

fn spawn_async_placeholder(world: &mut World, parent: Entity) -> Entity {
    spawn_widget_entity(world, parent, DefaultStyle::Column, |w, e| {
        if let Some(style) = w.get_mut::<Style>(e) {
            style.layout.width = Dimension::ZERO;
            style.layout.height = Dimension::ZERO;
        }
    })
}

fn try_mount_target(
    world: &mut World,
    parent: Entity,
    target: ComposeTarget,
    args: &[Val; 8],
    arg_len: u8,
) -> Result<Entity, VmError> {
    let args_slice = &args[..usize::from(arg_len)];
    match target {
        ComposeTarget::Instance(module_id, entry) => {
            let (_mount_id, root) = VmRuntime::mount_module_returning_root(
                world, parent, module_id, &entry, args_slice, None,
            )?;
            Ok(root)
        }
        ComposeTarget::Named { namespace, entry } => {
            // 1. Check already-instantiated modules in `ModuleRegistry`.
            if let Some(module_id) =
                VmRuntime::resolve_compose_module(world, namespace.as_deref(), &entry)?
            {
                let (_mount_id, root) = VmRuntime::mount_module_returning_root(
                    world, parent, module_id, &entry, args_slice, None,
                )?;
                return Ok(root);
            }

            // 2. If a namespace token was given and `ModuleResourcesPlugin` is active,
            //    trigger resolution via `ResourceManager<Module>` (sync or async).
            if let Some(ns) = namespace.as_deref()
                && world.resource::<ResourceManager<Module>>().is_some()
            {
                if let Some(module_id) = sync_token_now(world, ns) {
                    let (_mount_id, root) = VmRuntime::mount_module_returning_root(
                        world, parent, module_id, &entry, args_slice, None,
                    )?;
                    return Ok(root);
                }
                // Still pending async load: spawn a dedicated placeholder entity so
                // multiple deferred mounts preserve exact sibling order and never
                // return `parent`.
                let placeholder = spawn_async_placeholder(world, parent);
                if let Some(sync_cell) = world.resource::<RefCell<ModuleSyncState>>()
                    && let Ok(mut sync) = sync_cell.try_borrow_mut()
                {
                    sync.pending_mounts.push(PendingMount {
                        parent,
                        placeholder,
                        token: String::from(ns),
                        entry: String::from(entry.as_ref()),
                        args: *args,
                        arg_len,
                    });
                    return Ok(placeholder);
                }
                despawn_subtree(world, placeholder);
            }

            Err(VmError::ModuleNotFound)
        }
    }
}

#[cfg(all(test, feature = "std", not(target_arch = "wasm32")))]
#[path = "../tests/unit/resources.rs"]
mod tests;
