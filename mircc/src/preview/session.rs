//! Dual-`App` Guest preview session: compiles/loads modules or `.mirx` assets
//! into an isolated `App<FramebufSurface>`, manages transactional hot-reload,
//! `.mrapi` auto-stubbing, clock stepping, and zero-dependency PNG snapshots.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use mirui::app::{App, AppConfig};
use mirui::core::cache::MaxSize;
use mirui::core::i18n::{I18n, Locale};
use mirui::core::resource::SharedBytes;
use mirui::ecs::MonoClock;
use mirui::render::font::{Font, FontManager, FontToken};
use mirui::render::texture::{AlignedBytes, ColorFormat, Region, SharedTexturePixels, Texture};
use mirui::surface::{FramebufferAccess, InputEvent};
use mirui::types::PhysicalRect;
use mirui::ui::theme::Theme;
use mirvm::format::{
    CapabilityMask, ExportKind, INIT_MODEL_SLOT, ModuleView, VerifyLimits, verify_module,
};
use mirvm::inspect::{ModelEditOp, ModelEditTarget, ModelNodeSnapshot};
use mirvm::{
    MirvmAppExt, Module, ModuleId, ModulePackage, ModuleResourcesPlugin, MountId, VmError,
    VmRuntime,
};
use mirx::reader::PayloadLimits;

use crate::Compiler;
use crate::pack::{PackOptions, pack_manifest_in_memory};

use super::assets::{
    AssetBackdrop, AssetBuildParams, AssetCanvasControl, AssetCanvasState, AssetEntry,
    AssetPixelSample, AssetZoom, GuestApp, GuestFlushDamage, apply_physical_corner_mask_rgba,
    build_asset_app, export_clean_asset_png, list_mirx_assets, new_guest_surface, select_asset,
};
use super::config::{
    AssetKind, DEFAULT_LOGICAL_HEIGHT, DEFAULT_LOGICAL_WIDTH, PhysicalDisplaySpec,
    PreviewColorFormat, PreviewConfig, PreviewTarget, PreviewTheme,
};
#[cfg(feature = "live")]
use super::device_sync::LiveDeviceBridge;
use super::device_sync::{InspectNode, SyncedDeviceInfo, collect_world_inspect_nodes};
use super::stub::{StubbedExtension, load_stubbed_extension};

/// Default preview UI font embedded ONLY in `mircc`'s `preview` feature (248 KB raw).
pub(super) const UI_GEIST_MIRX: &[u8] = include_bytes!("../../assets/ui_geist.mirx");

/// One selectable entry exposed by a previewed module (`#[preview]` or `#[compose(export)]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewEntry {
    pub name: String,
    pub fn_name: String,
    pub width: u16,
    pub height: u16,
    pub theme: Option<PreviewTheme>,
    pub locale: Option<String>,
    pub install: Option<String>,
    pub physical: PhysicalDisplaySpec,
    pub format: Option<PreviewColorFormat>,
    pub is_preview_attr: bool,
}

/// One rendered offscreen thumbnail tile for the multi-`#[preview]` Matrix panel.
pub struct PreviewMatrixTile {
    pub index: usize,
    pub name: String,
    pub width: u16,
    pub height: u16,
    pub theme_label: &'static str,
    pub texture: Texture<'static>,
}

/// Active view mode inside a [`PreviewSession`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMode {
    Module,
    Asset(usize),
}

struct CompiledPayload {
    mirx_bytes: Vec<u8>,
    watched_paths: Vec<PathBuf>,
    extensions: Vec<PathBuf>,
    assets: Vec<AssetEntry>,
    entries: Vec<PreviewEntry>,
    is_pure_asset: bool,
}

struct BuiltGuest {
    app: GuestApp,
    stubbed_extensions: Vec<String>,
    status_label: String,
    active_module_id: Option<ModuleId>,
    guest_root: Option<mirui::ecs::Entity>,
    active_mount_id: Option<MountId>,
}

struct ReloadErr(String);

impl From<VmError> for ReloadErr {
    fn from(err: VmError) -> Self {
        Self(format!("{err}"))
    }
}

/// Isolated Guest preview engine shared by headless `--snapshot` and desktop window Host.
pub struct PreviewSession {
    config: PreviewConfig,
    target: PreviewTarget,
    guest: GuestApp,
    guest_flushed: GuestFlushDamage,
    active_module_id: Option<ModuleId>,
    guest_root: Option<mirui::ecs::Entity>,
    active_mount_id: Option<MountId>,
    mirx_bytes: Vec<u8>,
    watched_paths: Vec<PathBuf>,
    resolved_extensions: Vec<PathBuf>,
    entries: Vec<PreviewEntry>,
    active_entry: usize,
    assets: Vec<AssetEntry>,
    view_mode: ViewMode,
    width: u16,
    height: u16,
    locked_size: Option<(u16, u16)>,
    physical: PhysicalDisplaySpec,
    mask_corners: bool,
    synced_device: Option<SyncedDeviceInfo>,
    inspect_nodes: Vec<InspectNode>,
    live_frame_rgba: Option<(u16, u16, Vec<u8>)>,
    #[cfg(feature = "live")]
    live_device: Option<LiveDeviceBridge>,
    theme: PreviewTheme,
    locale: Option<String>,
    format: PreviewColorFormat,
    paused: bool,
    stubbed_extensions: Vec<String>,
    last_error: Option<String>,
    status_label: String,
    last_render_us: u32,
    reload_count: u32,
    rgba_scratch: Vec<u8>,
    asset_control: AssetCanvasControl,
    asset_overview: bool,
    embedded_asset_chrome: bool,
    overview_cols: usize,
    #[cfg(feature = "audio")]
    audio: super::audio::DesktopAudioController,
}

impl PreviewSession {
    /// Open and compile/load `config.input` in headless/silent mode (for `--snapshot` and tests).
    pub fn open(config: PreviewConfig) -> Result<Self, String> {
        Self::open_with_options(config, false, true)
    }

    /// Open and compile/load `config.input` with live native desktop audio output enabled.
    pub fn open_interactive(config: PreviewConfig) -> Result<Self, String> {
        Self::open_with_options(config, true, false)
    }

    fn open_with_options(
        config: PreviewConfig,
        enable_desktop_audio: bool,
        embedded_asset_chrome: bool,
    ) -> Result<Self, String> {
        #[cfg(feature = "audio")]
        let audio = if enable_desktop_audio {
            super::audio::DesktopAudioController::open_desktop()
        } else {
            super::audio::DesktopAudioController::silent()
        };
        #[cfg(not(feature = "audio"))]
        let _ = enable_desktop_audio;

        let wants_device = config.device.is_some() || config.bridge.is_some();
        #[cfg(feature = "live")]
        let mut live_device = if wants_device {
            Some(LiveDeviceBridge::connect(
                config.device.as_deref(),
                config.bridge.as_deref(),
                config.device_timeout_ms,
            )?)
        } else {
            None
        };
        #[cfg(not(feature = "live"))]
        if wants_device {
            return Err(
                "this `mircc` build does not include the `live` feature required for `--device`"
                    .to_string(),
            );
        }
        #[cfg(feature = "live")]
        let synced_device = live_device.as_ref().map(|d| d.synced_info().clone());
        #[cfg(not(feature = "live"))]
        let synced_device: Option<SyncedDeviceInfo> = None;

        // Pure live hardware mirror mode (`mircc preview --device [URI]` without `<INPUT>`).
        if config.input.as_os_str().is_empty() {
            let synced = synced_device.clone().ok_or_else(|| {
                "missing preview input path (or pass `--device` to mirror a connected device)"
                    .to_string()
            })?;
            let (width, height) = config.size.unwrap_or(synced.logical_size);
            let physical = PhysicalDisplaySpec {
                scale_q8: config.dpr_q8.unwrap_or(synced.physical.scale_q8),
                screen_radius: config
                    .screen_radius
                    .unwrap_or(synced.physical.screen_radius),
                screen_insets: config
                    .screen_insets
                    .unwrap_or(synced.physical.screen_insets),
                safe_insets: config.safe_insets.or(synced.physical.safe_insets),
            };
            let format = if config.format_override {
                config.format
            } else {
                synced.format
            };
            let theme = config.theme.unwrap_or(PreviewTheme::Dark);
            let guest_flushed: GuestFlushDamage = Rc::new(Cell::new(PhysicalRect::EMPTY));
            let surface = new_guest_surface(
                width,
                height,
                format.color_format(),
                physical,
                Rc::clone(&guest_flushed),
            );
            let fonts = build_preview_font_manager(&config.fonts)?;
            let mut app = App::builder(surface)
                .fonts(fonts)
                .config(AppConfig::default())
                .build();
            app.add_resource(MonoClock::manual(0));
            let _ = app.set_theme(match theme {
                PreviewTheme::Light => Theme::light(),
                PreviewTheme::Dark => Theme::dark(),
            });
            let root = app.spawn_root().id();
            app.request_redraw();
            let _ = app.try_step();

            #[cfg_attr(not(feature = "live"), allow(unused_mut))]
            let mut inspect_nodes = Vec::new();
            #[cfg_attr(not(feature = "live"), allow(unused_mut))]
            let mut live_frame_rgba = None;
            #[cfg(feature = "live")]
            if let Some(dev) = live_device.as_mut() {
                let _ = dev.query_inspect_nodes(&mut inspect_nodes);
                if synced.has_screenshot
                    && let Ok(frame) = dev.query_framebuffer_rgba()
                {
                    live_frame_rgba = Some(frame);
                }
            }
            let status_label = format!("{} (Live)", synced.device_name);
            let target = PreviewTarget::LiveDevice {
                label: synced.device_name.clone(),
            };
            return Ok(Self {
                format,
                mask_corners: config.mask_corners,
                config,
                target,
                guest: app,
                guest_flushed,
                active_module_id: None,
                guest_root: Some(root),
                active_mount_id: None,
                mirx_bytes: Vec::new(),
                watched_paths: Vec::new(),
                resolved_extensions: Vec::new(),
                entries: Vec::new(),
                active_entry: 0,
                assets: Vec::new(),
                view_mode: ViewMode::Module,
                width,
                height,
                locked_size: Some((width, height)),
                physical,
                synced_device: Some(synced),
                inspect_nodes,
                live_frame_rgba,
                #[cfg(feature = "live")]
                live_device,
                theme,
                locale: None,
                paused: false,
                stubbed_extensions: Vec::new(),
                last_error: None,
                status_label,
                last_render_us: 0,
                reload_count: 1,
                rgba_scratch: Vec::new(),
                asset_control: Rc::new(std::cell::RefCell::new(AssetCanvasState::default())),
                asset_overview: false,
                embedded_asset_chrome,
                overview_cols: 4,
                #[cfg(feature = "audio")]
                audio,
            });
        }

        let target = PreviewTarget::detect(&config.input)?;
        let payload = load_payload(&target, &config)?;

        let mut view_mode = if payload.is_pure_asset {
            ViewMode::Asset(0)
        } else {
            ViewMode::Module
        };

        if let Some(req_asset) = config.asset.as_deref() {
            let found = select_asset(&payload.assets, Some(req_asset))?;
            let pos = payload
                .assets
                .iter()
                .position(|a| a.index == found.index)
                .unwrap_or(0);
            view_mode = ViewMode::Asset(pos);
        }

        let active_entry = if matches!(view_mode, ViewMode::Module) {
            resolve_entry_index(&payload.entries, config.entry.as_deref())?
        } else {
            0
        };

        let selected_entry = payload.entries.get(active_entry);
        let locked_size = config
            .size
            .or_else(|| synced_device.as_ref().map(|d| d.logical_size))
            .or_else(|| {
                selected_entry
                    .filter(|e| e.is_preview_attr && e.width > 0 && e.height > 0)
                    .map(|e| (e.width, e.height))
            });
        let default_size = if !embedded_asset_chrome && matches!(view_mode, ViewMode::Asset(_)) {
            (800, 520)
        } else {
            (DEFAULT_LOGICAL_WIDTH, DEFAULT_LOGICAL_HEIGHT)
        };
        let (width, height) = locked_size.unwrap_or(default_size);
        let entry_phys = selected_entry.map(|e| e.physical).unwrap_or_default();
        let dev_phys = synced_device.as_ref().map(|d| d.physical);
        let physical = PhysicalDisplaySpec {
            scale_q8: config
                .dpr_q8
                .or_else(|| dev_phys.map(|p| p.scale_q8).filter(|&v| v > 0))
                .unwrap_or(entry_phys.scale_q8),
            screen_radius: config
                .screen_radius
                .or_else(|| dev_phys.map(|p| p.screen_radius))
                .unwrap_or(entry_phys.screen_radius),
            screen_insets: config
                .screen_insets
                .or_else(|| dev_phys.map(|p| p.screen_insets))
                .unwrap_or(entry_phys.screen_insets),
            safe_insets: config
                .safe_insets
                .or_else(|| dev_phys.and_then(|p| p.safe_insets))
                .or(entry_phys.safe_insets),
        };
        let format = if config.format_override {
            config.format
        } else if let Some(dev) = synced_device.as_ref() {
            dev.format
        } else {
            selected_entry
                .and_then(|e| e.format)
                .unwrap_or(config.format)
        };
        let theme = config
            .theme
            .or_else(|| selected_entry.and_then(|e| e.theme))
            .unwrap_or(PreviewTheme::Dark);
        let locale = config
            .locale
            .clone()
            .or_else(|| selected_entry.and_then(|e| e.locale.clone()));

        let asset_control: AssetCanvasControl =
            Rc::new(std::cell::RefCell::new(AssetCanvasState::default()));
        let overview_cols = (usize::from(width).saturating_sub(24) / 108).clamp(2, 14);
        let guest_flushed: GuestFlushDamage = Rc::new(Cell::new(PhysicalRect::EMPTY));
        let mut built = build_guest(
            &payload.mirx_bytes,
            &payload.extensions,
            &payload.entries,
            &payload.assets,
            view_mode,
            active_entry,
            false,
            embedded_asset_chrome,
            Rc::clone(&asset_control),
            width,
            height,
            format,
            physical,
            theme,
            locale.as_deref(),
            &config.fonts,
            config.strict_extensions,
            Rc::clone(&guest_flushed),
            #[cfg(feature = "audio")]
            &audio,
        )?;
        // Measure one pure Guest render pass (excluding one-time font/module load).
        built.app.request_redraw();
        let render_t0 = std::time::Instant::now();
        let _ = built.app.try_step();
        let initial_render_us = render_t0.elapsed().as_micros().min(u128::from(u32::MAX)) as u32;

        // Release serial port after one-shot spec sync when running a local `<INPUT>` preview
        // so the user can still upload with `mircc live upload` simultaneously.
        #[cfg(feature = "live")]
        let live_device = {
            drop(live_device);
            None
        };

        Ok(Self {
            format,
            mask_corners: config.mask_corners,
            config,
            target,
            guest: built.app,
            guest_flushed,
            active_module_id: built.active_module_id,
            guest_root: built.guest_root,
            active_mount_id: built.active_mount_id,
            mirx_bytes: payload.mirx_bytes,
            watched_paths: payload.watched_paths,
            resolved_extensions: payload.extensions,
            entries: payload.entries,
            active_entry,
            assets: payload.assets,
            view_mode,
            width,
            height,
            locked_size,
            physical,
            synced_device,
            inspect_nodes: Vec::new(),
            live_frame_rgba: None,
            #[cfg(feature = "live")]
            live_device,
            theme,
            locale,
            paused: false,
            stubbed_extensions: built.stubbed_extensions,
            last_error: None,
            status_label: built.status_label,
            last_render_us: initial_render_us,
            reload_count: 1,
            rgba_scratch: Vec::new(),
            asset_control,
            asset_overview: false,
            embedded_asset_chrome,
            overview_cols,
            #[cfg(feature = "audio")]
            audio,
        })
    }

    /// Transactional hot-reload: compiles and renders the new Guest before swapping.
    /// On error, preserves the previous working Guest frame and records `last_error`.
    pub fn reload(&mut self) -> Result<(), String> {
        if self.target.is_live_device() {
            self.refresh_inspect_nodes();
            let _ = self.refresh_live_framebuffer();
            self.reload_count = self.reload_count.saturating_add(1);
            return Ok(());
        }
        let target = match PreviewTarget::detect(&self.config.input) {
            Ok(t) => t,
            Err(err) => {
                self.last_error = Some(err.clone());
                return Err(err);
            }
        };
        let payload = match load_payload(&target, &self.config) {
            Ok(p) => p,
            Err(err) => {
                self.last_error = Some(err.clone());
                return Err(err);
            }
        };

        let next_view_mode = match self.view_mode {
            ViewMode::Module if !payload.is_pure_asset => ViewMode::Module,
            ViewMode::Asset(idx) if !payload.assets.is_empty() => {
                ViewMode::Asset(idx.min(payload.assets.len() - 1))
            }
            _ if payload.is_pure_asset => ViewMode::Asset(0),
            _ => ViewMode::Module,
        };

        let prev_entry_name = self.entries.get(self.active_entry).map(|e| e.name.as_str());
        let next_entry = if matches!(next_view_mode, ViewMode::Module) {
            prev_entry_name
                .and_then(|name| payload.entries.iter().position(|e| e.name == name))
                .or_else(|| {
                    resolve_entry_index(&payload.entries, self.config.entry.as_deref()).ok()
                })
                .unwrap_or(0)
        } else {
            0
        };

        // Fast state-preserving hot-reload path (`VmRuntime::activate_reload`):
        // migrates all live `#[mirui::model]` slots, strings, documents, and collections
        // in place while keeping transactional rollback if the candidate traps or fails.
        if matches!(
            (self.view_mode, next_view_mode),
            (ViewMode::Module, ViewMode::Module)
        ) && payload.extensions == self.resolved_extensions
            && let Some((mod_id, root)) = self.active_module_id.zip(self.guest_root)
            && let Some(next_entry_obj) = payload.entries.get(next_entry).cloned()
        {
            let limits = VerifyLimits {
                allowed_capabilities: CapabilityMask::ALL,
                ..VerifyLimits::default()
            };
            let shared: SharedBytes = Rc::<[u8]>::from(payload.mirx_bytes.as_slice()).into();
            let new_module = match Module::from_mirx_with(shared, &limits) {
                Ok(m) => m,
                Err(err) => {
                    let msg = format!("failed to open module package: {err:?}");
                    self.last_error = Some(msg.clone());
                    return Err(msg);
                }
            };

            let prev_fn_name = self
                .entries
                .get(self.active_entry)
                .map(|e| e.fn_name.clone());
            let same_fn = prev_fn_name.as_deref() == Some(next_entry_obj.fn_name.as_str());
            if !same_fn && let Some(old_mount) = self.active_mount_id.take() {
                VmRuntime::unmount(&mut self.guest.world, old_mount);
            }
            let current_mount = self.active_mount_id;

            let reload_res =
                VmRuntime::activate_reload(&mut self.guest, mod_id, &new_module, |app| {
                    let mount_id = match current_mount {
                        Some(m) => m,
                        None => VmRuntime::mount(
                            &mut app.world,
                            root,
                            mod_id,
                            &next_entry_obj.fn_name,
                            &[],
                        )?,
                    };
                    if let Some(view) = new_module.view() {
                        install_exports_on_reload(
                            app,
                            mod_id,
                            view,
                            next_entry_obj.install.as_deref(),
                        )
                        .map_err(ReloadErr)?;
                    }
                    app.request_redraw();
                    let _ = app.try_step();
                    if let Some(vm) = app.world.resource_mut::<VmRuntime>()
                        && let Some(trap) = vm.take_last_trap().filter(|t| t.module == mod_id.0)
                    {
                        return Err(ReloadErr(format!("runtime trap during reload: {trap:?}")));
                    }
                    Ok::<_, ReloadErr>(mount_id)
                });

            match reload_res {
                Ok(mount_id) => {
                    #[cfg(feature = "audio")]
                    self.audio.stop_all();
                    self.target = target;
                    self.active_mount_id = Some(mount_id);
                    self.mirx_bytes = payload.mirx_bytes;
                    self.watched_paths = payload.watched_paths;
                    self.entries = payload.entries;
                    self.active_entry = next_entry;
                    self.assets = payload.assets;
                    self.status_label = format_entry_status(&self.entries, next_entry);
                    self.reload_count = self.reload_count.saturating_add(1);
                    self.last_error = None;
                    return Ok(());
                }
                Err(ReloadErr(err)) => {
                    if !same_fn
                        && let Some(prev_fn) = prev_fn_name.as_deref()
                        && let Ok(restored) =
                            VmRuntime::mount(&mut self.guest.world, root, mod_id, prev_fn, &[])
                    {
                        self.active_mount_id = Some(restored);
                        self.guest.request_redraw();
                        let _ = self.guest.try_step();
                    }
                    self.last_error = Some(err.clone());
                    return Err(err);
                }
            }
        }

        let next_flushed: GuestFlushDamage = Rc::new(Cell::new(PhysicalRect::EMPTY));
        let next_overview = self.asset_overview && payload.assets.len() > 1;
        match build_guest(
            &payload.mirx_bytes,
            &payload.extensions,
            &payload.entries,
            &payload.assets,
            next_view_mode,
            next_entry,
            next_overview,
            self.embedded_asset_chrome,
            Rc::clone(&self.asset_control),
            self.width,
            self.height,
            self.format,
            self.physical,
            self.theme,
            self.locale.as_deref(),
            &self.config.fonts,
            self.config.strict_extensions,
            Rc::clone(&next_flushed),
            #[cfg(feature = "audio")]
            &self.audio,
        ) {
            Ok(built) => {
                #[cfg(feature = "audio")]
                self.audio.stop_all();
                self.target = target;
                self.guest = built.app;
                self.guest_flushed = next_flushed;
                self.active_module_id = built.active_module_id;
                self.guest_root = built.guest_root;
                self.active_mount_id = built.active_mount_id;
                self.mirx_bytes = payload.mirx_bytes;
                self.watched_paths = payload.watched_paths;
                self.resolved_extensions = payload.extensions;
                self.entries = payload.entries;
                self.active_entry = next_entry;
                self.assets = payload.assets;
                self.view_mode = next_view_mode;
                self.stubbed_extensions = built.stubbed_extensions;
                self.status_label = built.status_label;
                self.reload_count = self.reload_count.saturating_add(1);
                self.last_error = None;
                Ok(())
            }
            Err(err) => {
                self.last_error = Some(err.clone());
                Err(err)
            }
        }
    }

    pub fn config(&self) -> &PreviewConfig {
        &self.config
    }

    pub fn target(&self) -> &PreviewTarget {
        &self.target
    }

    pub fn watched_paths(&self) -> &[PathBuf] {
        &self.watched_paths
    }

    pub fn logical_size(&self) -> (u16, u16) {
        (self.width, self.height)
    }

    pub fn locked_size(&self) -> Option<(u16, u16)> {
        self.locked_size
    }

    pub fn is_size_locked(&self) -> bool {
        self.locked_size.is_some()
    }

    pub fn theme(&self) -> PreviewTheme {
        self.theme
    }

    pub fn locale(&self) -> Option<&str> {
        self.locale.as_deref()
    }

    pub fn format(&self) -> PreviewColorFormat {
        self.format
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub fn toggle_paused(&mut self) -> bool {
        self.paused = !self.paused;
        self.paused
    }

    pub fn stubbed_extensions(&self) -> &[String] {
        &self.stubbed_extensions
    }

    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn status_label(&self) -> &str {
        &self.status_label
    }

    /// Last measured Guest render/step time in microseconds.
    pub fn last_render_us(&self) -> u32 {
        self.last_render_us
    }

    /// Number of successful loads/reloads in this session.
    pub fn reload_count(&self) -> u32 {
        self.reload_count
    }

    /// Exact physical framebuffer RAM footprint in bytes for the active DPR and color format.
    pub fn framebuffer_bytes(&self) -> usize {
        let (pw, ph) = self.physical.physical_size(self.width, self.height);
        usize::from(pw) * usize::from(ph) * self.format.color_format().bytes_per_pixel()
    }

    pub fn physical(&self) -> PhysicalDisplaySpec {
        self.physical
    }

    /// Resolved logical safe-area insets currently visible to Guest widgets (`[T, R, B, L]`).
    pub fn effective_safe_insets(&self) -> [u16; 4] {
        use mirui::surface::Surface;
        let insets = self.guest.backend.safe_area_insets();
        let to_u16 =
            |v: mirui::types::Fixed| v.round().to_int().clamp(0, i32::from(u16::MAX)) as u16;
        [
            to_u16(insets.top),
            to_u16(insets.right),
            to_u16(insets.bottom),
            to_u16(insets.left),
        ]
    }

    pub fn mask_corners(&self) -> bool {
        self.mask_corners
    }

    pub fn set_mask_corners(&mut self, mask: bool) {
        self.mask_corners = mask;
    }

    pub fn synced_device(&self) -> Option<&SyncedDeviceInfo> {
        self.synced_device.as_ref()
    }

    pub fn is_live_device_mirror(&self) -> bool {
        self.target.is_live_device()
    }

    /// Returns `true` when connected `--device` live mirror has pulled real hardware
    /// framebuffer pixels via `QueryFramebuffer` (`Caps::SCREENSHOT`).
    pub fn has_live_framebuffer(&self) -> bool {
        self.live_frame_rgba.is_some()
    }

    /// Pull a fresh live hardware framebuffer via `QueryFramebuffer` if supported.
    pub fn refresh_live_framebuffer(&mut self) -> bool {
        #[cfg(feature = "live")]
        if let Some(dev) = self.live_device.as_mut()
            && dev.synced_info().has_screenshot
            && let Ok(frame) = dev.query_framebuffer_rgba()
        {
            self.live_frame_rgba = Some(frame);
            return true;
        }
        false
    }

    pub fn inspect_nodes(&self) -> &[InspectNode] {
        &self.inspect_nodes
    }

    /// Refresh the flat layout node snapshot from either the local Guest `World`
    /// or the connected `--device` hardware (`QueryLayout`), reusing scratch memory.
    pub fn refresh_inspect_nodes(&mut self) -> &[InspectNode] {
        if self.target.is_live_device() {
            #[cfg(feature = "live")]
            if let Some(dev) = self.live_device.as_mut() {
                let _ = dev.query_inspect_nodes(&mut self.inspect_nodes);
            }
        } else if let Some(root) = self.guest_root {
            collect_world_inspect_nodes(&self.guest.world, root, &mut self.inspect_nodes);
        } else {
            self.inspect_nodes.clear();
        }
        &self.inspect_nodes
    }

    /// Forward a logical pointer event directly to a live connected `--device` (no-op locally).
    pub fn forward_live_pointer(&mut self, event: &InputEvent) {
        #[cfg(feature = "live")]
        if let Some(dev) = self.live_device.as_mut() {
            use mirui_live::wire::PointerEventKind;
            let mapped = match *event {
                InputEvent::PointerDown { x, y, .. } => Some((
                    PointerEventKind::Down,
                    x.round()
                        .to_int()
                        .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                    y.round()
                        .to_int()
                        .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                )),
                InputEvent::PointerMove { x, y, .. } => Some((
                    PointerEventKind::Move,
                    x.round()
                        .to_int()
                        .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                    y.round()
                        .to_int()
                        .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                )),
                InputEvent::PointerUp { x, y, .. } => Some((
                    PointerEventKind::Up,
                    x.round()
                        .to_int()
                        .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                    y.round()
                        .to_int()
                        .clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16,
                )),
                _ => None,
            };
            if let Some((kind, x, y)) = mapped {
                let _ = dev.send_pointer(kind, x, y);
                if kind == PointerEventKind::Up {
                    let _ = dev.query_inspect_nodes(&mut self.inspect_nodes);
                    if dev.synced_info().has_screenshot
                        && let Ok(frame) = dev.query_framebuffer_rgba()
                    {
                        self.live_frame_rgba = Some(frame);
                    }
                }
            }
        }
        #[cfg(not(feature = "live"))]
        let _ = event;
    }

    pub fn set_live_xray(&mut self, enabled: bool) {
        #[cfg(feature = "live")]
        if let Some(dev) = self.live_device.as_mut() {
            let _ = dev.set_xray(enabled);
        }
        #[cfg(not(feature = "live"))]
        let _ = enabled;
    }

    fn apply_surface_physical_in_place(&mut self) {
        let (pw, ph) = self.physical.physical_size(self.width, self.height);
        self.guest.backend.reconfigure(
            pw,
            ph,
            self.physical.scale_fixed(),
            self.format.color_format(),
        );
        self.guest
            .backend
            .set_screen_radius(mirui::types::Fixed::from_int(i32::from(
                self.physical.screen_radius,
            )));
        self.guest
            .backend
            .set_screen_insets(mirui::surface::SafeAreaInsets {
                top: mirui::types::Fixed::from_int(i32::from(self.physical.screen_insets[0])),
                right: mirui::types::Fixed::from_int(i32::from(self.physical.screen_insets[1])),
                bottom: mirui::types::Fixed::from_int(i32::from(self.physical.screen_insets[2])),
                left: mirui::types::Fixed::from_int(i32::from(self.physical.screen_insets[3])),
            });
        self.guest
            .backend
            .set_safe_area_insets(self.physical.safe_insets.map(|safe| {
                mirui::surface::SafeAreaInsets {
                    top: mirui::types::Fixed::from_int(i32::from(safe[0])),
                    right: mirui::types::Fixed::from_int(i32::from(safe[1])),
                    bottom: mirui::types::Fixed::from_int(i32::from(safe[2])),
                    left: mirui::types::Fixed::from_int(i32::from(safe[3])),
                }
            }));
        self.guest.request_redraw();
        let _ = self.guest.try_step();
    }

    /// Update simulated Guest HiDPI scale (`scale_q8`, e.g. `256 = 1x`, `512 = 2x`) in place.
    pub fn set_dpr_q8(&mut self, scale_q8: u16) {
        let clamped = scale_q8.clamp(64, 2048);
        if self.physical.effective_scale_q8() == clamped {
            return;
        }
        self.physical.scale_q8 = clamped;
        self.apply_surface_physical_in_place();
    }

    /// Update simulated Guest physical display glass corner radius in logical pixels.
    pub fn set_screen_radius(&mut self, radius: u16) {
        let max_r = self.width.min(self.height) / 2;
        let clamped = radius.min(max_r);
        if self.physical.screen_radius == clamped && self.physical.safe_insets.is_none() {
            return;
        }
        self.physical.screen_radius = clamped;
        self.physical.safe_insets = None;
        self.apply_surface_physical_in_place();
    }

    /// Update simulated Guest physical cover-glass straight-edge occlusion insets.
    pub fn set_screen_insets(&mut self, insets: [u16; 4]) {
        if self.physical.screen_insets == insets {
            return;
        }
        self.physical.screen_insets = insets;
        self.apply_surface_physical_in_place();
    }

    /// Update explicit safe-area override (`None` restores automatic `DisplayContour` derivation).
    pub fn set_safe_insets(&mut self, insets: Option<[u16; 4]>) {
        if self.physical.safe_insets == insets {
            return;
        }
        self.physical.safe_insets = insets;
        self.apply_surface_physical_in_place();
    }

    /// Lock size and apply physical glass geometry from a form-factor preset in place.
    pub fn apply_physical_preset(
        &mut self,
        width: u16,
        height: u16,
        screen_radius: u16,
        screen_insets: [u16; 4],
        safe_insets: Option<[u16; 4]>,
    ) {
        let w = width.max(1);
        let h = height.max(1);
        self.width = w;
        self.height = h;
        self.locked_size = Some((w, h));
        self.physical.screen_radius = screen_radius;
        self.physical.screen_insets = screen_insets;
        self.physical.safe_insets = safe_insets;
        self.apply_surface_physical_in_place();
    }

    /// Re-apply the connected `--device` hardware display profile (size, DPR, radius, insets, format).
    pub fn reapply_synced_device(&mut self) -> bool {
        let Some(dev) = self.synced_device.clone() else {
            return false;
        };
        self.width = dev.logical_size.0.max(1);
        self.height = dev.logical_size.1.max(1);
        self.locked_size = Some((self.width, self.height));
        self.physical = dev.physical;
        self.format = dev.format;
        self.apply_surface_physical_in_place();
        true
    }

    /// Lock the Guest viewport to a specific hardware preset size `(width, height)`.
    pub fn set_locked_size(&mut self, width: u16, height: u16) {
        let w = width.max(1);
        let h = height.max(1);
        self.locked_size = Some((w, h));
        self.resize_guest(w, h);
    }

    /// Swap logical width and height (`O` shortcut) to inspect portrait ↔ landscape.
    pub fn rotate_orientation(&mut self) {
        let (w, h) = (self.height.max(1), self.width.max(1));
        if self.locked_size.is_some() {
            self.locked_size = Some((w, h));
        }
        self.resize_guest(w, h);
    }

    /// Sample the rendered RGBA pixel at Guest logical coordinate `(gx, gy)` with zero allocation.
    pub fn sample_guest_pixel(&self, gx: u16, gy: u16) -> Option<(u8, u8, u8)> {
        if gx >= self.width || gy >= self.height {
            return None;
        }
        let (pw, ph, buf): (u16, u16, &[u8]) = if let Some((w, h, px)) = &self.live_frame_rgba {
            (*w, *h, px.as_slice())
        } else {
            let (pw, ph) = self.physical.physical_size(self.width, self.height);
            (pw, ph, self.rgba_scratch.as_slice())
        };
        let scale_x = f32::from(pw) / f32::from(self.width.max(1));
        let scale_y = f32::from(ph) / f32::from(self.height.max(1));
        let px = ((f32::from(gx) + 0.5) * scale_x).floor() as usize;
        let py = ((f32::from(gy) + 0.5) * scale_y).floor() as usize;
        let px = px.min(usize::from(pw.saturating_sub(1)));
        let py = py.min(usize::from(ph.saturating_sub(1)));
        let idx = (py * usize::from(pw) + px) * 4;
        if idx + 3 <= buf.len() {
            Some((buf[idx], buf[idx + 1], buf[idx + 2]))
        } else {
            None
        }
    }

    pub fn entries(&self) -> &[PreviewEntry] {
        &self.entries
    }

    pub fn active_entry_index(&self) -> usize {
        self.active_entry
    }

    pub fn active_entry(&self) -> Option<&PreviewEntry> {
        self.entries.get(self.active_entry)
    }

    pub fn assets(&self) -> &[AssetEntry] {
        &self.assets
    }

    pub fn active_asset(&self) -> Option<&AssetEntry> {
        match self.view_mode {
            ViewMode::Asset(idx) => self.assets.get(idx),
            ViewMode::Module => None,
        }
    }

    pub fn is_asset_mode(&self) -> bool {
        matches!(self.view_mode, ViewMode::Asset(_))
    }

    pub fn can_toggle_asset_overview(&self) -> bool {
        self.is_asset_mode() && self.assets.len() > 1
    }

    pub fn is_asset_overview(&self) -> bool {
        self.can_toggle_asset_overview() && self.asset_overview
    }

    /// True when viewing a single zoomable/pannable asset (`IMAGE`, `FRAMES`, `VECTOR`).
    pub fn is_asset_spatial(&self) -> bool {
        self.is_asset_mode()
            && !self.is_asset_overview()
            && self.active_asset().is_some_and(|a| {
                matches!(
                    a.kind,
                    AssetKind::Image | AssetKind::Frames | AssetKind::Vector
                )
            })
    }

    /// True when Play/Pause and Step controls apply (`Module` or `FRAMES`).
    pub fn is_animated_view(&self) -> bool {
        matches!(self.view_mode, ViewMode::Module)
            || (self.is_asset_mode()
                && !self.is_asset_overview()
                && self
                    .active_asset()
                    .is_some_and(|a| a.kind == AssetKind::Frames))
    }

    pub fn asset_zoom_label(&self) -> String {
        let st = self.asset_control.borrow();
        st.zoom.label(st.effective_scale)
    }

    pub fn asset_backdrop(&self) -> AssetBackdrop {
        self.asset_control.borrow().backdrop
    }

    pub fn asset_pixel_grid(&self) -> bool {
        self.asset_control.borrow().pixel_grid
    }

    pub fn asset_hovered_pixel(&self) -> Option<AssetPixelSample> {
        self.asset_control.borrow().hovered_pixel
    }

    pub fn asset_frame_status(&self) -> Option<(u32, u32, f32)> {
        self.asset_control.borrow().frame_status
    }

    pub fn zoom_asset_in(&mut self) -> PhysicalRect {
        self.asset_control.borrow_mut().zoom_in();
        self.step_asset_control_change()
    }

    pub fn zoom_asset_out(&mut self) -> PhysicalRect {
        self.asset_control.borrow_mut().zoom_out();
        self.step_asset_control_change()
    }

    pub fn reset_asset_zoom(&mut self) -> PhysicalRect {
        self.asset_control.borrow_mut().reset_view();
        self.step_asset_control_change()
    }

    pub fn set_asset_zoom(&mut self, zoom: AssetZoom) -> PhysicalRect {
        self.asset_control.borrow_mut().set_zoom(zoom);
        self.step_asset_control_change()
    }

    pub fn toggle_asset_fit_actual(&mut self) -> PhysicalRect {
        self.asset_control.borrow_mut().toggle_fit_or_actual();
        self.step_asset_control_change()
    }

    pub fn cycle_asset_backdrop(&mut self) {
        self.asset_control.borrow_mut().cycle_backdrop();
        if self.is_asset_overview() {
            let _ = self.rebuild_guest_in_place();
        } else {
            let _ = self.step_asset_control_change();
        }
    }

    pub fn set_asset_backdrop(&mut self, backdrop: AssetBackdrop) {
        self.asset_control.borrow_mut().set_backdrop(backdrop);
        if self.is_asset_overview() {
            let _ = self.rebuild_guest_in_place();
        } else {
            let _ = self.step_asset_control_change();
        }
    }

    pub fn set_asset_pixel_grid(&mut self, enabled: bool) -> PhysicalRect {
        self.asset_control.borrow_mut().pixel_grid = enabled;
        self.step_asset_control_change()
    }

    pub fn toggle_asset_overview(&mut self) -> Result<bool, String> {
        if !self.can_toggle_asset_overview() {
            return Ok(false);
        }
        self.asset_overview = !self.asset_overview;
        self.asset_control.borrow_mut().hovered_pixel = None;
        self.rebuild_guest_in_place()?;
        Ok(self.asset_overview)
    }

    pub fn take_pending_overview_select(&mut self) -> Option<usize> {
        self.asset_control.borrow_mut().pending_select_asset.take()
    }

    /// Step an animated `FRAMES` asset by an exact signed frame count (`+1` or `-1`).
    pub fn step_frames(&mut self, delta: i32) -> bool {
        self.paused = true;
        {
            let mut st = self.asset_control.borrow_mut();
            st.pending_frame_step = st.pending_frame_step.saturating_add(delta);
        }
        self.guest_flushed.set(PhysicalRect::EMPTY);
        let t0 = std::time::Instant::now();
        let _ = self.guest.try_step();
        let flushed = !self.guest_flushed.take().is_empty();
        if flushed {
            self.last_render_us = t0.elapsed().as_micros().min(u128::from(u32::MAX)) as u32;
        }
        flushed
    }

    fn step_asset_control_change(&mut self) -> PhysicalRect {
        self.guest_flushed.set(PhysicalRect::EMPTY);
        let t0 = std::time::Instant::now();
        let _ = self.guest.try_step();
        let damage = self.guest_flushed.take();
        if !damage.is_empty() {
            self.last_render_us = t0.elapsed().as_micros().min(u128::from(u32::MAX)) as u32;
        }
        damage
    }

    pub fn can_toggle_assets(&self) -> bool {
        !self.entries.is_empty() && !self.assets.is_empty()
    }

    pub fn audio_live(&self) -> bool {
        #[cfg(feature = "audio")]
        {
            self.audio.is_live()
        }
        #[cfg(not(feature = "audio"))]
        {
            false
        }
    }

    pub fn audio_muted(&self) -> bool {
        #[cfg(feature = "audio")]
        {
            self.audio.is_muted()
        }
        #[cfg(not(feature = "audio"))]
        {
            true
        }
    }

    pub fn toggle_audio_muted(&mut self) -> bool {
        #[cfg(feature = "audio")]
        {
            self.audio.toggle_muted()
        }
        #[cfg(not(feature = "audio"))]
        {
            true
        }
    }

    pub fn view_mode(&self) -> ViewMode {
        self.view_mode
    }

    /// Toggle between device-frame locked size and responsive free-flowing size (`L`).
    pub fn toggle_size_lock(&mut self) -> bool {
        if self.locked_size.is_some() {
            self.locked_size = None;
            false
        } else {
            self.locked_size = Some((self.width, self.height));
            true
        }
    }

    /// Resize the Guest logical viewport live (used in responsive/free mode).
    pub fn resize_guest(&mut self, width: u16, height: u16) {
        let w = width.max(1);
        let h = height.max(1);
        if self.width == w && self.height == h {
            return;
        }
        self.width = w;
        self.height = h;
        if self.is_asset_overview() {
            let next_cols = (usize::from(w).saturating_sub(24) / 108).clamp(2, 14);
            if next_cols != self.overview_cols {
                self.overview_cols = next_cols;
                let _ = self.rebuild_guest_in_place();
                return;
            }
        }
        self.apply_surface_physical_in_place();
    }

    /// Switch Guest theme live (Light ↔ Dark).
    pub fn set_theme(&mut self, theme: PreviewTheme) {
        if self.theme == theme {
            return;
        }
        self.theme = theme;
        #[cfg(feature = "live")]
        if let Some(dev) = self.live_device.as_mut() {
            let _ = dev.set_theme(matches!(theme, PreviewTheme::Dark));
        }
        match self.view_mode {
            ViewMode::Module => {
                let target_theme = match theme {
                    PreviewTheme::Light => Theme::light(),
                    PreviewTheme::Dark => Theme::dark(),
                };
                let _ = self.guest.set_theme(target_theme);
                self.guest.request_redraw();
                let _ = self.guest.try_step();
            }
            ViewMode::Asset(_) => {
                let _ = self.guest.set_theme(super::hud::studio_theme_for(theme));
                self.guest.request_redraw();
                let _ = self.guest.try_step();
            }
        }
    }

    pub fn toggle_theme(&mut self) -> PreviewTheme {
        let next = self.theme.toggle();
        self.set_theme(next);
        next
    }

    /// Switch simulated framebuffer pixel format in place without restarting VM state.
    pub fn set_format(&mut self, format: PreviewColorFormat) -> Result<PreviewColorFormat, String> {
        if self.format == format {
            return Ok(self.format);
        }
        self.format = format;
        if matches!(self.view_mode, ViewMode::Asset(_)) {
            self.rebuild_guest_in_place()?;
        } else {
            self.apply_surface_physical_in_place();
        }
        Ok(self.format)
    }

    /// Cycle simulated framebuffer pixel format live (`RGBA -> RGB888 -> 565 -> 565-BE -> BGRA`).
    pub fn toggle_format(&mut self) -> Result<PreviewColorFormat, String> {
        let next = self.format.cycle_next();
        self.set_format(next)
    }

    /// Select a specific embedded `.mirx` asset by index (exiting overview grid if open).
    pub fn select_asset(&mut self, index: usize) -> Result<(), String> {
        if index >= self.assets.len() {
            return Err(format!("asset index {index} out of range"));
        }
        self.view_mode = ViewMode::Asset(index);
        self.asset_overview = false;
        self.asset_control.borrow_mut().reset_for_new_asset();
        self.rebuild_guest_in_place()
    }

    /// Jump directly to the first (`to_end = false`) or last (`to_end = true`) entry/asset.
    pub fn jump_entry_edge(&mut self, to_end: bool) -> Result<(), String> {
        match self.view_mode {
            ViewMode::Module => {
                if self.entries.len() <= 1 {
                    return Ok(());
                }
                let target = if to_end { self.entries.len() - 1 } else { 0 };
                self.select_entry(target)
            }
            ViewMode::Asset(_) => {
                if self.assets.len() <= 1 {
                    return Ok(());
                }
                let target = if to_end { self.assets.len() - 1 } else { 0 };
                self.select_asset(target)
            }
        }
    }

    /// Cycle through `#[preview]` / `#[compose]` entries (or embedded assets in Asset mode).
    pub fn step_entry(&mut self, delta: isize) -> Result<(), String> {
        match self.view_mode {
            ViewMode::Module => {
                if self.entries.len() <= 1 {
                    return Ok(());
                }
                let len = self.entries.len() as isize;
                let next = (self.active_entry as isize + delta).rem_euclid(len) as usize;
                self.select_entry(next)
            }
            ViewMode::Asset(idx) => {
                if self.assets.len() <= 1 {
                    return Ok(());
                }
                let len = self.assets.len() as isize;
                let next = (idx as isize + delta).rem_euclid(len) as usize;
                self.view_mode = ViewMode::Asset(next);
                self.asset_overview = false;
                self.asset_control.borrow_mut().reset_for_new_asset();
                self.rebuild_guest_in_place()
            }
        }
    }

    /// Select a specific `#[preview]` / `#[compose]` entry by index while preserving live models.
    pub fn select_entry(&mut self, index: usize) -> Result<(), String> {
        let Some(entry) = self.entries.get(index).cloned() else {
            return Err(format!("entry index {index} out of range"));
        };
        let was_module = matches!(self.view_mode, ViewMode::Module);
        self.active_entry = index;
        if self.config.size.is_none()
            && entry.is_preview_attr
            && entry.width > 0
            && entry.height > 0
        {
            self.width = entry.width;
            self.height = entry.height;
            self.locked_size = Some((entry.width, entry.height));
        }
        if entry.is_preview_attr {
            if self.config.dpr_q8.is_none() {
                self.physical.scale_q8 = entry.physical.scale_q8;
            }
            if self.config.screen_radius.is_none() {
                self.physical.screen_radius = entry.physical.screen_radius;
            }
            if self.config.screen_insets.is_none() {
                self.physical.screen_insets = entry.physical.screen_insets;
            }
            if self.config.safe_insets.is_none() {
                self.physical.safe_insets = entry.physical.safe_insets;
            }
            if !self.config.format_override {
                self.format = entry.format.unwrap_or(self.config.format);
            }
        }
        if self.config.theme.is_none()
            && let Some(t) = entry.theme
        {
            self.theme = t;
        }
        if self.config.locale.is_none() {
            self.locale = entry.locale.clone();
        }
        self.view_mode = ViewMode::Module;

        if was_module && let Some((mod_id, root)) = self.active_module_id.zip(self.guest_root) {
            if let Some(old_mount) = self.active_mount_id.take() {
                VmRuntime::unmount(&mut self.guest.world, old_mount);
            }
            let target_theme = match self.theme {
                PreviewTheme::Light => Theme::light(),
                PreviewTheme::Dark => Theme::dark(),
            };
            let _ = self.guest.set_theme(target_theme);
            if let Some(tag) = self.locale.as_deref()
                && let Ok(parsed) = crate::pack::manifest::parse_locale(tag)
            {
                self.guest.with_i18n(I18n::new(parsed));
            }
            let mount_id =
                VmRuntime::mount(&mut self.guest.world, root, mod_id, &entry.fn_name, &[])
                    .map_err(|err| format!("failed to mount preview `{}`: {err}", entry.fn_name))?;
            self.active_mount_id = Some(mount_id);
            self.status_label = format_entry_status(&self.entries, index);
            self.apply_surface_physical_in_place();
            return Ok(());
        }

        self.rebuild_guest_in_place()
    }

    /// Toggle between Module view and composite `.mirx` embedded Asset browser (`F2`).
    pub fn toggle_asset_browser(&mut self) -> Result<(), String> {
        if self.assets.is_empty() {
            return Ok(());
        }
        self.view_mode = match self.view_mode {
            ViewMode::Module => ViewMode::Asset(0),
            ViewMode::Asset(_) if !self.entries.is_empty() => ViewMode::Module,
            ViewMode::Asset(i) => ViewMode::Asset((i + 1) % self.assets.len()),
        };
        self.rebuild_guest_in_place()
    }

    fn rebuild_guest_in_place(&mut self) -> Result<(), String> {
        #[cfg(feature = "audio")]
        self.audio.stop_all();
        self.overview_cols = (usize::from(self.width).saturating_sub(24) / 108).clamp(2, 14);
        let next_flushed: GuestFlushDamage = Rc::new(Cell::new(PhysicalRect::EMPTY));
        let built = build_guest(
            &self.mirx_bytes,
            &self.resolved_extensions,
            &self.entries,
            &self.assets,
            self.view_mode,
            self.active_entry,
            self.asset_overview && self.assets.len() > 1,
            self.embedded_asset_chrome,
            Rc::clone(&self.asset_control),
            self.width,
            self.height,
            self.format,
            self.physical,
            self.theme,
            self.locale.as_deref(),
            &self.config.fonts,
            self.config.strict_extensions,
            Rc::clone(&next_flushed),
            #[cfg(feature = "audio")]
            &self.audio,
        )?;
        self.guest = built.app;
        self.guest_flushed = next_flushed;
        self.active_module_id = built.active_module_id;
        self.guest_root = built.guest_root;
        self.active_mount_id = built.active_mount_id;
        self.stubbed_extensions = built.stubbed_extensions;
        self.status_label = built.status_label;
        Ok(())
    }

    /// Active loaded MRVM `ModuleId` when viewing a module (rather than a pure `.mirx` asset).
    pub fn active_module_id(&self) -> Option<ModuleId> {
        match self.view_mode {
            ViewMode::Module => self.active_module_id,
            ViewMode::Asset(_) => None,
        }
    }

    /// Snapshot the full recursive `mirvm::inspect` model tree for the active Guest module.
    pub fn inspect_models(&self) -> Vec<ModelNodeSnapshot> {
        let Some(mod_id) = self.active_module_id() else {
            return Vec::new();
        };
        self.guest.inspect_models(mod_id)
    }

    /// Returns `true` if the active Guest module exposes at least one live root `#[mirui::model]`.
    pub fn has_models(&self) -> bool {
        !self.inspect_models().is_empty()
    }

    /// Apply a path-addressed model edit or collection mutation to the Guest module
    /// and immediately step/render any dirty UI effects.
    pub fn edit_model(
        &mut self,
        target: &ModelEditTarget,
        op: ModelEditOp,
    ) -> Result<bool, String> {
        let Some(mod_id) = self.active_module_id() else {
            return Err("no active module in asset view mode".to_string());
        };
        let changed = self
            .guest
            .edit_model(mod_id, target, op)
            .map_err(|err| format!("{err}"))?;
        if changed {
            self.guest_flushed.set(PhysicalRect::EMPTY);
            let t0 = std::time::Instant::now();
            self.guest.request_redraw();
            let _ = self.guest.try_step();
            if !self.guest_flushed.take().is_empty() {
                self.last_render_us = t0.elapsed().as_micros().min(u128::from(u32::MAX)) as u32;
            }
        }
        Ok(changed)
    }

    /// Advance Guest manual clock by `delta_ns` nanoseconds and execute one live step
    /// (no-op if paused unless `force`). Returns the flushed damage rect (empty if idle).
    pub fn step_ns(&mut self, delta_ns: u64, force: bool) -> PhysicalRect {
        if self.paused && !force {
            return PhysicalRect::EMPTY;
        }
        self.guest_flushed.set(PhysicalRect::EMPTY);
        let t0 = std::time::Instant::now();
        if delta_ns > 0 {
            let _ = self.guest.advance_frames(delta_ns);
            self.guest.advance_clock_ns(delta_ns);
        }
        let _ = self.guest.try_step();
        let damage = self.guest_flushed.take();
        if !damage.is_empty() {
            self.last_render_us = t0.elapsed().as_micros().min(u128::from(u32::MAX)) as u32;
        }
        damage
    }

    /// Advance Guest manual clock by `delta_ns` nanoseconds and execute one live step
    /// (no-op if paused unless `force`). Returns `true` when Guest actually flushed new pixels.
    pub fn tick_ns(&mut self, delta_ns: u64, force: bool) -> bool {
        !self.step_ns(delta_ns, force).is_empty()
    }

    /// Advance Guest manual clock by `ms` milliseconds and execute one step.
    pub fn tick_ms(&mut self, ms: u32, force: bool) -> bool {
        self.tick_ns(u64::from(ms).saturating_mul(1_000_000), force)
    }

    /// Advance Guest by `at_ms` in 16 ms slices (also advances bundled FRAMES timelines).
    pub fn advance_ms(&mut self, ms: u32) {
        const SLICE_MS: u32 = 16;
        if ms == 0 {
            let _ = self.guest.try_step();
            return;
        }
        let mut remaining = ms;
        while remaining > 0 {
            let slice = remaining.min(SLICE_MS);
            let _ = self.tick_ms(slice, true);
            remaining -= slice;
        }
    }

    /// Returns `true` when an interactive widget inside Guest holds keyboard focus
    /// (so host single-letter shortcuts do not steal typing).
    pub fn guest_wants_keyboard(&self) -> bool {
        self.guest.wants_keyboard()
    }

    /// Returns `true` when Guest holds an active pointer capture (press, slider drag,
    /// scroll drag, or gesture) so pointer events stay routed even outside the device bezel.
    pub fn guest_wants_pointer(&self) -> bool {
        self.guest.wants_pointer()
    }

    /// Deliver a translated [`InputEvent`] into Guest without rendering yet so
    /// multiple high-frequency OS events (trackpad pan/pinch/mouse move) coalesce
    /// into one Guest step per frame via [`Self::step_after_input`].
    pub fn queue_input(&mut self, event: InputEvent) {
        self.guest.send_input(event);
    }

    /// Execute one Guest step after queued inputs and return the flushed damage rect.
    pub fn step_after_input(&mut self) -> PhysicalRect {
        self.guest_flushed.set(PhysicalRect::EMPTY);
        let t0 = std::time::Instant::now();
        let _ = self.guest.try_step();
        let damage = self.guest_flushed.take();
        if !damage.is_empty() {
            self.last_render_us = t0.elapsed().as_micros().min(u128::from(u32::MAX)) as u32;
        }
        damage
    }

    /// Deliver a translated [`InputEvent`] directly into the Guest `App` and step.
    /// Returns `true` if Guest flushed new pixels.
    pub fn send_input(&mut self, event: InputEvent) -> bool {
        self.queue_input(event);
        !self.step_after_input().is_empty()
    }

    /// Copy only `rect` (clamped to framebuffer bounds) from Guest's framebuffer
    /// directly into a tightly-packed `dst_w × dst_h` RGBA8888 buffer (`O(damage)`).
    /// Returns `false` if Guest dimensions differ from `(dst_w, dst_h)` (caller should
    /// rebuild via [`Self::guest_rgba_pixels`]).
    pub fn copy_guest_rgba_rect(
        &mut self,
        dst_rgba: &mut [u8],
        dst_w: u16,
        dst_h: u16,
        rect: PhysicalRect,
    ) -> bool {
        use mirui::render::texture::{Region, Texture};
        use mirui::surface::FramebufferAccess;

        let fb = self.guest.backend.framebuffer();
        let w = fb.width();
        let h = fb.height();
        if w != dst_w || h != dst_h || dst_rgba.len() != usize::from(w) * usize::from(h) * 4 {
            return false;
        }
        let Some(clamped) = rect.intersection(PhysicalRect::from_size(w, h)) else {
            return true;
        };
        let Ok(src_pixels) = fb.read_pixels() else {
            return true;
        };
        if let Ok(region) = Region::new(
            u32::from(clamped.x()),
            u32::from(clamped.y()),
            u32::from(clamped.width()),
            u32::from(clamped.height()),
        ) && let Ok(mut dst_tex) = Texture::new(dst_rgba, dst_w, dst_h, ColorFormat::RGBA8888)
            && let Ok(mut dst_pixels) = dst_tex.pixels_mut()
        {
            let _ = dst_pixels.copy_region_from(&src_pixels, region, [clamped.x(), clamped.y()]);
        }
        true
    }

    /// Render (if needed) and return the Guest framebuffer as tightly packed RGBA8888
    /// pixels `(width, height, &[u8])`, reusing an internal scratch buffer for zero
    /// steady-state allocations even when Guest simulates `RGB565`.
    pub fn guest_rgba_pixels(&mut self) -> (u16, u16, &[u8]) {
        if let Some((w, h, px)) = &self.live_frame_rgba {
            return (*w, *h, px.as_slice());
        }
        use mirui::render::texture::{Region, Texture};
        use mirui::surface::FramebufferAccess;

        let fb = self.guest.backend.framebuffer();
        let w = fb.width();
        let h = fb.height();
        let needed = usize::from(w) * usize::from(h) * 4;
        if self.rgba_scratch.len() != needed {
            self.rgba_scratch.clear();
            self.rgba_scratch.resize(needed, 0);
        }
        if let Ok(src_pixels) = fb.read_pixels()
            && let Ok(region) = Region::new(0, 0, u32::from(w), u32::from(h))
            && let Ok(mut dst_tex) =
                Texture::new(&mut self.rgba_scratch, w, h, ColorFormat::RGBA8888)
            && let Ok(mut dst_pixels) = dst_tex.pixels_mut()
        {
            let _ = dst_pixels.copy_region_from(&src_pixels, region, [0, 0]);
        }
        (w, h, &self.rgba_scratch)
    }

    /// Render static offscreen thumbnails for every declared `#[preview]` entry
    /// without mutating the live interactive Guest state.
    pub fn capture_preview_matrix_tiles(&self) -> Vec<PreviewMatrixTile> {
        if self.entries.len() <= 1 || self.mirx_bytes.is_empty() {
            return Vec::new();
        }
        let mut tiles = Vec::with_capacity(self.entries.len());
        let mut cached_runner: Option<(Option<String>, GuestApp, ModuleId, mirui::ecs::Entity)> =
            None;

        for (index, entry) in self.entries.iter().enumerate() {
            let tile_theme = entry.theme.unwrap_or(self.theme);
            let tile_locale = entry.locale.as_deref().or(self.locale.as_deref());
            let tile_format = entry.format.unwrap_or(self.format);
            let tile_phys = entry.physical;
            let need_rebuild = !matches!(
                cached_runner.as_ref(),
                Some((inst, ..)) if inst.as_deref() == entry.install.as_deref()
            );
            if need_rebuild {
                cached_runner = build_matrix_runner(
                    &self.mirx_bytes,
                    &self.resolved_extensions,
                    entry.width,
                    entry.height,
                    tile_format,
                    tile_phys,
                    tile_theme,
                    tile_locale,
                    &self.config.fonts,
                    self.config.strict_extensions,
                    entry.install.as_deref(),
                )
                .ok()
                .map(|(app, mod_id, root)| (entry.install.clone(), app, mod_id, root));
            }
            let Some((_, app, mod_id, root)) = cached_runner.as_mut() else {
                continue;
            };

            let (pw, ph) = tile_phys.physical_size(entry.width, entry.height);
            app.backend
                .reconfigure(pw, ph, tile_phys.scale_fixed(), tile_format.color_format());
            app.backend
                .set_screen_radius(mirui::types::Fixed::from_int(i32::from(
                    tile_phys.screen_radius,
                )));
            app.backend
                .set_screen_insets(mirui::surface::SafeAreaInsets {
                    top: mirui::types::Fixed::from_int(i32::from(tile_phys.screen_insets[0])),
                    right: mirui::types::Fixed::from_int(i32::from(tile_phys.screen_insets[1])),
                    bottom: mirui::types::Fixed::from_int(i32::from(tile_phys.screen_insets[2])),
                    left: mirui::types::Fixed::from_int(i32::from(tile_phys.screen_insets[3])),
                });
            app.backend
                .set_safe_area_insets(tile_phys.safe_insets.map(|safe| {
                    mirui::surface::SafeAreaInsets {
                        top: mirui::types::Fixed::from_int(i32::from(safe[0])),
                        right: mirui::types::Fixed::from_int(i32::from(safe[1])),
                        bottom: mirui::types::Fixed::from_int(i32::from(safe[2])),
                        left: mirui::types::Fixed::from_int(i32::from(safe[3])),
                    }
                }));
            let target_theme = match tile_theme {
                PreviewTheme::Light => Theme::light(),
                PreviewTheme::Dark => Theme::dark(),
            };
            let _ = app.set_theme(target_theme);
            if let Some(tag) = tile_locale
                && let Ok(parsed) = crate::pack::manifest::parse_locale(tag)
            {
                app.with_i18n(I18n::new(parsed));
            } else {
                app.with_i18n(I18n::new(Locale::EnUs));
            }

            let Ok(mount_id) =
                VmRuntime::mount(&mut app.world, *root, *mod_id, &entry.fn_name, &[])
            else {
                continue;
            };
            app.request_redraw();
            app.step();
            // Step once more so `SizeChanged`-responsive previews mount their
            // resolved breakpoint face cleanly into the thumbnail.
            app.advance_clock_ns(16_000_000);
            let _ = app.try_step();

            let fb = app.backend.framebuffer();
            let w = fb.width();
            let h = fb.height();
            let needed = usize::from(w) * usize::from(h) * 4;
            if let Some(mut bytes) = AlignedBytes::zeroed(needed, 16)
                && let Ok(src_pixels) = fb.read_pixels()
                && let Ok(region) = Region::new(0, 0, u32::from(w), u32::from(h))
                && let Ok(mut dst_tex) =
                    Texture::new(bytes.as_mut_slice(), w, h, ColorFormat::RGBA8888)
                && let Ok(mut dst_pixels) = dst_tex.pixels_mut()
                && dst_pixels
                    .copy_region_from(&src_pixels, region, [0, 0])
                    .is_ok()
            {
                let (tex_w, tex_h, tex_bytes) = downsample_matrix_thumbnail(w, h, bytes);
                let shared = SharedTexturePixels::new(tex_bytes);
                if let Ok(texture) =
                    Texture::from_shared_pixels(shared, tex_w, tex_h, ColorFormat::RGBA8888)
                {
                    tiles.push(PreviewMatrixTile {
                        index,
                        name: entry.name.clone(),
                        width: entry.width,
                        height: entry.height,
                        theme_label: match tile_theme {
                            PreviewTheme::Dark => "dark",
                            PreviewTheme::Light => "light",
                        },
                        texture,
                    });
                }
            }
            VmRuntime::unmount(&mut app.world, mount_id);
        }

        tiles
    }

    /// Export a clean native-resolution PNG for `IMAGE`/`FRAMES` assets in
    /// interactive mode (preserving exact dimensions & alpha), or fall back to
    /// the current viewport snapshot for modules, vectors, fonts, and overviews.
    pub fn export_interactive_snapshot(
        &mut self,
        path: &Path,
    ) -> Result<Option<(u16, u16)>, String> {
        if self.is_asset_mode()
            && !self.is_asset_overview()
            && let Some(res) = export_clean_asset_png(&self.asset_control, path)
        {
            return res.map(Some);
        }
        self.snapshot_to_png(path, 0)?;
        Ok(None)
    }

    /// Advance by `at_ms` and export the current Guest framebuffer to a PNG file.
    ///
    /// When `self.mask_corners` is enabled (`--mask-corners` / `Mask PNG`), pixels outside
    /// the physical glass aperture `(screen_insets, screen_radius)` are alpha-masked to
    /// transparent; by default raw unclipped framebuffer pixels are saved.
    pub fn snapshot_to_png(&mut self, path: &Path, at_ms: u32) -> Result<(), String> {
        if let Some((w, h, px)) = &self.live_frame_rgba {
            let mut rgba = px.clone();
            if self.mask_corners && self.physical.has_physical_clip() {
                apply_physical_corner_mask_rgba(&mut rgba, *w, *h, self.physical);
            }
            let tex = Texture::new(&mut rgba, *w, *h, ColorFormat::RGBA8888)
                .map_err(|err| format!("failed to wrap live framebuffer texture: {err:?}"))?;
            return mirui::preview::save_png(path, &tex)
                .map_err(|err| format!("failed to write PNG `{}`: {err}", path.display()));
        }
        if at_ms > 0 {
            self.advance_ms(at_ms);
        } else {
            self.guest.request_redraw();
            let _ = self.guest.try_step();
        }
        let tex = self
            .guest
            .snapshot()
            .map_err(|err| format!("failed to render snapshot: {err:?}"))?
            .ok_or_else(|| "preview produced no frame to snapshot".to_string())?;
        if self.mask_corners && self.physical.has_physical_clip() {
            let w = tex.width();
            let h = tex.height();
            let mut rgba = vec![0u8; usize::from(w) * usize::from(h) * 4];
            if let Ok(src_pixels) = tex.read_pixels()
                && let Ok(region) = Region::new(0, 0, u32::from(w), u32::from(h))
                && let Ok(mut dst_tex) = Texture::new(&mut rgba, w, h, ColorFormat::RGBA8888)
                && let Ok(mut dst_pixels) = dst_tex.pixels_mut()
            {
                dst_pixels
                    .copy_region_from(&src_pixels, region, [0, 0])
                    .map_err(|err| format!("failed to unpack snapshot pixels: {err:?}"))?;
            }
            apply_physical_corner_mask_rgba(&mut rgba, w, h, self.physical);
            let masked = Texture::new(&mut rgba, w, h, ColorFormat::RGBA8888)
                .map_err(|err| format!("failed to wrap masked texture: {err:?}"))?;
            return mirui::preview::save_png(path, &masked)
                .map_err(|err| format!("failed to write PNG `{}`: {err}", path.display()));
        }
        mirui::preview::save_png(path, &tex)
            .map_err(|err| format!("failed to write PNG `{}`: {err}", path.display()))
    }
}

fn load_payload(target: &PreviewTarget, config: &PreviewConfig) -> Result<CompiledPayload, String> {
    match target {
        PreviewTarget::RustSource(path) => {
            let mut compiler = Compiler::new();
            for ext in &config.extensions {
                compiler = compiler.with_api_file(ext)?;
            }
            let compiled = compiler.compile_file(path).map_err(|err| err.to_string())?;
            let entries = extract_module_entries(&compiled.mrvm_bytes)?;
            let mirx_bytes = ModulePackage::new(compiled.mrvm_bytes)
                .encode_mirx()
                .map_err(|err| format!("failed to package module: {err}"))?;
            let mut watched = collect_sibling_rs(path);
            watched.extend(config.extensions.iter().cloned());
            watched.extend(config.fonts.iter().cloned());
            dedup_paths(&mut watched);
            Ok(CompiledPayload {
                mirx_bytes,
                watched_paths: watched,
                extensions: config.extensions.clone(),
                assets: Vec::new(),
                entries,
                is_pure_asset: false,
            })
        }
        PreviewTarget::Manifest(manifest_path) => {
            let opts = PackOptions {
                icu_bin: config.icu_bin.clone(),
                cache_dir: config.cache_dir.clone(),
                offline: config.offline,
                extensions: config.extensions.clone(),
                ..PackOptions::default()
            };
            let packed =
                pack_manifest_in_memory(manifest_path, &opts).map_err(|err| err.to_string())?;
            let entries = extract_module_entries(&packed.mrvm_bytes)?;
            let assets = list_mirx_assets(&packed.mirx_bytes).unwrap_or_default();
            let mut watched = packed.watched_paths;
            // Also watch sibling `.rs` modules next to the manifest entry.
            if let Some(entry_rs) = watched.get(1).cloned() {
                watched.extend(collect_sibling_rs(&entry_rs));
            }
            watched.extend(config.fonts.iter().cloned());
            dedup_paths(&mut watched);
            Ok(CompiledPayload {
                mirx_bytes: packed.mirx_bytes,
                watched_paths: watched,
                extensions: packed.resolved_extensions,
                assets,
                entries,
                is_pure_asset: false,
            })
        }
        PreviewTarget::Mrvm(path) => {
            let mrvm_bytes = std::fs::read(path)
                .map_err(|err| format!("failed to read `{}`: {err}", path.display()))?;
            let entries = extract_module_entries(&mrvm_bytes)?;
            let mirx_bytes = ModulePackage::new(mrvm_bytes)
                .encode_mirx()
                .map_err(|err| format!("failed to wrap MRVM: {err}"))?;
            Ok(CompiledPayload {
                mirx_bytes,
                watched_paths: vec![path.clone()],
                extensions: config.extensions.clone(),
                assets: Vec::new(),
                entries,
                is_pure_asset: false,
            })
        }
        PreviewTarget::MirxModule(path) => {
            let mirx_bytes = std::fs::read(path)
                .map_err(|err| format!("failed to read `{}`: {err}", path.display()))?;
            let mrvm_slice = extract_mrvm_from_mirx(&mirx_bytes)?;
            let entries = extract_module_entries(&mrvm_slice)?;
            let assets = list_mirx_assets(&mirx_bytes).unwrap_or_default();
            Ok(CompiledPayload {
                mirx_bytes,
                watched_paths: vec![path.clone()],
                extensions: config.extensions.clone(),
                assets,
                entries,
                is_pure_asset: false,
            })
        }
        PreviewTarget::MirxAsset { path, .. } => {
            let mirx_bytes = std::fs::read(path)
                .map_err(|err| format!("failed to read `{}`: {err}", path.display()))?;
            let assets = list_mirx_assets(&mirx_bytes)?;
            Ok(CompiledPayload {
                mirx_bytes,
                watched_paths: vec![path.clone()],
                extensions: Vec::new(),
                assets,
                entries: Vec::new(),
                is_pure_asset: true,
            })
        }
        PreviewTarget::LiveDevice { .. } => Err("live device mirror has no local payload".into()),
    }
}

fn extract_mrvm_from_mirx(mirx_bytes: &[u8]) -> Result<Vec<u8>, String> {
    let reader = super::assets::open_host_mirx(mirx_bytes)?;
    let chunk = reader
        .primary()
        .filter(|c| c.chunk_type() == mirx::ChunkType::MODULE)
        .or_else(|| {
            reader
                .chunks()
                .find(|c| c.chunk_type() == mirx::ChunkType::MODULE)
        })
        .ok_or_else(|| "MIRX container is missing a MODULE chunk".to_string())?;
    let module = chunk
        .module()
        .map_err(|err| format!("invalid MODULE chunk: {err:?}"))?
        .ok_or_else(|| "MIRX container is missing a MODULE payload".to_string())?;
    Ok(module.bytes().to_vec())
}

fn extract_module_entries(mrvm_bytes: &[u8]) -> Result<Vec<PreviewEntry>, String> {
    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };
    let view = verify_module(mrvm_bytes, &limits)
        .map_err(|err| format!("MRVM verification failed: {err:?}"))?;

    let mut entries = Vec::new();
    for preview in mirvm::PreviewSummary::from_view(view) {
        let theme = preview
            .theme
            .as_deref()
            .and_then(|t| PreviewTheme::parse(t).ok());
        entries.push(PreviewEntry {
            name: preview.name,
            fn_name: preview.fn_name,
            width: preview.width,
            height: preview.height,
            theme,
            locale: preview.locale,
            install: preview.install,
            physical: PhysicalDisplaySpec {
                scale_q8: preview.scale_q8,
                screen_radius: preview.screen_radius,
                screen_insets: preview.screen_insets,
                safe_insets: preview.safe_insets,
            },
            format: preview.color_format.and_then(PreviewColorFormat::from_u8),
            is_preview_attr: true,
        });
    }

    if entries.is_empty() {
        for idx in 0..view.export_count() {
            let Some(export) = view.get_export(idx) else {
                continue;
            };
            if export.kind == ExportKind::Compose
                && let Some(name) = view.get_str(export.name_str_idx)
            {
                entries.push(PreviewEntry {
                    name: name.to_string(),
                    fn_name: name.to_string(),
                    width: 0,
                    height: 0,
                    theme: None,
                    locale: None,
                    install: None,
                    physical: PhysicalDisplaySpec::default(),
                    format: None,
                    is_preview_attr: false,
                });
            }
        }
        // Prefer an export literally named `panel` first when no `#[preview]` is present.
        if let Some(panel_pos) = entries.iter().position(|e| e.fn_name == "panel")
            && panel_pos > 0
        {
            entries.swap(0, panel_pos);
        }
    }

    Ok(entries)
}

fn resolve_entry_index(entries: &[PreviewEntry], requested: Option<&str>) -> Result<usize, String> {
    if entries.is_empty() {
        return Err(
            "module exports no `#[preview]` or `#[compose(export)]` UI entry point".to_string(),
        );
    }
    let Some(req) = requested else {
        return Ok(0);
    };
    if let Ok(idx) = req.parse::<usize>()
        && idx < entries.len()
    {
        return Ok(idx);
    }
    if let Some(pos) = entries
        .iter()
        .position(|e| e.name.eq_ignore_ascii_case(req) || e.fn_name.eq_ignore_ascii_case(req))
    {
        return Ok(pos);
    }
    let names: Vec<String> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| format!("[{i}] {} ({})", e.name, e.fn_name))
        .collect();
    Err(format!(
        "preview entry `{req}` not found (available: {})",
        names.join(", ")
    ))
}

fn format_entry_status(entries: &[PreviewEntry], active_entry: usize) -> String {
    let Some(entry) = entries.get(active_entry) else {
        return String::new();
    };
    if entries.len() > 1 {
        format!("{} ({}/{})", entry.name, active_entry + 1, entries.len())
    } else {
        entry.name.clone()
    }
}

#[allow(clippy::too_many_arguments)]
fn build_guest(
    mirx_bytes: &[u8],
    extensions: &[PathBuf],
    entries: &[PreviewEntry],
    assets: &[AssetEntry],
    view_mode: ViewMode,
    active_entry: usize,
    asset_overview: bool,
    embedded_asset_chrome: bool,
    asset_control: AssetCanvasControl,
    width: u16,
    height: u16,
    format: PreviewColorFormat,
    physical: PhysicalDisplaySpec,
    theme: PreviewTheme,
    locale: Option<&str>,
    extra_fonts: &[PathBuf],
    strict_extensions: bool,
    flushed: GuestFlushDamage,
    #[cfg(feature = "audio")] audio: &super::audio::DesktopAudioController,
) -> Result<BuiltGuest, String> {
    let fonts = build_preview_font_manager(extra_fonts)?;

    if let ViewMode::Asset(asset_idx) = view_mode {
        let (app, meta) = build_asset_app(
            AssetBuildParams {
                mirx_bytes,
                assets,
                active_index: asset_idx,
                overview_open: asset_overview,
                width,
                height,
                format: format.color_format(),
                theme,
                embedded_chrome: embedded_asset_chrome,
                control: asset_control,
            },
            fonts,
            flushed,
        )?;
        return Ok(BuiltGuest {
            app,
            stubbed_extensions: Vec::new(),
            status_label: meta,
            active_module_id: None,
            guest_root: None,
            active_mount_id: None,
        });
    }

    let entry = entries
        .get(active_entry)
        .ok_or_else(|| "no previewable entry available".to_string())?;

    let mut stubbed_exts: Vec<StubbedExtension> = Vec::new();
    let mut stubbed_names = Vec::new();
    if !strict_extensions {
        let mut seen_ns = BTreeSet::new();
        for ext_path in extensions {
            let loaded = load_stubbed_extension(ext_path)?;
            if seen_ns.insert(loaded.namespace.clone()) {
                stubbed_names.push(loaded.namespace.clone());
                stubbed_exts.push(loaded);
            }
        }
    }

    let surface = new_guest_surface(width, height, format.color_format(), physical, flushed);
    let mut app = App::builder(surface)
        .fonts(fonts)
        .config(AppConfig::default().offscreen_pool_budget(4 * 1024 * 1024))
        .build();
    app.add_resource(MonoClock::manual(0));

    #[cfg(feature = "audio")]
    {
        app.add_plugin(mirui::app::plugins::AudioPlugin::new(
            audio.guest_sink(),
            super::audio::DesktopAudioController::empty_bank(),
        ));
    }

    match theme {
        PreviewTheme::Light => {
            let _ = app.set_theme(Theme::light());
        }
        PreviewTheme::Dark => {
            let _ = app.set_theme(Theme::dark());
        }
    }
    if let Some(tag) = locale
        && let Ok(parsed) = crate::pack::manifest::parse_locale(tag)
    {
        app.with_i18n(I18n::new(parsed));
    } else {
        app.with_i18n(I18n::new(Locale::EnUs));
    }

    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };
    let mut plugin = ModuleResourcesPlugin::new().with_verify_limits(limits);
    for stub in stubbed_exts {
        plugin = plugin
            .with_dynamic_native_api(stub.description, stub.handler)
            .with_host_reflector(stub.store);
    }
    app.add_plugin(plugin);

    let shared: SharedBytes = Rc::<[u8]>::from(mirx_bytes).into();
    let module = Module::from_mirx_with(shared, &limits)
        .map_err(|err| format!("failed to open module package: {err:?}"))?;
    let handle = app.load_module(&module).map_err(|err| {
        if strict_extensions {
            format!("failed to load module (strict extensions enabled): {err:?}")
        } else {
            format!("failed to load module: {err:?}")
        }
    })?;

    // Run explicit preview installer, or auto-run zero-arg/model-slot `#[install]`,
    // `#[system]`, and `#[timer]` exports so interactive modules work out of the box.
    if let Some(view) = module.view() {
        attach_scheduled_exports(&mut app, &handle, view, entry.install.as_deref())?;
    }

    let root = app.spawn_root().id();
    let mount_id = VmRuntime::mount(&mut app.world, root, handle.id(), &entry.fn_name, &[])
        .map_err(|err| format!("failed to mount preview `{}`: {err}", entry.fn_name))?;
    app.step();

    let status = format_entry_status(entries, active_entry);
    Ok(BuiltGuest {
        app,
        stubbed_extensions: stubbed_names,
        status_label: status,
        active_module_id: Some(handle.id()),
        guest_root: Some(root),
        active_mount_id: Some(mount_id),
    })
}

/// Pre-filter large preview captures (`> 260×220`) via 2×2 box averaging so
/// matrix card thumbnails preserve 1px strokes and legible text while cutting
/// thumbnail memory and blit cost by 4×.
fn downsample_matrix_thumbnail(
    mut w: u16,
    mut h: u16,
    mut src: AlignedBytes,
) -> (u16, u16, AlignedBytes) {
    while w > 260 || h > 220 {
        let nw = (w / 2).max(1);
        let nh = (h / 2).max(1);
        let Some(mut dst) = AlignedBytes::zeroed(usize::from(nw) * usize::from(nh) * 4, 16) else {
            break;
        };
        let s = src.as_slice();
        let d = dst.as_mut_slice();
        let sw = usize::from(w);
        let dw = usize::from(nw);
        for y in 0..usize::from(nh) {
            let sy0 = (y * 2).min(usize::from(h) - 1);
            let sy1 = (y * 2 + 1).min(usize::from(h) - 1);
            let row0 = sy0 * sw * 4;
            let row1 = sy1 * sw * 4;
            let drow = y * dw * 4;
            for x in 0..dw {
                let sx0 = (x * 2).min(sw - 1) * 4;
                let sx1 = (x * 2 + 1).min(sw - 1) * 4;
                let doff = drow + x * 4;
                for c in 0..4 {
                    let sum = u16::from(s[row0 + sx0 + c])
                        + u16::from(s[row0 + sx1 + c])
                        + u16::from(s[row1 + sx0 + c])
                        + u16::from(s[row1 + sx1 + c]);
                    d[doff + c] = ((sum + 2) / 4) as u8;
                }
            }
        }
        w = nw;
        h = nh;
        src = dst;
    }
    (w, h, src)
}

#[allow(clippy::too_many_arguments)]
fn build_matrix_runner(
    mirx_bytes: &[u8],
    extensions: &[PathBuf],
    width: u16,
    height: u16,
    format: PreviewColorFormat,
    physical: PhysicalDisplaySpec,
    theme: PreviewTheme,
    locale: Option<&str>,
    extra_fonts: &[PathBuf],
    strict_extensions: bool,
    explicit_install: Option<&str>,
) -> Result<(GuestApp, ModuleId, mirui::ecs::Entity), String> {
    let fonts = build_preview_font_manager(extra_fonts)?;
    let mut stubbed_exts: Vec<StubbedExtension> = Vec::new();
    if !strict_extensions {
        let mut seen_ns = BTreeSet::new();
        for ext_path in extensions {
            let loaded = load_stubbed_extension(ext_path)?;
            if seen_ns.insert(loaded.namespace.clone()) {
                stubbed_exts.push(loaded);
            }
        }
    }

    let flushed = Rc::new(Cell::new(PhysicalRect::EMPTY));
    let surface = new_guest_surface(width, height, format.color_format(), physical, flushed);
    let mut app = App::builder(surface)
        .fonts(fonts)
        .config(AppConfig::default().offscreen_pool_budget(2 * 1024 * 1024))
        .build();
    app.add_resource(MonoClock::manual(0));
    match theme {
        PreviewTheme::Light => {
            let _ = app.set_theme(Theme::light());
        }
        PreviewTheme::Dark => {
            let _ = app.set_theme(Theme::dark());
        }
    }
    if let Some(tag) = locale
        && let Ok(parsed) = crate::pack::manifest::parse_locale(tag)
    {
        app.with_i18n(I18n::new(parsed));
    } else {
        app.with_i18n(I18n::new(Locale::EnUs));
    }

    let limits = VerifyLimits {
        allowed_capabilities: CapabilityMask::ALL,
        ..VerifyLimits::default()
    };
    let mut plugin = ModuleResourcesPlugin::new().with_verify_limits(limits);
    for stub in stubbed_exts {
        plugin = plugin
            .with_dynamic_native_api(stub.description, stub.handler)
            .with_host_reflector(stub.store);
    }
    app.add_plugin(plugin);

    let shared: SharedBytes = Rc::<[u8]>::from(mirx_bytes).into();
    let module = Module::from_mirx_with(shared, &limits)
        .map_err(|err| format!("failed to open module package: {err:?}"))?;
    let handle = app
        .load_module(&module)
        .map_err(|err| format!("failed to load module: {err:?}"))?;
    if let Some(view) = module.view() {
        attach_scheduled_exports(&mut app, &handle, view, explicit_install)?;
    }
    let root = app.spawn_root().id();
    Ok((app, handle.id(), root))
}

fn install_exports_on_reload(
    app: &mut GuestApp,
    module_id: ModuleId,
    view: ModuleView<'_>,
    explicit_install: Option<&str>,
) -> Result<(), String> {
    if let Some(install_name) = explicit_install {
        app.install_module((module_id, install_name.to_string()))
            .map_err(|err| format!("preview installer `{install_name}` failed: {err:?}"))?;
        return Ok(());
    }
    for idx in 0..view.export_count() {
        let Some(export) = view.get_export(idx) else {
            continue;
        };
        if export.kind != ExportKind::Install {
            continue;
        }
        let Some(name) = view.get_str(export.name_str_idx) else {
            continue;
        };
        let Some(desc) = view.get_system(export.target_idx) else {
            continue;
        };
        let can_autobind = desc.init_param_types[..usize::from(desc.init_param_count)]
            .iter()
            .all(|&tag| tag == INIT_MODEL_SLOT);
        if can_autobind {
            let _ = app.install_module((module_id, name.to_string()));
        }
    }
    VmRuntime::install_scheduler_exports(app, module_id)
        .map_err(|err| format!("register scheduler exports: {err}"))?;
    Ok(())
}

fn attach_scheduled_exports(
    app: &mut GuestApp,
    handle: &mirvm::ModuleHandle,
    view: ModuleView<'_>,
    explicit_install: Option<&str>,
) -> Result<(), String> {
    if let Some(install_name) = explicit_install {
        app.install_module((handle.id(), install_name.to_string()))
            .map_err(|err| format!("preview installer `{install_name}` failed: {err:?}"))?;
        return Ok(());
    }

    for idx in 0..view.export_count() {
        let Some(export) = view.get_export(idx) else {
            continue;
        };
        if !matches!(
            export.kind,
            ExportKind::Install | ExportKind::System | ExportKind::Timer
        ) {
            continue;
        }
        let Some(name) = view.get_str(export.name_str_idx) else {
            continue;
        };
        let Some(desc) = view.get_system(export.target_idx) else {
            continue;
        };
        let can_autobind = desc.init_param_types[..usize::from(desc.init_param_count)]
            .iter()
            .all(|&tag| tag == INIT_MODEL_SLOT);
        if !can_autobind {
            continue;
        }
        match export.kind {
            ExportKind::Install => {
                let _ = app.install_module((handle.id(), name.to_string()));
            }
            ExportKind::System => {
                if let Ok(sys) = handle.system(name) {
                    app.add_system(sys);
                }
            }
            ExportKind::Timer => {
                if let Ok(timer) = handle.timer(name) {
                    app.add_timer(timer);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Build the preview `FontManager` stack:
/// user `--font` (highest priority) -> embedded `ui_geist.mirx` -> built-in `default.mirx` fallback.
pub(crate) fn build_preview_font_manager(extra_fonts: &[PathBuf]) -> Result<FontManager, String> {
    let limits = &PayloadLimits::HOST;
    let geist = Font::from_mirx_with("Geist Preview", 12, UI_GEIST_MIRX, limits)
        .map_err(|err| format!("failed to decode embedded Geist preview font: {err}"))?;

    let mut base_font = geist.clone();
    let mut loaded_extras = Vec::new();
    for path in extra_fonts {
        let bytes = std::fs::read(path)
            .map_err(|err| format!("failed to read `--font` `{}`: {err}", path.display()))?;
        let family = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("UserFont")
            .to_string();
        let font = Font::from_mirx_with(family, 12, bytes, limits)
            .map_err(|err| format!("invalid MIRX font `{}`: {err}", path.display()))?;
        loaded_extras.push(font);
    }

    if let Some(first_extra) = loaded_extras.first() {
        base_font = first_extra.clone();
    }

    let fonts = FontManager::new(MaxSize::Unbound, base_font.clone());
    fonts.add_static(FontToken::Heading, base_font.clone());
    fonts.add_static(FontToken::Mono, base_font);
    if !loaded_extras.is_empty() {
        fonts.add_static(FontToken::FALLBACK, geist);
    }
    Ok(fonts)
}

fn collect_sibling_rs(entry: &Path) -> Vec<PathBuf> {
    let mut out = vec![entry.to_path_buf()];
    let Some(dir) = entry.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return out;
    };
    let Ok(read) = std::fs::read_dir(dir) else {
        return out;
    };
    for item in read.flatten() {
        let path = item.path();
        if path.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("rs"))
        {
            out.push(path);
        }
    }
    out
}

fn dedup_paths(paths: &mut Vec<PathBuf>) {
    paths.sort();
    paths.dedup();
}
