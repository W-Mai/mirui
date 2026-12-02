//! First-class [`MirxModule`] resource value, [`ModuleResourcesPlugin`], and
//! single-entry declarative [`mount`] aligned with mirui's `.mirx` resource model.
//!
//! Mirrors `Texture::from_mirx` + `ImageResourcesPlugin` + `ResourceManager`:
//! - **Direct / Typed path**: [`MirxModule::from_mirx`] / [`MirxModule::from_mirx_owned`]
//!   and [`MirxModule::probe_mirx`] validate `ChunkType::MODULE` without assuming the
//!   module contains UI (`#[compose]`), supporting pure `#[model]` / `#[timer]` modules.
//! - **Managed Dynamic path**: [`ModuleResourcesPlugin`] installs
//!   `ResourceManager<MirxModule>` with `ProbeLoader` support, named byte-provider
//!   bindings via `ResourcePlugin`, optional desktop file-watch triggers (`watch_file`),
//!   bounded value/probe caches, and automatic hot-reload synchronization whenever
//!   `manager.reload(token)` publishes a new module revision (keeping the old live
//!   module and UI intact on compile or verification failure).
//! - **Declarative UI Mounting**: [`mount`] returns a standard
//!   `impl FnOnce(&mut UiScope<'_>) -> Entity` closure usable directly in `ui! { ... }`
//!   and `app.compose(...)`, accepting `"ns::entry"`, unique `"entry"`, `(module_id, "entry")`,
//!   or any of those paired with arguments (`("ns::entry", [Val::i32(42)])`).

use alloc::borrow::Cow;
use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::task::Poll;

use mirui::__macro_support::ScopeWorldAccess as _;
use mirui::app::plugin::Plugin;
use mirui::app::plugins::ResourcePlugin;
use mirui::app::{App, RendererFactory};
use mirui::core::cache::{Handle, HasSize, MaxSize};
use mirui::core::reactive::Signal;
use mirui::core::resource::{
    FormatMatch, HasProbe, LoadContext, LoadError, LoadInput, Loader, ProbeLoader, ResourceManager,
    SourceBinding,
};
use mirui::ecs::{Entity, World};
use mirui::surface::Surface;
use mirui::ui::UiScope;

use crate::error::VmError;
use crate::format::{CapabilityMask, ExportKind, ModuleView, VerifyLimits, verify_module};
use crate::runtime::{ModuleId, VmRuntime};
use crate::val::{IntoVal, Val};

const DEFAULT_VALUES_BUDGET: MaxSize = MaxSize::Bytes(256 * 1024);
const DEFAULT_PROBES_BUDGET: MaxSize = MaxSize::Count(256);
const DEFAULT_MAX_SOURCE_BYTES: usize = 512 * 1024;
const MIRX_MAGIC: [u8; 4] = *b"MIRX";

/// Backing byte storage for a validated [`MirxModule`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MirxModuleBytes {
    Static(&'static [u8]),
    Owned(Rc<[u8]>),
}

impl MirxModuleBytes {
    pub fn as_slice(&self) -> &[u8] {
        match self {
            Self::Static(b) => b,
            Self::Owned(rc) => rc,
        }
    }

    pub fn to_rc(&self) -> Rc<[u8]> {
        match self {
            Self::Static(b) => Rc::from(*b),
            Self::Owned(rc) => Rc::clone(rc),
        }
    }
}

impl From<&'static [u8]> for MirxModuleBytes {
    fn from(bytes: &'static [u8]) -> Self {
        Self::Static(bytes)
    }
}

impl From<Vec<u8>> for MirxModuleBytes {
    fn from(bytes: Vec<u8>) -> Self {
        Self::Owned(Rc::from(bytes))
    }
}

impl From<Rc<[u8]>> for MirxModuleBytes {
    fn from(bytes: Rc<[u8]>) -> Self {
        Self::Owned(bytes)
    }
}

/// Lightweight metadata probed from a `.mirx` `ChunkType::MODULE` payload
/// without instantiating any runtime state or assuming UI exports.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModuleMeta {
    pub module_name: Option<String>,
    pub abi_fingerprint: u64,
    pub capabilities: CapabilityMask,
    pub composes: Vec<String>,
    pub models: Vec<String>,
    pub timer_count: u16,
    pub bundle_asset_count: u16,
}

impl ModuleMeta {
    pub const fn empty() -> Self {
        Self {
            module_name: None,
            abi_fingerprint: 0,
            capabilities: CapabilityMask::NONE,
            composes: Vec::new(),
            models: Vec::new(),
            timer_count: 0,
            bundle_asset_count: 0,
        }
    }

    pub fn from_view(view: ModuleView<'_>) -> Self {
        let mut composes = Vec::new();
        let mut timer_count = 0u16;
        for i in 0..view.export_count() {
            if let Some(exp) = view.get_export(i) {
                match exp.kind {
                    ExportKind::Compose => {
                        if let Some(name) = view.get_str(exp.name_str_idx) {
                            composes.push(String::from(name));
                        }
                    }
                    ExportKind::Timer => {
                        timer_count = timer_count.saturating_add(1);
                    }
                    ExportKind::Model => {}
                }
            }
        }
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
            models,
            timer_count,
            bundle_asset_count: view.bundle_asset_count(),
        }
    }

    /// Returns `true` if the module exports at least one `#[compose]` entry.
    pub fn has_ui(&self) -> bool {
        !self.composes.is_empty()
    }

    pub fn has_compose(&self, name: &str) -> bool {
        self.composes.iter().any(|c| c == name)
    }

    pub fn has_model(&self, name: &str) -> bool {
        self.models.iter().any(|m| m == name)
    }
}

impl HasSize for ModuleMeta {
    fn cache_size(&self) -> usize {
        1
    }
}

/// Validated `mirvm` module resource value, aligned with `Texture::from_mirx`
/// and `MirxFontProvider::from_mirx`.
///
/// May hold a `.mirx` container (with optional co-packaged `FONT`/`IMAGE`/`VECTOR`/`META`
/// assets) or a standalone `MRVM` payload, and does not assume the module contains UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MirxModule {
    bytes: MirxModuleBytes,
    mrvm_offset: usize,
    mrvm_len: usize,
    is_container: bool,
}

impl MirxModule {
    /// Empty sentinel value used as the fallback entry in `ResourceManager<MirxModule>`.
    pub const fn empty() -> Self {
        Self {
            bytes: MirxModuleBytes::Static(&[]),
            mrvm_offset: 0,
            mrvm_len: 0,
            is_container: false,
        }
    }

    /// Validate a static `.mirx` container zero-copy using default [`VerifyLimits`].
    pub fn from_mirx(bytes: &'static [u8]) -> Result<Self, VmError> {
        Self::from_mirx_with(bytes, &VerifyLimits::default())
    }

    /// Validate a static `.mirx` container zero-copy using explicit [`VerifyLimits`].
    pub fn from_mirx_with(bytes: &'static [u8], limits: &VerifyLimits) -> Result<Self, VmError> {
        let (off, len) = locate_mrvm_in_mirx(bytes)?;
        let _ = verify_module(&bytes[off..off + len], limits)?;
        Ok(Self {
            bytes: MirxModuleBytes::Static(bytes),
            mrvm_offset: off,
            mrvm_len: len,
            is_container: true,
        })
    }

    /// Validate an owned `.mirx` container (`Rc<[u8]>`) using explicit [`VerifyLimits`].
    pub fn from_mirx_owned(bytes: Rc<[u8]>, limits: &VerifyLimits) -> Result<Self, VmError> {
        let (off, len) = locate_mrvm_in_mirx(&bytes)?;
        let _ = verify_module(&bytes[off..off + len], limits)?;
        Ok(Self {
            bytes: MirxModuleBytes::Owned(bytes),
            mrvm_offset: off,
            mrvm_len: len,
            is_container: true,
        })
    }

    /// Validate from either static or owned `.mirx` bytes.
    pub fn from_mirx_bytes(
        bytes: impl Into<MirxModuleBytes>,
        limits: &VerifyLimits,
    ) -> Result<Self, VmError> {
        match bytes.into() {
            MirxModuleBytes::Static(b) => Self::from_mirx_with(b, limits),
            MirxModuleBytes::Owned(rc) => Self::from_mirx_owned(rc, limits),
        }
    }

    /// Validate a standalone `MRVM` payload (without a `.mirx` container wrapper).
    pub fn from_mrvm_owned(mrvm_bytes: Rc<[u8]>, limits: &VerifyLimits) -> Result<Self, VmError> {
        let _ = verify_module(&mrvm_bytes, limits)?;
        let len = mrvm_bytes.len();
        Ok(Self {
            bytes: MirxModuleBytes::Owned(mrvm_bytes),
            mrvm_offset: 0,
            mrvm_len: len,
            is_container: false,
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
        self.mrvm_len == 0
    }

    pub const fn is_container(&self) -> bool {
        self.is_container
    }

    pub fn raw_bytes(&self) -> &[u8] {
        self.bytes.as_slice()
    }

    pub fn mrvm_slice(&self) -> &[u8] {
        if self.mrvm_len == 0 {
            &[]
        } else {
            &self.bytes.as_slice()[self.mrvm_offset..self.mrvm_offset + self.mrvm_len]
        }
    }

    pub fn mrvm_rc(&self) -> Rc<[u8]> {
        if !self.is_container && self.mrvm_offset == 0 {
            self.bytes.to_rc()
        } else {
            Rc::from(self.mrvm_slice())
        }
    }

    pub fn mirx_container_rc(&self) -> Option<Rc<[u8]>> {
        if self.is_container {
            Some(self.bytes.to_rc())
        } else {
            None
        }
    }

    pub fn view(&self) -> Option<ModuleView<'_>> {
        if self.is_empty() {
            None
        } else {
            Some(crate::format::verify_module_unchecked_slice(
                self.mrvm_slice(),
            ))
        }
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

impl HasSize for MirxModule {
    fn cache_size(&self) -> usize {
        self.raw_bytes().len().max(1)
    }
}

impl HasProbe for MirxModule {
    type Meta = ModuleMeta;

    fn extract_meta(&self) -> ModuleMeta {
        self.meta()
    }
}

fn locate_mrvm_in_mirx(mirx_bytes: &[u8]) -> Result<(usize, usize), VmError> {
    let reader = mirx::Reader::open(mirx_bytes).map_err(|_| VmError::Container)?;
    for chunk in reader.chunks() {
        if chunk.chunk_type() == mirx::ChunkType::MODULE
            && let Some(module) = chunk.module().map_err(|_| VmError::Container)?
        {
            let slice = module.bytes();
            let base = mirx_bytes.as_ptr() as usize;
            let ptr = slice.as_ptr() as usize;
            let off = ptr.checked_sub(base).ok_or(VmError::Container)?;
            if off + slice.len() > mirx_bytes.len() {
                return Err(VmError::Container);
            }
            return Ok((off, slice.len()));
        }
    }
    Err(VmError::MissingModuleChunk)
}

/// Token-driven `.mirx` module loader mirroring `mirui::render::texture::MirxLoader`.
///
/// Accepts closures returning static `&'static [u8]`, owned `Vec<u8>`, or `Rc<[u8]>`
/// (supporting both `include_bytes!` and runtime `mircc` compilation).
pub struct MirxModuleLoader<F> {
    fetch: F,
    limits: VerifyLimits,
}

impl<F, B> MirxModuleLoader<F>
where
    F: Fn(&str) -> Option<B> + 'static,
    B: Into<MirxModuleBytes>,
{
    pub fn new(fetch: F) -> Self {
        Self {
            fetch,
            limits: VerifyLimits::default(),
        }
    }

    pub const fn with_limits(mut self, limits: VerifyLimits) -> Self {
        self.limits = limits;
        self
    }
}

impl<F, B> Loader<MirxModule> for MirxModuleLoader<F>
where
    F: Fn(&str) -> Option<B> + 'static,
    B: Into<MirxModuleBytes>,
{
    type State = ();

    fn recognize(&self, input: LoadInput<'_>) -> FormatMatch {
        match input {
            LoadInput::Token(_) => FormatMatch::Match,
            LoadInput::Bytes { .. } => FormatMatch::NoMatch,
        }
    }

    fn poll_load(
        &self,
        _: &mut (),
        cx: &mut LoadContext<'_>,
    ) -> Poll<Result<MirxModule, LoadError>> {
        let Some(bytes) = (self.fetch)(cx.token()) else {
            return Poll::Ready(Err(LoadError::NotMine));
        };
        let res = MirxModule::from_mirx_bytes(bytes, &self.limits)
            .map_err(|_| LoadError::Failed("invalid mirx module"));
        Poll::Ready(res)
    }
}

impl<F, B> ProbeLoader<MirxModule> for MirxModuleLoader<F>
where
    F: Fn(&str) -> Option<B> + 'static,
    B: Into<MirxModuleBytes>,
{
    fn poll_probe(
        &self,
        _: &mut (),
        cx: &mut LoadContext<'_>,
    ) -> Poll<Result<ModuleMeta, LoadError>> {
        let Some(bytes) = (self.fetch)(cx.token()) else {
            return Poll::Ready(Err(LoadError::NotMine));
        };
        let b: MirxModuleBytes = bytes.into();
        let res = MirxModule::probe_mirx_with(b.as_slice(), &self.limits)
            .map_err(|_| LoadError::Failed("invalid mirx module"));
        Poll::Ready(res)
    }
}

/// Fallible token loader used by [`ModuleResourcesPlugin::with_fallible_loader`]
/// so runtime compilers (like `mircc`) can report rich error strings to `on_sync`
/// while `ResourceManager<MirxModule>` preserves the previous cached value.
struct FallibleMirxModuleLoader<F> {
    fetch: F,
    limits: VerifyLimits,
    errors: Rc<RefCell<Vec<(String, String, u64)>>>,
}

impl<F, B> Loader<MirxModule> for FallibleMirxModuleLoader<F>
where
    F: Fn(&str) -> Option<Result<B, String>> + 'static,
    B: Into<MirxModuleBytes>,
{
    type State = ();

    fn recognize(&self, input: LoadInput<'_>) -> FormatMatch {
        match input {
            LoadInput::Token(_) => FormatMatch::Match,
            LoadInput::Bytes { .. } => FormatMatch::NoMatch,
        }
    }

    fn poll_load(
        &self,
        _: &mut (),
        cx: &mut LoadContext<'_>,
    ) -> Poll<Result<MirxModule, LoadError>> {
        #[cfg(feature = "std")]
        let t0 = std::time::Instant::now();
        let Some(outcome) = (self.fetch)(cx.token()) else {
            return Poll::Ready(Err(LoadError::NotMine));
        };
        #[cfg(feature = "std")]
        let elapsed_us = t0.elapsed().as_micros() as u64;
        #[cfg(not(feature = "std"))]
        let elapsed_us = 0u64;
        match outcome {
            Ok(bytes) => match MirxModule::from_mirx_bytes(bytes, &self.limits) {
                Ok(module) => Poll::Ready(Ok(module)),
                Err(err) => {
                    self.errors.borrow_mut().push((
                        String::from(cx.token()),
                        alloc::format!("verify failed: {err:?}"),
                        elapsed_us,
                    ));
                    Poll::Ready(Err(LoadError::Failed("invalid mirx module")))
                }
            },
            Err(msg) => {
                self.errors
                    .borrow_mut()
                    .push((String::from(cx.token()), msg, elapsed_us));
                Poll::Ready(Err(LoadError::Failed("module compile failed")))
            }
        }
    }
}

impl<F, B> ProbeLoader<MirxModule> for FallibleMirxModuleLoader<F>
where
    F: Fn(&str) -> Option<Result<B, String>> + 'static,
    B: Into<MirxModuleBytes>,
{
    fn poll_probe(
        &self,
        _: &mut (),
        cx: &mut LoadContext<'_>,
    ) -> Poll<Result<ModuleMeta, LoadError>> {
        let Some(outcome) = (self.fetch)(cx.token()) else {
            return Poll::Ready(Err(LoadError::NotMine));
        };
        match outcome {
            Ok(bytes) => {
                let b: MirxModuleBytes = bytes.into();
                Poll::Ready(
                    MirxModule::probe_mirx_with(b.as_slice(), &self.limits)
                        .map_err(|_| LoadError::Failed("invalid mirx module")),
                )
            }
            Err(_) => Poll::Ready(Err(LoadError::Failed("module compile failed"))),
        }
    }
}

/// Byte-source `.mirx` module decoder bound to `ResourcePlugin` `AssetProvider` sources.
pub struct SourceMirxModuleLoader {
    limits: VerifyLimits,
    max_bytes: usize,
}

impl SourceMirxModuleLoader {
    pub const fn new(limits: VerifyLimits, max_bytes: usize) -> Self {
        Self { limits, max_bytes }
    }
}

#[derive(Default)]
pub struct SourceMirxReadState {
    buf: Vec<u8>,
    ready_len: Option<usize>,
}

impl Loader<MirxModule> for SourceMirxModuleLoader {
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
    ) -> Poll<Result<MirxModule, LoadError>> {
        let len = match state.ready_len {
            Some(l) => l,
            None => {
                let Some(raw_len) = cx.source_info().and_then(|info| info.len) else {
                    return Poll::Ready(Err(LoadError::Failed("missing source length")));
                };
                let Ok(len) = usize::try_from(raw_len) else {
                    return Poll::Ready(Err(LoadError::Failed("module length overflow")));
                };
                if len == 0 || len > self.max_bytes {
                    return Poll::Ready(Err(LoadError::Failed("module exceeds max_bytes budget")));
                }
                state.buf.resize(len, 0);
                state.ready_len = Some(len);
                len
            }
        };
        match cx.poll_read_exact(0, &mut state.buf[..len]) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(e)) => Poll::Ready(Err(e)),
            Poll::Ready(Ok(())) => {
                let bytes = core::mem::take(&mut state.buf);
                state.ready_len = None;
                let res = MirxModule::from_mirx_owned(Rc::from(bytes), &self.limits)
                    .map_err(|_| LoadError::Failed("invalid mirx module"));
                Poll::Ready(res)
            }
        }
    }

    fn reset(&self, state: &mut Self::State) {
        state.buf.clear();
        state.ready_len = None;
    }
}

impl ProbeLoader<MirxModule> for SourceMirxModuleLoader {
    fn poll_probe(
        &self,
        state: &mut Self::State,
        cx: &mut LoadContext<'_>,
    ) -> Poll<Result<ModuleMeta, LoadError>> {
        match self.poll_load(state, cx) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Ok(module)) => Poll::Ready(Ok(module.meta())),
            Poll::Ready(Err(e)) => Poll::Ready(Err(e)),
        }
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
pub type SyncOutcomeCallback = Box<dyn Fn(&ModuleSyncEvent) + 'static>;

struct ManagedToken {
    token: String,
    last_handle: Option<Handle<MirxModule>>,
    module_id: Option<ModuleId>,
    _signal: Rc<Signal<()>>,
}

struct PendingMount {
    parent: Entity,
    token: String,
    entry: String,
    args: Vec<Val>,
    insert_after: Option<Entity>,
}

#[cfg(feature = "std")]
struct WatchedFile {
    token: String,
    path: std::path::PathBuf,
    last_mtime: Option<std::time::SystemTime>,
    last_len: Option<u64>,
}

/// Per-`World` synchronization bridge connecting `ResourceManager<MirxModule>`
/// to [`VmRuntime`].
pub(crate) struct ModuleSyncState {
    managed: Vec<ManagedToken>,
    pending_mounts: Vec<PendingMount>,
    on_sync: Vec<SyncOutcomeCallback>,
    loader_errors: Rc<RefCell<Vec<(String, String, u64)>>>,
    #[cfg(feature = "std")]
    watched_files: Vec<WatchedFile>,
    #[cfg(feature = "std")]
    poll_interval: std::time::Duration,
    #[cfg(feature = "std")]
    last_file_poll: std::time::Instant,
}

impl ModuleSyncState {
    fn new(loader_errors: Rc<RefCell<Vec<(String, String, u64)>>>) -> Self {
        Self {
            managed: Vec::new(),
            pending_mounts: Vec::new(),
            on_sync: Vec::new(),
            loader_errors,
            #[cfg(feature = "std")]
            watched_files: Vec::new(),
            #[cfg(feature = "std")]
            poll_interval: std::time::Duration::from_millis(120),
            #[cfg(feature = "std")]
            last_file_poll: std::time::Instant::now(),
        }
    }

    fn ensure_watched(&mut self, manager: &ResourceManager<MirxModule>, token: &str) {
        if self.managed.iter().any(|m| m.token == token) {
            return;
        }
        let signal = manager.subscribe(token);
        self.managed.push(ManagedToken {
            token: String::from(token),
            last_handle: None,
            module_id: None,
            _signal: signal,
        });
    }

    pub(crate) fn module_id_for_token(&self, token: &str) -> Option<ModuleId> {
        self.managed
            .iter()
            .find(|m| m.token == token)
            .and_then(|m| m.module_id)
    }
}

type ModuleLoaderConfig = Box<
    dyn FnOnce(&ResourceManager<MirxModule>, Rc<RefCell<Vec<(String, String, u64)>>>) + 'static,
>;
type SeedEntry = (Cow<'static, str>, MirxModuleBytes);

/// Installs `ResourceManager<MirxModule>` + [`VmRuntime`] synchronization,
/// mirroring `mirui::app::plugins::ImageResourcesPlugin`.
///
/// **Inserts**
/// - resource: `ResourceManager<MirxModule>`
/// - resource: `VmRuntime` (if not already present)
/// - system: owner-thread loader polling + `VmRuntime` instantiate/reload sync
/// - hooks: `on_start` binds named byte providers from `ResourcePlugin`
pub struct ModuleResourcesPlugin {
    values_budget: MaxSize,
    probes_budget: MaxSize,
    limits: VerifyLimits,
    max_source_bytes: usize,
    seeds: Vec<SeedEntry>,
    loaders: Vec<ModuleLoaderConfig>,
    sources: Vec<SourceBinding>,
    on_sync: Vec<SyncOutcomeCallback>,
    #[cfg(feature = "std")]
    watched_files: Vec<(String, std::path::PathBuf)>,
}

impl Default for ModuleResourcesPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl ModuleResourcesPlugin {
    pub fn new() -> Self {
        Self {
            values_budget: DEFAULT_VALUES_BUDGET,
            probes_budget: DEFAULT_PROBES_BUDGET,
            limits: VerifyLimits::default(),
            max_source_bytes: DEFAULT_MAX_SOURCE_BYTES,
            seeds: Vec::new(),
            loaders: Vec::new(),
            sources: Vec::new(),
            on_sync: Vec::new(),
            #[cfg(feature = "std")]
            watched_files: Vec::new(),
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
        self.limits = limits;
        self
    }

    pub fn with_max_source_bytes(mut self, bytes: usize) -> Self {
        self.max_source_bytes = bytes;
        self
    }

    /// Register a static `.mirx` module under `token` (zero-copy verified, never reloaded via loader).
    pub fn with_mirx_bytes(
        mut self,
        token: impl Into<Cow<'static, str>>,
        bytes: &'static [u8],
    ) -> Self {
        self.seeds
            .push((token.into(), MirxModuleBytes::Static(bytes)));
        self
    }

    /// Register an owned static `.mirx` module (`Rc<[u8]>` / `Vec<u8>`) under `token`.
    pub fn with_mirx_owned(
        mut self,
        token: impl Into<Cow<'static, str>>,
        bytes: impl Into<MirxModuleBytes>,
    ) -> Self {
        self.seeds.push((token.into(), bytes.into()));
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

    /// Configure custom [`Loader<MirxModule>`] / [`ProbeLoader<MirxModule>`] entries.
    pub fn with_loader<L>(mut self, configure: L) -> Self
    where
        L: FnOnce(&ResourceManager<MirxModule>) + 'static,
    {
        self.loaders
            .push(Box::new(move |manager, _| configure(manager)));
        self
    }

    /// Install a fallible probed loader (ideal for runtime `mircc` compilation) that
    /// surfaces rich compile/verify error messages to [`Self::on_sync`] while
    /// `ResourceManager<MirxModule>` preserves the previous cached module.
    pub fn with_fallible_loader<F, B>(mut self, fetch: F) -> Self
    where
        F: Fn(&str) -> Option<Result<B, String>> + 'static,
        B: Into<MirxModuleBytes>,
    {
        let limits = self.limits;
        self.loaders.push(Box::new(move |manager, errors| {
            manager.add_probed_loader(FallibleMirxModuleLoader {
                fetch,
                limits,
                errors,
            });
        }));
        self
    }

    /// Watch a file on disk and automatically call `ResourceManager<MirxModule>::reload(token)`
    /// whenever its modification timestamp or byte length changes.
    #[cfg(feature = "std")]
    pub fn watch_file(
        mut self,
        token: impl Into<String>,
        path: impl Into<std::path::PathBuf>,
    ) -> Self {
        self.watched_files.push((token.into(), path.into()));
        self
    }

    /// Register a callback notified whenever a managed token instantiates,
    /// hot-reloads, or reports a loader error.
    pub fn on_sync(mut self, callback: impl Fn(&ModuleSyncEvent) + 'static) -> Self {
        self.on_sync.push(Box::new(callback));
        self
    }

    /// Look up the live [`ModuleId`] instantiated for a managed resource `token`,
    /// synchronously resolving and instantiating it if ready in `ResourceManager<MirxModule>`.
    pub fn resolve_module_id(world: &mut World, token: &str) -> Option<ModuleId> {
        sync_token_now(world, token)
    }
}

#[cfg(feature = "std")]
fn file_stamp(path: &std::path::Path) -> (Option<std::time::SystemTime>, Option<u64>) {
    match std::fs::metadata(path) {
        Ok(m) => (m.modified().ok(), Some(m.len())),
        Err(_) => (None, None),
    }
}

impl<B, F> Plugin<B, F> for ModuleResourcesPlugin
where
    B: Surface,
    F: RendererFactory<B>,
{
    fn build(&mut self, app: &mut App<B, F>) {
        VmRuntime::ensure_installed(&mut app.world);
        if let Some(rt) = app.world.resource_mut::<VmRuntime>() {
            rt.limits = self.limits;
        }

        let manager = ResourceManager::<MirxModule>::new(self.values_budget, MirxModule::empty())
            .with_probes(self.probes_budget, ModuleMeta::empty());

        let loader_errors = Rc::new(RefCell::new(Vec::new()));
        let mut seeded_tokens = Vec::new();
        for (token, bytes) in self.seeds.drain(..) {
            let module = MirxModule::from_mirx_bytes(bytes, &self.limits).unwrap_or_else(|err| {
                panic!("ModuleResourcesPlugin: bad mirx for {token:?}: {err:?}")
            });
            let token_owned = token.into_owned();
            manager.add_static(token_owned.clone(), module);
            seeded_tokens.push(token_owned);
        }
        for configure in self.loaders.drain(..) {
            configure(&manager, Rc::clone(&loader_errors));
        }

        let mut sync = ModuleSyncState::new(loader_errors);
        sync.on_sync.append(&mut self.on_sync);
        for token in &seeded_tokens {
            sync.ensure_watched(&manager, token);
        }
        #[cfg(feature = "std")]
        for (token, path) in self.watched_files.drain(..) {
            let (last_mtime, last_len) = file_stamp(&path);
            sync.watched_files.push(WatchedFile {
                token,
                path,
                last_mtime,
                last_len,
            });
        }

        app.world.insert_resource(manager);
        app.world.insert_resource(RefCell::new(sync));

        // Eagerly instantiate pre-seeded static modules so first-frame `ui!` composition
        // sees them immediately before the first `app.step()`.
        for token in &seeded_tokens {
            let _ = sync_token_now(&mut app.world, token);
        }

        app.add_system(ResourcePlugin::manager_system(
            "mirvm::poll_and_sync_modules",
            poll_and_sync_modules_system,
        ));
    }

    fn name(&self) -> &'static str {
        "ModuleResourcesPlugin"
    }

    fn on_start(&mut self, world: &mut World) {
        if !self.sources.is_empty()
            && let Some(manager) = world.resource::<ResourceManager<MirxModule>>()
        {
            manager.add_probed_loader(SourceMirxModuleLoader::new(
                self.limits,
                self.max_source_bytes,
            ));
        }
        ResourcePlugin::bind_manager_sources::<MirxModule>(
            world,
            core::mem::take(&mut self.sources),
        )
        .expect("unknown module byte source");
    }
}

fn poll_and_sync_modules_system(
    world: &mut World,
) -> Result<(), mirui::__macro_support::CommandError> {
    #[cfg(feature = "std")]
    poll_watched_files(world);
    ResourcePlugin::poll_manager::<MirxModule>(world);
    sync_all_managed_tokens(world);
    Ok(())
}

#[cfg(feature = "std")]
fn poll_watched_files(world: &mut World) {
    let changed_tokens: Vec<String> = {
        let Some(sync_cell) = world.resource::<RefCell<ModuleSyncState>>() else {
            return;
        };
        let mut sync = sync_cell.borrow_mut();
        if sync.watched_files.is_empty() || sync.last_file_poll.elapsed() < sync.poll_interval {
            return;
        }
        sync.last_file_poll = std::time::Instant::now();
        let mut changed = Vec::new();
        for watch in &mut sync.watched_files {
            let (mtime, len) = file_stamp(&watch.path);
            if mtime != watch.last_mtime || len != watch.last_len {
                watch.last_mtime = mtime;
                watch.last_len = len;
                changed.push(watch.token.clone());
            }
        }
        changed
    };
    if let Some(manager) = world.resource::<ResourceManager<MirxModule>>() {
        for token in changed_tokens {
            manager.clear_failed(&token);
            let _ = manager.reload(&token);
        }
    }
}

/// Synchronize a single managed token immediately (used for pre-seeded tokens and
/// synchronous `mirvm::mount("token::entry")` resolution).
pub(crate) fn sync_token_now(world: &mut World, token: &str) -> Option<ModuleId> {
    {
        let manager = world.resource::<ResourceManager<MirxModule>>()?;
        let sync_cell = world.resource::<RefCell<ModuleSyncState>>()?;
        sync_cell.borrow_mut().ensure_watched(manager, token);
    }
    sync_all_managed_tokens(world);
    world
        .resource::<RefCell<ModuleSyncState>>()
        .and_then(|s| s.borrow().module_id_for_token(token))
}

fn sync_all_managed_tokens(world: &mut World) {
    // 1. Drain any fallible loader errors recorded during `poll_manager` / `resolve`.
    let pending_errors: Vec<(String, String, u64)> = world
        .resource::<RefCell<ModuleSyncState>>()
        .map(|cell| core::mem::take(&mut *cell.borrow().loader_errors.borrow_mut()))
        .unwrap_or_default();
    if !pending_errors.is_empty()
        && let Some(sync_cell) = world.resource::<RefCell<ModuleSyncState>>()
    {
        let sync = sync_cell.borrow();
        for (token, msg, elapsed_us) in pending_errors {
            let event = ModuleSyncEvent {
                module_id: sync.module_id_for_token(&token),
                token,
                is_reload: true,
                mirx_len: 0,
                elapsed_us,
                error: Some(msg),
            };
            for cb in &sync.on_sync {
                cb(&event);
            }
        }
    }

    // 2. Snapshot watched tokens and check which handles changed without holding
    //    a borrow on `ResourceManager` or `ModuleSyncState` while mutating `World`.
    let changes: Vec<(String, Handle<MirxModule>, Option<ModuleId>)> = {
        let Some(manager) = world.resource::<ResourceManager<MirxModule>>() else {
            return;
        };
        let Some(sync_cell) = world.resource::<RefCell<ModuleSyncState>>() else {
            return;
        };
        let sync = sync_cell.borrow();
        let mut list = Vec::new();
        for item in &sync.managed {
            let current = manager.resolve(&item.token);
            if current.is_empty() {
                continue;
            }
            let unchanged = item.last_handle.as_ref().is_some_and(|prev| {
                core::ptr::eq(&**prev as *const MirxModule, &*current as *const MirxModule)
            });
            if !unchanged {
                list.push((item.token.clone(), current, item.module_id));
            }
        }
        list
    };

    for (token, handle, existing_id) in changes {
        #[cfg(feature = "std")]
        let t0 = std::time::Instant::now();
        let mirx_len = handle.raw_bytes().len();
        let is_reload = existing_id.is_some();
        let outcome: Result<ModuleId, VmError> = match existing_id {
            None => VmRuntime::instantiate_module_with_namespace(world, &handle, Some(&token)),
            Some(mod_id) => {
                VmRuntime::reload_module_with_namespace(world, mod_id, &handle, Some(&token))
                    .map(|()| mod_id)
            }
        };
        #[cfg(feature = "std")]
        let elapsed_us = t0.elapsed().as_micros() as u64;
        #[cfg(not(feature = "std"))]
        let elapsed_us = 0u64;

        let mut ready_pending: Vec<PendingMount> = Vec::new();
        if let Some(sync_cell) = world.resource::<RefCell<ModuleSyncState>>() {
            let mut sync = sync_cell.borrow_mut();
            if let Some(entry) = sync.managed.iter_mut().find(|m| m.token == token) {
                match outcome {
                    Ok(id) => {
                        entry.last_handle = Some(handle);
                        entry.module_id = Some(id);
                    }
                    Err(_) => {
                        entry.last_handle = Some(handle);
                    }
                }
            }
            let event = match outcome {
                Ok(mod_id) => {
                    let mut i = 0;
                    while i < sync.pending_mounts.len() {
                        if sync.pending_mounts[i].token == token {
                            ready_pending.push(sync.pending_mounts.remove(i));
                        } else {
                            i += 1;
                        }
                    }
                    ModuleSyncEvent {
                        token: token.clone(),
                        module_id: Some(mod_id),
                        is_reload,
                        mirx_len,
                        elapsed_us,
                        error: None,
                    }
                }
                Err(err) => ModuleSyncEvent {
                    token: token.clone(),
                    module_id: existing_id,
                    is_reload,
                    mirx_len,
                    elapsed_us,
                    error: Some(alloc::format!("reload failed: {err:?}")),
                },
            };
            for cb in &sync.on_sync {
                cb(&event);
            }
        }

        if let Ok(mod_id) = outcome {
            for pending in ready_pending {
                if !world.is_alive(pending.parent) {
                    continue;
                }
                let next_sibling = world
                    .get::<mirui::ui::Children>(pending.parent)
                    .and_then(|c| match pending.insert_after {
                        None => c.0.first().copied(),
                        Some(prev) => {
                            c.0.iter()
                                .position(|e| *e == prev)
                                .and_then(|idx| c.0.get(idx + 1).copied())
                        }
                    });
                let _ = VmRuntime::mount_module_at(
                    world,
                    pending.parent,
                    mod_id,
                    &pending.entry,
                    &pending.args,
                    next_sibling,
                );
            }
        }
    }
}

/// Target descriptor for declarative [`mount`].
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

/// Unified argument specification for [`mount`] — handles zero-arg and
/// parameterized mounts through one single function name.
#[derive(Clone, Debug)]
pub struct MountSpec {
    pub target: ComposeTarget,
    pub args: Vec<Val>,
}

impl From<ComposeTarget> for MountSpec {
    fn from(target: ComposeTarget) -> Self {
        Self {
            target,
            args: Vec::new(),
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
        Self {
            target: target.into(),
            args: alloc::vec![a.into_val()],
        }
    }
}

impl<T: Into<ComposeTarget>, A: IntoVal, B: IntoVal> From<(T, A, B)> for MountSpec {
    fn from((target, a, b): (T, A, B)) -> Self {
        Self {
            target: target.into(),
            args: alloc::vec![a.into_val(), b.into_val()],
        }
    }
}

impl<T: Into<ComposeTarget>, A: IntoVal, B: IntoVal, C: IntoVal> From<(T, A, B, C)> for MountSpec {
    fn from((target, a, b, c): (T, A, B, C)) -> Self {
        Self {
            target: target.into(),
            args: alloc::vec![a.into_val(), b.into_val(), c.into_val()],
        }
    }
}

impl<T: Into<ComposeTarget>, A: IntoVal, B: IntoVal, C: IntoVal, D: IntoVal> From<(T, A, B, C, D)>
    for MountSpec
{
    fn from((target, a, b, c, d): (T, A, B, C, D)) -> Self {
        Self {
            target: target.into(),
            args: alloc::vec![a.into_val(), b.into_val(), c.into_val(), d.into_val()],
        }
    }
}

impl<A: IntoVal> From<(ModuleId, &'static str, A)> for MountSpec {
    fn from((module_id, entry, a): (ModuleId, &'static str, A)) -> Self {
        Self {
            target: ComposeTarget::from((module_id, entry)),
            args: alloc::vec![a.into_val()],
        }
    }
}

impl<A: IntoVal, B: IntoVal> From<(ModuleId, &'static str, A, B)> for MountSpec {
    fn from((module_id, entry, a, b): (ModuleId, &'static str, A, B)) -> Self {
        Self {
            target: ComposeTarget::from((module_id, entry)),
            args: alloc::vec![a.into_val(), b.into_val()],
        }
    }
}

impl<A: IntoVal, B: IntoVal, C: IntoVal> From<(ModuleId, &'static str, A, B, C)> for MountSpec {
    fn from((module_id, entry, a, b, c): (ModuleId, &'static str, A, B, C)) -> Self {
        Self {
            target: ComposeTarget::from((module_id, entry)),
            args: alloc::vec![a.into_val(), b.into_val(), c.into_val()],
        }
    }
}

impl<A: IntoVal, B: IntoVal, C: IntoVal, D: IntoVal> From<(ModuleId, &'static str, A, B, C, D)>
    for MountSpec
{
    fn from((module_id, entry, a, b, c, d): (ModuleId, &'static str, A, B, C, D)) -> Self {
        Self {
            target: ComposeTarget::from((module_id, entry)),
            args: alloc::vec![a.into_val(), b.into_val(), c.into_val(), d.into_val()],
        }
    }
}

impl<T: Into<ComposeTarget>, const N: usize> From<(T, [Val; N])> for MountSpec {
    fn from((target, args): (T, [Val; N])) -> Self {
        Self {
            target: target.into(),
            args: args.to_vec(),
        }
    }
}

impl<T: Into<ComposeTarget>> From<(T, &[Val])> for MountSpec {
    fn from((target, args): (T, &[Val])) -> Self {
        Self {
            target: target.into(),
            args: args.to_vec(),
        }
    }
}

impl<const N: usize> From<(ModuleId, &'static str, [Val; N])> for MountSpec {
    fn from((module_id, entry, args): (ModuleId, &'static str, [Val; N])) -> Self {
        Self {
            target: ComposeTarget::from((module_id, entry)),
            args: args.to_vec(),
        }
    }
}

impl From<(ModuleId, &'static str, &[Val])> for MountSpec {
    fn from((module_id, entry, args): (ModuleId, &'static str, &[Val])) -> Self {
        Self {
            target: ComposeTarget::from((module_id, entry)),
            args: args.to_vec(),
        }
    }
}

/// Declaratively mount a `mirvm` exported `#[compose]` inside `ui! { ... }` or
/// `app.compose(parent, ...)`.
///
/// One unified entry point accepting native Rust values directly (no manual `Val::*`):
/// - `mount("telemetry_panel::panel")` — exact module namespace / resource token
/// - `mount("panel")` — unique bare lookup (`AmbiguousImport` if 2+ match)
/// - `mount((module_id, "panel"))` — explicit instance handle (multi-instance safe)
/// - `mount(("telemetry_panel::gauge", 42))` — single native Rust argument
/// - `mount(("telemetry_panel::card", 7, Fixed::from_int(180), true))` — multiple heterogeneous args
/// - `mount((module_id, "card", 7, Fixed::from_int(180)))` — instance handle with native args
pub fn mount(spec: impl Into<MountSpec>) -> impl FnOnce(&mut UiScope<'_>) -> Entity {
    let spec = spec.into();
    move |scope: &mut UiScope<'_>| {
        let parent = scope.__mirui_parent();
        let world = scope.__mirui_world();
        mount_target_into_scope(world, parent, spec.target, &spec.args)
    }
}

fn mount_target_into_scope(
    world: &mut World,
    parent: Entity,
    target: ComposeTarget,
    args: &[Val],
) -> Entity {
    match target {
        ComposeTarget::Instance(module_id, entry) => {
            let (_mount_id, root) = VmRuntime::mount_module_returning_root(
                world, parent, module_id, &entry, args, None,
            )
            .unwrap_or_else(|err| panic!("mirvm::mount({module_id:?}, {entry:?}) failed: {err:?}"));
            root
        }
        ComposeTarget::Named { namespace, entry } => {
            // 1. Check already-instantiated modules in `ModuleRegistry`.
            let resolved = VmRuntime::resolve_compose_module(world, namespace.as_deref(), &entry);
            match resolved {
                Ok(Some(module_id)) => {
                    let (_mount_id, root) = VmRuntime::mount_module_returning_root(
                        world, parent, module_id, &entry, args, None,
                    )
                    .unwrap_or_else(|err| {
                        panic!("mirvm::mount({namespace:?}::{entry:?}) failed: {err:?}")
                    });
                    return root;
                }
                Err(err) => {
                    panic!("mirvm::mount({namespace:?}::{entry:?}) failed: {err:?}");
                }
                Ok(None) => {}
            }

            // 2. If a namespace token was given and `ModuleResourcesPlugin` is active,
            //    trigger resolution via `ResourceManager<MirxModule>` (sync or async).
            if let Some(ns) = namespace.as_deref()
                && world.resource::<ResourceManager<MirxModule>>().is_some()
            {
                if let Some(module_id) = sync_token_now(world, ns) {
                    let (_mount_id, root) = VmRuntime::mount_module_returning_root(
                        world, parent, module_id, &entry, args, None,
                    )
                    .unwrap_or_else(|err| panic!("mirvm::mount({ns}::{entry}) failed: {err:?}"));
                    return root;
                }
                // Still pending async load: queue deferred mount so `poll_and_sync_modules`
                // mounts it automatically once the resource loader completes.
                let insert_after = world
                    .get::<mirui::ui::Children>(parent)
                    .and_then(|c| c.0.last().copied());
                if let Some(sync_cell) = world.resource::<RefCell<ModuleSyncState>>() {
                    sync_cell.borrow_mut().pending_mounts.push(PendingMount {
                        parent,
                        token: String::from(ns),
                        entry: String::from(entry.as_ref()),
                        args: args.to_vec(),
                        insert_after,
                    });
                    return parent;
                }
            }

            panic!("mirvm::mount({namespace:?}::{entry:?}) failed: module/export not loaded");
        }
    }
}
