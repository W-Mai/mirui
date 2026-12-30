//! Configuration and input-target sniffing for `mircc preview`.

use std::fmt;
use std::path::{Path, PathBuf};

use mirui::render::texture::ColorFormat;

/// Default logical viewport size when neither `--size` nor `#[preview(size)]` is specified.
pub const DEFAULT_LOGICAL_WIDTH: u16 = 480;
pub const DEFAULT_LOGICAL_HEIGHT: u16 = 320;

/// Built-in theme selection for the preview guest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PreviewTheme {
    Light,
    #[default]
    Dark,
}

impl PreviewTheme {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "light" => Ok(Self::Light),
            "dark" => Ok(Self::Dark),
            other => Err(format!(
                "invalid theme `{other}` (expected `light` or `dark`)"
            )),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub const fn toggle(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }
}

/// Guest framebuffer color format (for previewing MCU pixel formats & quantization).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PreviewColorFormat {
    #[default]
    Rgba8888,
    Bgra8888,
    Rgb888,
    Rgb565,
    Rgb565Swapped,
}

impl PreviewColorFormat {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "rgba8888" | "rgba" => Ok(Self::Rgba8888),
            "bgra8888" | "bgra" => Ok(Self::Bgra8888),
            "rgb888" | "rgb24" => Ok(Self::Rgb888),
            "rgb565" | "565" => Ok(Self::Rgb565),
            "rgb565-swapped" | "rgb565_swapped" | "rgb565-be" | "rgb565be" | "565be" => {
                Ok(Self::Rgb565Swapped)
            }
            other => Err(format!(
                "invalid color format `{other}` (expected `rgba8888`, `bgra8888`, `rgb888`, `rgb565`, or `rgb565-swapped`)"
            )),
        }
    }

    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Rgba8888),
            1 => Some(Self::Bgra8888),
            2 => Some(Self::Rgb888),
            3 => Some(Self::Rgb565),
            4 => Some(Self::Rgb565Swapped),
            _ => None,
        }
    }

    #[cfg(feature = "live")]
    pub const fn from_wire(fmt: mirui_live::wire::WireColorFormat) -> Self {
        match fmt {
            mirui_live::wire::WireColorFormat::Rgba8888 => Self::Rgba8888,
            mirui_live::wire::WireColorFormat::Bgra8888 => Self::Bgra8888,
            mirui_live::wire::WireColorFormat::Rgb888 => Self::Rgb888,
            mirui_live::wire::WireColorFormat::Rgb565 => Self::Rgb565,
            mirui_live::wire::WireColorFormat::Rgb565Swapped => Self::Rgb565Swapped,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rgba8888 => "RGBA8888",
            Self::Bgra8888 => "BGRA8888",
            Self::Rgb888 => "RGB888",
            Self::Rgb565 => "RGB565",
            Self::Rgb565Swapped => "RGB565-BE",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Rgba8888 => "RGBA",
            Self::Bgra8888 => "BGRA",
            Self::Rgb888 => "RGB888",
            Self::Rgb565 => "565",
            Self::Rgb565Swapped => "565-BE",
        }
    }

    pub const fn is_rgb565(self) -> bool {
        matches!(self, Self::Rgb565 | Self::Rgb565Swapped)
    }

    pub const fn cycle_next(self) -> Self {
        match self {
            Self::Rgba8888 => Self::Rgb888,
            Self::Rgb888 => Self::Rgb565,
            Self::Rgb565 => Self::Rgb565Swapped,
            Self::Rgb565Swapped => Self::Bgra8888,
            Self::Bgra8888 => Self::Rgba8888,
        }
    }

    pub const fn color_format(self) -> ColorFormat {
        match self {
            Self::Rgba8888 => ColorFormat::RGBA8888,
            Self::Bgra8888 => ColorFormat::BGRA8888,
            Self::Rgb888 => ColorFormat::RGB888,
            Self::Rgb565 => ColorFormat::RGB565,
            Self::Rgb565Swapped => ColorFormat::RGB565Swapped,
        }
    }
}

/// Physical display geometry and HiDPI parameters simulated by the preview Guest surface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhysicalDisplaySpec {
    /// Display scale factor in Q8.8 fixed point (`0` = default `1.0x`, `512` = `2.0x`).
    pub scale_q8: u16,
    /// Physical cover-glass corner radius in logical pixels (`0` = sharp rect).
    pub screen_radius: u16,
    /// Physical straight-edge glass occlusion insets `[top, right, bottom, left]`.
    pub screen_insets: [u16; 4],
    /// Optional explicit safe-area override (`None` = auto-derive via `DisplayContour`).
    pub safe_insets: Option<[u16; 4]>,
}

impl PhysicalDisplaySpec {
    pub const fn effective_scale_q8(self) -> u16 {
        if self.scale_q8 > 0 {
            self.scale_q8
        } else {
            256
        }
    }

    pub fn scale_fixed(self) -> mirui::types::Fixed {
        mirui::types::Fixed::from_bits(i32::from(self.effective_scale_q8()))
    }

    pub fn dpr_f32(self) -> f32 {
        f32::from(self.effective_scale_q8()) / 256.0
    }

    pub fn dpr_label(self) -> String {
        let q8 = self.effective_scale_q8();
        if (q8 & 0xFF) == 0 {
            format!("{}x", q8 >> 8)
        } else if (q8 & 0x7F) == 0 {
            format!("{:.1}x", f32::from(q8) / 256.0)
        } else {
            format!("{:.2}x", f32::from(q8) / 256.0)
        }
    }

    pub fn physical_size(self, logical_w: u16, logical_h: u16) -> (u16, u16) {
        let scale = self.scale_fixed();
        let pw = (mirui::types::Fixed::from_int(i32::from(logical_w.max(1))) * scale)
            .round()
            .to_int()
            .clamp(1, i32::from(u16::MAX)) as u16;
        let ph = (mirui::types::Fixed::from_int(i32::from(logical_h.max(1))) * scale)
            .round()
            .to_int()
            .clamp(1, i32::from(u16::MAX)) as u16;
        (pw, ph)
    }

    pub const fn has_physical_clip(self) -> bool {
        self.screen_radius > 0
            || self.screen_insets[0] > 0
            || self.screen_insets[1] > 0
            || self.screen_insets[2] > 0
            || self.screen_insets[3] > 0
    }
}

/// Parse a HiDPI scale factor string (e.g. `2`, `2.0`, `1.5`, `2x`) into Q8.8 fixed point.
pub fn parse_dpr_q8(raw: &str) -> Result<u16, String> {
    let cleaned = raw.trim().trim_end_matches(['x', 'X']);
    let value: f64 = cleaned
        .parse()
        .map_err(|_| format!("invalid `--dpr` `{raw}` (expected number in `0.25..=8.0`)"))?;
    if !value.is_finite() || !(0.25..=8.0).contains(&value) {
        return Err(format!(
            "`--dpr` `{raw}` out of range (expected `0.25..=8.0`)"
        ));
    }
    let q8 = (value * 256.0).round() as u16;
    Ok(q8.clamp(64, 2048))
}

/// Parse logical insets (`N`, `V,H`, or `T,R,B,L`) into `[top, right, bottom, left]`.
pub fn parse_insets(raw: &str) -> Result<[u16; 4], String> {
    let parts: Vec<&str> = raw
        .split([',', '/', ' '])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    let parse_one = |s: &str| {
        s.parse::<u16>()
            .map_err(|_| format!("invalid inset value `{s}` in `{raw}`"))
    };
    match parts.as_slice() {
        [a] => {
            let v = parse_one(a)?;
            Ok([v, v, v, v])
        }
        [v, h] => {
            let vv = parse_one(v)?;
            let hh = parse_one(h)?;
            Ok([vv, hh, vv, hh])
        }
        [t, r, b, l] => Ok([parse_one(t)?, parse_one(r)?, parse_one(b)?, parse_one(l)?]),
        _ => Err(format!(
            "invalid insets `{raw}` (expected `N`, `V,H`, or `T,R,B,L`)"
        )),
    }
}

/// Primary asset kind inside a `.mirx` container, aligned with `mirx::ChunkType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssetKind {
    Image,
    Frames,
    Vector,
    Font,
    Meta,
    Extension,
}

impl AssetKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Image => "IMAGE",
            Self::Frames => "FRAMES",
            Self::Vector => "VECTOR",
            Self::Font => "FONT",
            Self::Meta => "META",
            Self::Extension => "EXT",
        }
    }
}

impl fmt::Display for AssetKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Resolved input kind detected from the path and file header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewTarget {
    /// Dynamic Rust UI module (`.rs` file).
    RustSource(PathBuf),
    /// Declarative `mirvm.toml` manifest (either direct path or resolved from a directory).
    Manifest(PathBuf),
    /// Raw `MRVM` bytecode file.
    Mrvm(PathBuf),
    /// `.mirx` package containing a `MODULE` chunk (may also contain embedded assets).
    MirxModule(PathBuf),
    /// Pure-asset `.mirx` container (no `MODULE` chunk; Flat or Chunk layout).
    MirxAsset { path: PathBuf, kind: AssetKind },
    /// Live connected `mirui-live` hardware target (MRVM or AOT) with no local input file.
    LiveDevice { label: String },
}

impl PreviewTarget {
    /// Auto-sniff the input path into a concrete [`PreviewTarget`].
    pub fn detect(input: &Path) -> Result<Self, String> {
        if !input.exists() {
            return Err(format!("input path `{}` does not exist", input.display()));
        }
        if input.is_dir() {
            let manifest = input.join("mirvm.toml");
            if manifest.is_file() {
                return Ok(Self::Manifest(manifest));
            }
            return Err(format!(
                "directory `{}` does not contain a `mirvm.toml` manifest",
                input.display()
            ));
        }

        let file_name = input
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if file_name.eq_ignore_ascii_case("mirvm.toml") || has_ext_ci(input, "toml") {
            return Ok(Self::Manifest(input.to_path_buf()));
        }
        if has_ext_ci(input, "rs") {
            return Ok(Self::RustSource(input.to_path_buf()));
        }

        let bytes = std::fs::read(input)
            .map_err(|err| format!("failed to read `{}`: {err}", input.display()))?;
        if bytes.starts_with(b"MRVM") || has_ext_ci(input, "mrvm") {
            return Ok(Self::Mrvm(input.to_path_buf()));
        }
        if bytes.starts_with(b"MIRX") || has_ext_ci(input, "mirx") {
            return sniff_mirx_target(input, &bytes);
        }

        Err(format!(
            "unsupported preview input `{}` (expected `.rs`, `mirvm.toml`, directory, `.mrvm`, or `.mirx`)",
            input.display()
        ))
    }

    pub fn path(&self) -> &Path {
        match self {
            Self::RustSource(p)
            | Self::Manifest(p)
            | Self::Mrvm(p)
            | Self::MirxModule(p)
            | Self::MirxAsset { path: p, .. } => p,
            Self::LiveDevice { .. } => Path::new(""),
        }
    }

    pub fn is_live_device(&self) -> bool {
        matches!(self, Self::LiveDevice { .. })
    }

    /// Whether this target supports source hot-reloading by default.
    pub const fn is_watchable(&self) -> bool {
        matches!(self, Self::RustSource(_) | Self::Manifest(_))
    }
}

fn sniff_mirx_target(path: &Path, bytes: &[u8]) -> Result<PreviewTarget, String> {
    let reader = super::assets::open_host_mirx(bytes)
        .map_err(|err| format!("invalid MIRX container `{}`: {err}", path.display()))?;
    if reader.flat_image().is_some() {
        return Ok(PreviewTarget::MirxAsset {
            path: path.to_path_buf(),
            kind: AssetKind::Image,
        });
    }
    let has_module = reader
        .chunks()
        .any(|c| c.chunk_type() == mirx::ChunkType::MODULE);
    if has_module {
        return Ok(PreviewTarget::MirxModule(path.to_path_buf()));
    }
    let primary_type = reader
        .primary()
        .map(|c| c.chunk_type())
        .or_else(|| reader.chunks().next().map(|c| c.chunk_type()));
    let kind = match primary_type {
        Some(t) if t == mirx::ChunkType::IMAGE => AssetKind::Image,
        Some(t) if t == mirx::ChunkType::FRAMES => AssetKind::Frames,
        Some(t) if t == mirx::ChunkType::VECTOR => AssetKind::Vector,
        Some(t) if t == mirx::ChunkType::FONT => AssetKind::Font,
        Some(t) if t == mirx::ChunkType::META => AssetKind::Meta,
        Some(_) => AssetKind::Extension,
        None => {
            return Err(format!(
                "MIRX container `{}` contains no chunks",
                path.display()
            ));
        }
    };
    Ok(PreviewTarget::MirxAsset {
        path: path.to_path_buf(),
        kind,
    })
}

fn has_ext_ci(path: &Path, ext: &str) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// Parse a `WxH` logical viewport dimension string (e.g. `240x320`).
pub fn parse_size(raw: &str) -> Result<(u16, u16), String> {
    let cleaned = raw.trim();
    let Some((w_str, h_str)) = cleaned
        .split_once('x')
        .or_else(|| cleaned.split_once('X'))
        .or_else(|| cleaned.split_once('×'))
    else {
        return Err(format!("expected `<W>x<H>` (e.g. `240x320`), got `{raw}`"));
    };
    let w = w_str
        .trim()
        .parse::<u16>()
        .map_err(|_| format!("invalid width `{w_str}` in `{raw}`"))?;
    let h = h_str
        .trim()
        .parse::<u16>()
        .map_err(|_| format!("invalid height `{h_str}` in `{raw}`"))?;
    if w == 0 || h == 0 {
        return Err(format!("dimensions must be nonzero, got `{raw}`"));
    }
    Ok((w, h))
}

/// Chainable miruistic configuration for [`super::PreviewSession`] and [`super::run_preview`].
#[derive(Clone, Debug)]
pub struct PreviewConfig {
    pub input: PathBuf,
    pub entry: Option<String>,
    pub size: Option<(u16, u16)>,
    pub scale: Option<u8>,
    pub dpr_q8: Option<u16>,
    pub screen_radius: Option<u16>,
    pub screen_insets: Option<[u16; 4]>,
    pub safe_insets: Option<[u16; 4]>,
    pub theme: Option<PreviewTheme>,
    pub locale: Option<String>,
    pub format: PreviewColorFormat,
    pub format_override: bool,
    pub mask_corners: bool,
    pub device: Option<String>,
    pub bridge: Option<String>,
    pub device_timeout_ms: u64,
    pub fonts: Vec<PathBuf>,
    pub extensions: Vec<PathBuf>,
    pub strict_extensions: bool,
    pub asset: Option<String>,
    pub watch: bool,
    pub hud: bool,
    pub snapshot: Option<PathBuf>,
    pub at_ms: u32,
    pub icu_bin: Option<PathBuf>,
    pub cache_dir: Option<PathBuf>,
    pub offline: bool,
}

impl PreviewConfig {
    /// Create a preview configuration targeting `input` with zero artificial restrictions:
    /// resizable window, hot-reload enabled, HUD shown, custom extensions auto-stubbed.
    pub fn new(input: impl Into<PathBuf>) -> Self {
        Self {
            input: input.into(),
            entry: None,
            size: None,
            scale: None,
            dpr_q8: None,
            screen_radius: None,
            screen_insets: None,
            safe_insets: None,
            theme: None,
            locale: None,
            format: PreviewColorFormat::Rgba8888,
            format_override: false,
            mask_corners: false,
            device: None,
            bridge: None,
            device_timeout_ms: 4000,
            fonts: Vec::new(),
            extensions: Vec::new(),
            strict_extensions: false,
            asset: None,
            watch: true,
            hud: true,
            snapshot: None,
            at_ms: 0,
            icu_bin: None,
            cache_dir: None,
            offline: false,
        }
    }

    /// Create a live hardware mirror configuration with no local source input (`mircc preview --device`).
    pub fn live_device(device: impl Into<String>) -> Self {
        let mut cfg = Self::new(PathBuf::new());
        cfg.device = Some(device.into());
        cfg.watch = false;
        cfg
    }

    pub fn with_entry(mut self, entry: impl Into<String>) -> Self {
        self.entry = Some(entry.into());
        self
    }

    pub const fn with_size(mut self, width: u16, height: u16) -> Self {
        self.size = Some((width, height));
        self
    }

    pub const fn with_scale(mut self, scale: u8) -> Self {
        self.scale = Some(if scale == 0 { 1 } else { scale });
        self
    }

    pub const fn with_dpr_q8(mut self, scale_q8: u16) -> Self {
        self.dpr_q8 = Some(if scale_q8 == 0 { 256 } else { scale_q8 });
        self
    }

    pub const fn with_screen_radius(mut self, radius: u16) -> Self {
        self.screen_radius = Some(radius);
        self
    }

    pub const fn with_screen_insets(mut self, insets: [u16; 4]) -> Self {
        self.screen_insets = Some(insets);
        self
    }

    pub const fn with_safe_insets(mut self, insets: [u16; 4]) -> Self {
        self.safe_insets = Some(insets);
        self
    }

    pub const fn with_theme(mut self, theme: PreviewTheme) -> Self {
        self.theme = Some(theme);
        self
    }

    pub fn with_locale(mut self, locale: impl Into<String>) -> Self {
        self.locale = Some(locale.into());
        self
    }

    pub const fn with_format(mut self, format: PreviewColorFormat) -> Self {
        self.format = format;
        self.format_override = true;
        self
    }

    pub const fn with_mask_corners(mut self, mask: bool) -> Self {
        self.mask_corners = mask;
        self
    }

    pub fn with_device(mut self, device: impl Into<String>) -> Self {
        self.device = Some(device.into());
        self
    }

    pub fn with_bridge(mut self, bridge: impl Into<String>) -> Self {
        self.bridge = Some(bridge.into());
        self
    }

    pub fn with_font(mut self, path: impl Into<PathBuf>) -> Self {
        self.fonts.push(path.into());
        self
    }

    pub fn with_extension(mut self, path: impl Into<PathBuf>) -> Self {
        self.extensions.push(path.into());
        self
    }

    pub const fn with_strict_extensions(mut self, strict: bool) -> Self {
        self.strict_extensions = strict;
        self
    }

    pub fn with_asset(mut self, name: impl Into<String>) -> Self {
        self.asset = Some(name.into());
        self
    }

    pub const fn with_watch(mut self, watch: bool) -> Self {
        self.watch = watch;
        self
    }

    pub const fn with_hud(mut self, hud: bool) -> Self {
        self.hud = hud;
        self
    }

    pub fn with_snapshot(mut self, path: impl Into<PathBuf>) -> Self {
        self.snapshot = Some(path.into());
        self
    }

    pub const fn with_at_ms(mut self, ms: u32) -> Self {
        self.at_ms = ms;
        self
    }
}
