//! Headless preview harness, metadata descriptors, and optional native discovery registry.
//!
//! Used by `#[preview]` companion modules for unit tests, visual snapshots, and native preview hosts.

use core::ops::{Deref, DerefMut};

use crate::app::{App, HeadlessFlush, SwRendererFactory};
use crate::core::i18n::Locale;
use crate::ecs::{Entity, MonoClock};
use crate::render::texture::ColorFormat;
use crate::surface::SafeAreaInsets;
use crate::surface::framebuf::FramebufSurface;
use crate::types::Fixed;

/// Static metadata declared by a `#[preview(...)]` attribute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewSpec {
    /// Rust function name that declared this preview.
    pub fn_name: &'static str,
    /// Human-readable display title (defaults to `fn_name`).
    pub name: &'static str,
    /// Logical viewport width in pixels.
    pub width: u16,
    /// Logical viewport height in pixels.
    pub height: u16,
    /// Optional theme id (e.g. `"light"`, `"dark"`, or a theme registered in `install`).
    pub theme: Option<&'static str>,
    /// Optional BCP-47 locale tag (e.g. `"en-US"`, `"zh-CN"`).
    pub locale: Option<&'static str>,
    /// Optional HiDPI scale in Q8.8 fixed point (`0` = default `1.0x`, `512` = `2.0x`).
    pub scale_q8: u16,
    /// Physical glass corner radius in logical pixels (`0` = sharp rectangle).
    pub screen_radius: u16,
    /// Physical straight-edge screen occlusion insets `[top, right, bottom, left]`.
    pub screen_insets: [u16; 4],
    /// Optional explicit safe-area override (`None` = auto-derive via `DisplayContour`).
    pub safe_insets: Option<[u16; 4]>,
    /// Optional target framebuffer pixel format (`None` = `RGBA8888`).
    pub format: Option<ColorFormat>,
}

/// Headless application configured from a [`PreviewSpec`].
///
/// Derefs directly to [`App`] so every existing method (`step`, `render`,
/// `snapshot`, `find_by_id`, `rect_of`, `text_of`, `advance_ms`, `send_input`,
/// `run_timeline`, `resize`, `set_theme`, `set_locale`, …) works directly by composition.
pub struct PreviewApp {
    app: App<FramebufSurface<HeadlessFlush>, SwRendererFactory>,
    spec: &'static PreviewSpec,
    root: Entity,
}

impl PreviewApp {
    /// Construct a configured headless preview shell before mounting the widget tree.
    pub fn new(spec: &'static PreviewSpec) -> Self {
        let scale = if spec.scale_q8 > 0 {
            Fixed::from_bits(i32::from(spec.scale_q8))
        } else {
            Fixed::ONE
        };
        let phys_w = (Fixed::from_int(i32::from(spec.width.max(1))) * scale)
            .round()
            .to_int()
            .clamp(1, i32::from(u16::MAX)) as u16;
        let phys_h = (Fixed::from_int(i32::from(spec.height.max(1))) * scale)
            .round()
            .to_int()
            .clamp(1, i32::from(u16::MAX)) as u16;
        let mut builder = FramebufSurface::builder(phys_w, phys_h, (|_, _| {}) as HeadlessFlush)
            .headless(true)
            .scale(scale)
            .format(spec.format.unwrap_or(ColorFormat::RGBA8888))
            .screen_radius(Fixed::from_int(i32::from(spec.screen_radius)))
            .screen_insets(SafeAreaInsets {
                top: Fixed::from_int(i32::from(spec.screen_insets[0])),
                right: Fixed::from_int(i32::from(spec.screen_insets[1])),
                bottom: Fixed::from_int(i32::from(spec.screen_insets[2])),
                left: Fixed::from_int(i32::from(spec.screen_insets[3])),
            });
        if let Some(safe) = spec.safe_insets {
            builder = builder.safe_area_insets(SafeAreaInsets {
                top: Fixed::from_int(i32::from(safe[0])),
                right: Fixed::from_int(i32::from(safe[1])),
                bottom: Fixed::from_int(i32::from(safe[2])),
                left: Fixed::from_int(i32::from(safe[3])),
            });
        }
        let surface = builder.build();
        let mut app = App::builder(surface).without_clock().build();
        app.add_resource(MonoClock::manual(0));
        let root = app.spawn_root().id();
        Self { app, spec, root }
    }

    /// Apply `theme` and `locale` from `spec` (called after any `install` hook so custom
    /// themes or translations registered by `install` are visible).
    pub fn apply_spec(&mut self) {
        if let Some(theme) = self.spec.theme
            && let Err(error) = self.app.set_theme(theme)
        {
            crate::warn!(
                target: "mirui::preview",
                "preview `{}` theme `{}` not found: {:?}",
                self.spec.name,
                theme,
                error
            );
        }
        if let Some(tag) = self.spec.locale {
            let locale = Locale::from_tag(tag).unwrap_or(Locale::Custom(tag));
            self.app.set_locale(locale);
        }
    }

    /// Metadata descriptor used to construct this preview.
    pub const fn spec(&self) -> &'static PreviewSpec {
        self.spec
    }

    /// Root container entity spawned for this preview.
    pub const fn root(&self) -> Entity {
        self.root
    }

    /// Unwrap the underlying headless [`App`].
    pub fn into_app(self) -> App<FramebufSurface<HeadlessFlush>, SwRendererFactory> {
        self.app
    }
}

impl Deref for PreviewApp {
    type Target = App<FramebufSurface<HeadlessFlush>, SwRendererFactory>;

    fn deref(&self) -> &Self::Target {
        &self.app
    }
}

impl DerefMut for PreviewApp {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.app
    }
}

/// Entry registered into the native `preview-registry` distributed slice.
#[derive(Clone, Copy)]
pub struct PreviewEntry {
    pub spec: &'static PreviewSpec,
    pub build: fn() -> PreviewApp,
}

#[cfg(all(feature = "preview-registry", not(target_arch = "wasm32")))]
#[doc(hidden)]
pub use linkme as __linkme;

/// Link-time distributed slice collecting every zero-argument `#[preview]` across linked crates.
#[cfg(all(feature = "preview-registry", not(target_arch = "wasm32")))]
#[linkme::distributed_slice]
pub static REGISTRY: [PreviewEntry] = [..];

/// Enumerate all native previews registered at link time.
#[cfg(all(feature = "preview-registry", not(target_arch = "wasm32")))]
pub fn all() -> &'static [PreviewEntry] {
    &REGISTRY
}

/// Look up a registered native preview by display `name` or `fn_name`.
#[cfg(all(feature = "preview-registry", not(target_arch = "wasm32")))]
pub fn find(name: &str) -> Option<&'static PreviewEntry> {
    REGISTRY
        .iter()
        .find(|entry| entry.spec.name == name || entry.spec.fn_name == name)
}

/// Summary of pixel differences between two RGBA8888 snapshots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelDiff {
    pub differing_pixels: usize,
    pub total_pixels: usize,
    pub max_channel_delta: u8,
}

/// Compare two RGBA8888 [`Texture`][crate::render::texture::Texture] snapshots pixel-by-pixel
/// without allocating.
pub fn diff_textures(
    a: &crate::render::texture::Texture<'_>,
    b: &crate::render::texture::Texture<'_>,
) -> Result<PixelDiff, &'static str> {
    use crate::render::texture::ColorFormat;

    let pa = a
        .read_pixels()
        .map_err(|_| "failed to read first texture")?;
    let pb = b
        .read_pixels()
        .map_err(|_| "failed to read second texture")?;
    if pa.direct_format() != Some(ColorFormat::RGBA8888)
        || pb.direct_format() != Some(ColorFormat::RGBA8888)
    {
        return Err("diff_textures requires RGBA8888 textures");
    }
    if pa.width() != pb.width() || pa.height() != pb.height() {
        return Err("texture dimensions do not match");
    }
    let w = usize::from(pa.width());
    let h = usize::from(pa.height());
    let row_bytes = w * 4;
    let sa = pa.stride();
    let sb = pb.stride();
    let ba = pa.bytes();
    let bb = pb.bytes();

    let mut differing_pixels = 0usize;
    let mut max_channel_delta = 0u8;
    for y in 0..h {
        let ra = &ba[y * sa..y * sa + row_bytes];
        let rb = &bb[y * sb..y * sb + row_bytes];
        for (ca, cb) in ra.chunks_exact(4).zip(rb.chunks_exact(4)) {
            let mut pixel_diff = 0u8;
            for ch in 0..4 {
                let delta = ca[ch].abs_diff(cb[ch]);
                if delta > pixel_diff {
                    pixel_diff = delta;
                }
            }
            if pixel_diff > 0 {
                differing_pixels += 1;
                if pixel_diff > max_channel_delta {
                    max_channel_delta = pixel_diff;
                }
            }
        }
    }

    Ok(PixelDiff {
        differing_pixels,
        total_pixels: w * h,
        max_channel_delta,
    })
}

/// Write a [`Texture`][crate::render::texture::Texture] (direct-pixel `RGBA8888`,
/// `BGRA8888`, `RGB888`, `RGB565`, `RGB565Swapped`, or palette-indexed `I1`/`I2`/`I4`/`I8`)
/// to disk as an RGBA8888 PNG file without requiring external image encoder dependencies.
#[cfg(feature = "std")]
pub fn save_png(
    path: impl AsRef<std::path::Path>,
    texture: &crate::render::texture::Texture<'_>,
) -> std::io::Result<()> {
    use crate::render::texture::{ColorFormat, Region, Texture};
    use std::io::{Error, ErrorKind, Write};

    let pixels = texture
        .read_pixels()
        .map_err(|_| Error::new(ErrorKind::InvalidData, "texture pixels unreadable"))?;
    let width = u32::from(pixels.width());
    let height = u32::from(pixels.height());
    let row_bytes = width as usize * 4;

    // Build filtered scanlines (filter type 0 = None per row) in RGBA8888.
    // Leaving byte 0 of every `1 + row_bytes` stride zeroed lets `copy_region_from`
    // convert any direct or indexed texture directly into the PNG scanlines.
    let stride = 1 + row_bytes;
    let mut raw = alloc::vec![0u8; stride * height as usize];
    if width > 0 && height > 0 {
        let mut dst = Texture::new(
            &mut raw[1..],
            pixels.width(),
            pixels.height(),
            ColorFormat::RGBA8888,
        )
        .and_then(|tex| tex.with_stride(stride))
        .map_err(|_| Error::new(ErrorKind::InvalidData, "invalid PNG target texture"))?;
        let region = Region::new(0, 0, width, height)
            .map_err(|_| Error::new(ErrorKind::InvalidData, "invalid PNG source region"))?;
        dst.pixels_mut()
            .and_then(|mut out| out.copy_region_from(&pixels, region, [0, 0]))
            .map_err(|_| Error::new(ErrorKind::InvalidData, "failed to copy PNG pixels"))?;
    }

    // Wrap raw scanlines in an uncompressed (stored) zlib stream.
    let mut zlib = alloc::vec::Vec::with_capacity(raw.len() + (raw.len() / 65535 + 1) * 5 + 6);
    zlib.push(0x78); // CMF: deflate, 32K window
    zlib.push(0x01); // FLG: no dict, check bits valid (0x7801 % 31 == 0)
    let mut pos = 0usize;
    while pos < raw.len() {
        let chunk_len = (raw.len() - pos).min(65535);
        let is_final = pos + chunk_len == raw.len();
        zlib.push(u8::from(is_final));
        let len_u16 = chunk_len as u16;
        zlib.extend_from_slice(&len_u16.to_le_bytes());
        zlib.extend_from_slice(&(!len_u16).to_le_bytes());
        zlib.extend_from_slice(&raw[pos..pos + chunk_len]);
        pos += chunk_len;
    }
    if raw.is_empty() {
        zlib.extend_from_slice(&[0x01, 0x00, 0x00, 0xFF, 0xFF]);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let path = path.as_ref();
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
    out.write_all(&[137, 80, 78, 71, 13, 10, 26, 10])?;

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // RGBA
    ihdr[10] = 0; // compression
    ihdr[11] = 0; // filter
    ihdr[12] = 0; // interlace
    write_png_chunk(&mut out, *b"IHDR", &ihdr)?;
    write_png_chunk(&mut out, *b"IDAT", &zlib)?;
    write_png_chunk(&mut out, *b"IEND", &[])?;
    out.flush()
}

#[cfg(feature = "std")]
fn write_png_chunk(
    out: &mut impl std::io::Write,
    kind: [u8; 4],
    data: &[u8],
) -> std::io::Result<()> {
    out.write_all(&(data.len() as u32).to_be_bytes())?;
    out.write_all(&kind)?;
    out.write_all(data)?;
    let crc = crc32_png(&kind, data);
    out.write_all(&crc.to_be_bytes())
}

#[cfg(feature = "std")]
fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + u32::from(byte)) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

#[cfg(feature = "std")]
fn crc32_png(kind: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in kind.iter().chain(data.iter()) {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[cfg(all(test, feature = "std"))]
#[path = "../../tests/unit/preview/save_png_tests.rs"]
mod save_png_tests;
