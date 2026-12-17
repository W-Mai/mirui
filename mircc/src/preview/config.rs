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

/// Guest framebuffer color format (for previewing 16-bit MCU quantization).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PreviewColorFormat {
    #[default]
    Rgba8888,
    Rgb565,
}

impl PreviewColorFormat {
    pub fn parse(raw: &str) -> Result<Self, String> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "rgba8888" | "rgba" => Ok(Self::Rgba8888),
            "rgb565" | "565" => Ok(Self::Rgb565),
            other => Err(format!(
                "invalid color format `{other}` (expected `rgba8888` or `rgb565`)"
            )),
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rgba8888 => "RGBA8888",
            Self::Rgb565 => "RGB565",
        }
    }

    pub const fn color_format(self) -> ColorFormat {
        match self {
            Self::Rgba8888 => ColorFormat::RGBA8888,
            Self::Rgb565 => ColorFormat::RGB565,
        }
    }
}

/// Primary asset kind inside a `.mirx` container, aligned with `mirx::ChunkType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssetKind {
    Image,
    Frames,
    Vector,
    Font,
}

impl AssetKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Image => "IMAGE",
            Self::Frames => "FRAMES",
            Self::Vector => "VECTOR",
            Self::Font => "FONT",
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
        }
    }

    /// Whether this target supports source hot-reloading by default.
    pub const fn is_watchable(&self) -> bool {
        matches!(self, Self::RustSource(_) | Self::Manifest(_))
    }
}

fn sniff_mirx_target(path: &Path, bytes: &[u8]) -> Result<PreviewTarget, String> {
    let reader = mirx::Reader::open(bytes)
        .map_err(|err| format!("invalid MIRX container `{}`: {err:?}", path.display()))?;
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
        .ok()
        .flatten()
        .map(|c| c.chunk_type())
        .or_else(|| reader.chunks().next().map(|c| c.chunk_type()));
    let kind = match primary_type {
        Some(t) if t == mirx::ChunkType::IMAGE => AssetKind::Image,
        Some(t) if t == mirx::ChunkType::FRAMES => AssetKind::Frames,
        Some(t) if t == mirx::ChunkType::VECTOR => AssetKind::Vector,
        Some(t) if t == mirx::ChunkType::FONT => AssetKind::Font,
        Some(other) => {
            return Err(format!(
                "MIRX container `{}` has no previewable MODULE/IMAGE/FRAMES/VECTOR/FONT chunk (found {other:?})",
                path.display()
            ));
        }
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
    pub theme: Option<PreviewTheme>,
    pub locale: Option<String>,
    pub format: PreviewColorFormat,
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
            theme: None,
            locale: None,
            format: PreviewColorFormat::Rgba8888,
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
