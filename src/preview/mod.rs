//! Headless preview harness, metadata descriptors, and optional native discovery registry.
//!
//! Used by `#[preview]` companion modules for unit tests, visual snapshots, and native preview hosts.

use core::ops::{Deref, DerefMut};

use crate::app::{App, HeadlessFlush, SwRendererFactory};
use crate::core::i18n::Locale;
use crate::ecs::{Entity, MonoClock};
use crate::surface::framebuf::FramebufSurface;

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
        let mut app = App::headless(spec.width, spec.height);
        app.add_resource(MonoClock::manual(0));
        app.with_default_systems();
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
    use crate::render::texture::ColorFormat;
    use std::io::{Error, ErrorKind, Write};

    let pixels = texture
        .read_pixels()
        .map_err(|_| Error::new(ErrorKind::InvalidData, "texture pixels unreadable"))?;
    let width = u32::from(pixels.width());
    let height = u32::from(pixels.height());
    let row_bytes = width as usize * 4;

    // Build filtered scanlines (filter type 0 = None per row) in RGBA8888.
    let raw_len = (1 + row_bytes) * height as usize;
    let mut raw = alloc::vec::Vec::with_capacity(raw_len);
    if let Some(format) = pixels.direct_format() {
        let stride = pixels.stride();
        let bytes = pixels.bytes();
        for y in 0..height as usize {
            raw.push(0u8);
            let row = &bytes[y * stride..];
            match format {
                ColorFormat::RGBA8888 => {
                    raw.extend_from_slice(&row[..row_bytes]);
                }
                ColorFormat::BGRA8888 => {
                    for px in row[..row_bytes].chunks_exact(4) {
                        raw.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                    }
                }
                ColorFormat::RGB888 => {
                    for px in row[..width as usize * 3].chunks_exact(3) {
                        raw.extend_from_slice(&[px[0], px[1], px[2], 255]);
                    }
                }
                ColorFormat::RGB565 | ColorFormat::RGB565Swapped => {
                    for px in row[..width as usize * 2].chunks_exact(2) {
                        let word = if format == ColorFormat::RGB565 {
                            u16::from_le_bytes([px[0], px[1]])
                        } else {
                            u16::from_be_bytes([px[0], px[1]])
                        };
                        let r = (word >> 11) as u8;
                        let g = ((word >> 5) & 0x3f) as u8;
                        let b = (word & 0x1f) as u8;
                        raw.extend_from_slice(&[
                            (r << 3) | (r >> 2),
                            (g << 2) | (g >> 4),
                            (b << 3) | (b >> 2),
                            255,
                        ]);
                    }
                }
            }
        }
    } else {
        for y in 0..height as i32 {
            raw.push(0u8);
            for x in 0..width as i32 {
                let c = pixels.get_pixel(x, y);
                raw.extend_from_slice(&[c.r, c.g, c.b, c.a]);
            }
        }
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
mod save_png_tests {
    use super::save_png;
    use crate::render::texture::{ColorFormat, Texture};

    #[test]
    fn save_png_supports_rgb565_and_rgba8888() {
        let dir = std::env::temp_dir().join(format!("mirui-save-png-test-{}", std::process::id()));
        let path_565 = dir.join("rgb565.png");
        let path_rgba = dir.join("rgba.png");

        let mut buf_565 = alloc::vec![0u8; 4 * 2 * 2];
        buf_565[0..2].copy_from_slice(&0xF800u16.to_le_bytes()); // red
        buf_565[2..4].copy_from_slice(&0x07E0u16.to_le_bytes()); // green
        buf_565[4..6].copy_from_slice(&0x001Fu16.to_le_bytes()); // blue
        let tex_565 = Texture::new(&mut buf_565, 4, 2, ColorFormat::RGB565).unwrap();
        save_png(&path_565, &tex_565).expect("save_png rgb565");
        let bytes = std::fs::read(&path_565).unwrap();
        assert_eq!(&bytes[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);

        let mut buf_rgba = alloc::vec![0xFFu8; 4 * 2 * 4];
        let tex_rgba = Texture::new(&mut buf_rgba, 4, 2, ColorFormat::RGBA8888).unwrap();
        save_png(&path_rgba, &tex_rgba).expect("save_png rgba8888");
        let bytes_rgba = std::fs::read(&path_rgba).unwrap();
        assert_eq!(&bytes_rgba[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
