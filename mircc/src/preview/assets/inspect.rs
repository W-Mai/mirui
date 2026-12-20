//! Host-permissive MIRX container inspection and pluggable extension inspectors.
//!
//! Opens containers with [`mirx::reader::ReadOptions::host`] and
//! [`mirx::reader::ReadOptions::allow_unknown_critical`] so diagnostic tooling
//! and Studio preview never fail on >128 KiB payloads or custom `CRITICAL`
//! extension chunks.

use mirui::render::scene::Scene;
use mirx::meta::MetaValueRef;
use mirx::reader::{PayloadLimits, ReadOptions};
use mirx::{ChunkRef, ChunkType, Reader};

use super::format_bytes;

/// Open any MIRX container with host limits while permitting unknown `CRITICAL`
/// chunks so `mircc inspect` and `mircc preview` can display every standard and
/// custom chunk safely.
pub fn open_host_mirx(bytes: &[u8]) -> Result<Reader<'_>, String> {
    let options = ReadOptions::host().allow_unknown_critical();
    Reader::open_with(bytes, &options).map_err(|err| format!("invalid MIRX: {err}"))
}

/// Structured diagnostic metadata returned by an [`ExtensionInspector`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtensionSummary {
    /// Human-readable extension identifier (e.g. `"sprite-stack"`).
    pub name: &'static str,
    /// Short uppercase badge shown in lists and HUD headers (e.g. `"SSTK"` / `"SLOD"`).
    pub badge: String,
    /// One-line human summary for asset lists and CLI output.
    pub summary: String,
    /// Ordered key/value pairs rendered in the inspector view and JSON reports.
    pub fields: Vec<(String, String)>,
}

/// Pluggable inspector hook for recognizing and decoding custom MIRX extension chunks.
pub trait ExtensionInspector {
    /// Stable extension name (e.g. `"sprite-stack"`).
    fn name(&self) -> &'static str;

    /// Inspects `chunk` inside `reader`, returning `Some(ExtensionSummary)` when
    /// this inspector recognizes the chunk type / payload header.
    fn inspect(&self, chunk: ChunkRef<'_>, reader: &Reader<'_>) -> Option<ExtensionSummary>;
}

/// Built-in example [`ExtensionInspector`] for `mirui-sprite-stack` containers
/// (`SSTK` = `ChunkType::from_tag(*b"SS")`, `SLOD` = `ChunkType::from_tag(*b"SL")`).
pub struct SpriteStackInspector;

impl SpriteStackInspector {
    pub const SSTK_CHUNK_TYPE: ChunkType = ChunkType::from_tag(*b"SS").unwrap();
    pub const SLOD_CHUNK_TYPE: ChunkType = ChunkType::from_tag(*b"SL").unwrap();
}

impl ExtensionInspector for SpriteStackInspector {
    fn name(&self) -> &'static str {
        "sprite-stack"
    }

    fn inspect(&self, chunk: ChunkRef<'_>, reader: &Reader<'_>) -> Option<ExtensionSummary> {
        let ct = chunk.chunk_type();
        let p = chunk.payload();
        if ct == Self::SSTK_CHUNK_TYPE {
            if p.len() < 24 || &p[..4] != b"SSTK" {
                return Some(ExtensionSummary {
                    name: self.name(),
                    badge: "SSTK".to_string(),
                    summary: format!("malformed SSTK header ({} B)", p.len()),
                    fields: vec![("Payload".into(), format_bytes(p.len()))],
                });
            }
            let version = u16::from_le_bytes([p[4], p[5]]);
            let canvas_w = u16::from_le_bytes([p[6], p[7]]);
            let canvas_h = u16::from_le_bytes([p[8], p[9]]);
            let layers = u16::from_le_bytes([p[10], p[11]]);
            let pivot_x = i32::from_le_bytes([p[12], p[13], p[14], p[15]]) as f32 / 256.0;
            let pivot_y = i32::from_le_bytes([p[16], p[17], p[18], p[19]]) as f32 / 256.0;
            let spacing = i32::from_le_bytes([p[20], p[21], p[22], p[23]]) as f32 / 256.0;
            let mut fields = vec![
                ("Format".into(), format!("SSTK v{version}")),
                ("Canvas".into(), format!("{canvas_w}×{canvas_h}")),
                ("Layers".into(), format!("{layers}")),
                ("Pivot".into(), format!("({pivot_x:.2}, {pivot_y:.2}) px")),
                ("Spacing".into(), format!("{spacing:.2} px")),
            ];
            if let Ok(Some(img)) =
                reader.open_primary::<mirx::image::ImageView<'_>>(&PayloadLimits::HOST)
            {
                let s = img.surface();
                fields.push((
                    "Primary Atlas".into(),
                    format!("{}×{} {:?}", s.width(), s.height(), s.sample_layout()),
                ));
            }
            let summary = format!("{canvas_w}×{canvas_h} · {layers} layers · {spacing:.2}px step");
            return Some(ExtensionSummary {
                name: self.name(),
                badge: "SSTK".to_string(),
                summary,
                fields,
            });
        }

        if ct == Self::SLOD_CHUNK_TYPE {
            if p.len() < 20 || &p[..4] != b"SLOD" {
                return Some(ExtensionSummary {
                    name: self.name(),
                    badge: "SLOD".to_string(),
                    summary: format!("malformed SLOD header ({} B)", p.len()),
                    fields: vec![("Payload".into(), format_bytes(p.len()))],
                });
            }
            let version = u16::from_le_bytes([p[4], p[5]]);
            let sample_kind = match p[6] {
                1 => "Indexed (1 B)",
                4 => "RGBA8888 (4 B)",
                other => {
                    return Some(ExtensionSummary {
                        name: self.name(),
                        badge: "SLOD".to_string(),
                        summary: format!("SLOD v{version} (sample width {other} B)"),
                        fields: vec![("Payload".into(), format_bytes(p.len()))],
                    });
                }
            };
            let levels = u16::from_le_bytes([p[8], p[9]]);
            let layers = u16::from_le_bytes([p[10], p[11]]);
            let ramps = u16::from_le_bytes([p[12], p[13]]);
            let canvas_w = u16::from_le_bytes([p[14], p[15]]);
            let canvas_h = u16::from_le_bytes([p[16], p[17]]);
            let fields = vec![
                ("Format".into(), format!("SLOD v{version}")),
                ("Canvas".into(), format!("{canvas_w}×{canvas_h}")),
                ("LOD Levels".into(), format!("{levels}")),
                ("Layers".into(), format!("{layers}")),
                ("Sample".into(), sample_kind.to_string()),
                ("Color Ramps".into(), format!("{ramps}")),
            ];
            let summary = format!("{canvas_w}×{canvas_h} · {levels} LOD levels · {layers} layers");
            return Some(ExtensionSummary {
                name: self.name(),
                badge: "SLOD".to_string(),
                summary,
                fields,
            });
        }
        None
    }
}

/// Default built-in extension inspectors registered by `mircc`.
pub fn default_extension_inspectors() -> [&'static dyn ExtensionInspector; 1] {
    [&SpriteStackInspector]
}

/// Full container-level summary for one chunk (standard, `META`, or extension).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContainerChunkInfo {
    pub index: usize,
    pub chunk_type: ChunkType,
    pub type_label: String,
    pub critical: bool,
    pub primary: bool,
    pub byte_len: usize,
    pub detail: String,
    pub meta_entries: Vec<(String, String)>,
    pub extension: Option<ExtensionSummary>,
}

/// Format decoded `META` entries as `(key, display_value)` pairs under [`PayloadLimits::HOST`].
pub fn decode_meta_entries(chunk: ChunkRef<'_>) -> Vec<(String, String)> {
    let Ok(Some(meta)) = chunk.meta(&PayloadLimits::HOST) else {
        return Vec::new();
    };
    meta.entries()
        .map(|entry| {
            let value = match entry.value {
                MetaValueRef::Text(text) => text.to_string(),
                MetaValueRef::Bytes(bytes) => format!("<bytes: {} B>", bytes.len()),
                MetaValueRef::Extension { kind, flags, bytes } => {
                    format!("<ext kind={kind} flags=0x{flags:02x}: {} B>", bytes.len())
                }
            };
            (entry.key.to_string(), value)
        })
        .collect()
}

/// Inspect every chunk in a MIRX container using the built-in extension inspectors.
pub fn inspect_mirx_chunks(bytes: &[u8]) -> Result<Vec<ContainerChunkInfo>, String> {
    let inspectors = default_extension_inspectors();
    inspect_mirx_chunks_with(bytes, &inspectors)
}

/// Inspect every chunk in a MIRX container using caller-supplied extension inspectors.
pub fn inspect_mirx_chunks_with(
    bytes: &[u8],
    inspectors: &[&dyn ExtensionInspector],
) -> Result<Vec<ContainerChunkInfo>, String> {
    let reader = open_host_mirx(bytes)?;
    if let Some(flat) = reader.flat_image() {
        return Ok(vec![ContainerChunkInfo {
            index: 0,
            chunk_type: ChunkType::IMAGE,
            type_label: ChunkType::IMAGE.to_string(),
            critical: true,
            primary: true,
            byte_len: bytes.len(),
            detail: format!(
                "{}×{} flat {:?}",
                flat.width(),
                flat.height(),
                flat.format()
            ),
            meta_entries: Vec::new(),
            extension: None,
        }]);
    }

    let primary_index = reader.primary().map(|c| c.index());
    let mut infos = Vec::new();
    for (idx, chunk) in reader.chunks().enumerate() {
        let ct = chunk.chunk_type();
        let type_label = ct.to_string();
        let critical = chunk.flags().is_critical();
        let primary = primary_index == Some(idx);
        let byte_len = chunk.payload().len();
        let mut meta_entries = Vec::new();
        let mut extension = None;

        let detail = if ct == ChunkType::IMAGE {
            match chunk.image() {
                Ok(Some(img)) => {
                    let s = img.surface();
                    let kind = if img.encoded().is_some() {
                        "encoded"
                    } else {
                        "raw"
                    };
                    format!(
                        "{}×{} {:?} ({kind})",
                        s.width(),
                        s.height(),
                        s.sample_layout()
                    )
                }
                Ok(None) => "image".to_string(),
                Err(err) => format!("invalid IMAGE ({err})"),
            }
        } else if ct == ChunkType::FRAMES {
            match chunk.frames(&PayloadLimits::HOST) {
                Ok(Some(frames)) => {
                    let s = frames.surface();
                    let seq = frames.sequence();
                    format!(
                        "{}×{} · {} frames",
                        s.width(),
                        s.height(),
                        seq.frame_count()
                    )
                }
                Ok(None) => "frames".to_string(),
                Err(err) => format!("invalid FRAMES ({err})"),
            }
        } else if ct == ChunkType::VECTOR {
            match Scene::decode_with(chunk.payload(), &PayloadLimits::HOST) {
                Ok(scene) => format!("{} ops", scene.ops.len()),
                Err(err) => format!("invalid VECTOR ({err})"),
            }
        } else if ct == ChunkType::FONT {
            match chunk.font(&PayloadLimits::HOST) {
                Ok(Some(font)) => format!(
                    "{} glyphs · {} reps",
                    font.cmap().len(),
                    font.representations().len()
                ),
                Ok(None) => "font".to_string(),
                Err(err) => format!("invalid FONT ({err})"),
            }
        } else if ct == ChunkType::META {
            meta_entries = decode_meta_entries(chunk);
            format!("{} entries", meta_entries.len())
        } else if ct == ChunkType::PALETTE {
            match chunk.palette(&PayloadLimits::HOST) {
                Ok(Some(pal)) => format!("{} colors", pal.len()),
                Ok(None) => "palette".to_string(),
                Err(err) => format!("invalid PALETTE ({err})"),
            }
        } else if ct == ChunkType::MODULE {
            format!("MRVM bytecode ({})", format_bytes(byte_len))
        } else {
            extension = inspectors
                .iter()
                .find_map(|inspector| inspector.inspect(chunk, &reader));
            if let Some(ext) = &extension {
                format!("{}: {}", ext.name, ext.summary)
            } else {
                let band = if ct.is_private() {
                    "private ext"
                } else {
                    "extension"
                };
                format!("{band} ({})", format_bytes(byte_len))
            }
        };

        infos.push(ContainerChunkInfo {
            index: idx,
            chunk_type: ct,
            type_label,
            critical,
            primary,
            byte_len,
            detail,
            meta_entries,
            extension,
        });
    }
    Ok(infos)
}

/// Format a compact hex preview (up to `max_bytes`) for unknown binary extension chunks.
pub(super) fn format_hex_preview(bytes: &[u8], max_bytes: usize) -> String {
    let shown = bytes.len().min(max_bytes);
    let mut out = String::new();
    for (i, b) in bytes[..shown].iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        use std::fmt::Write;
        let _ = write!(out, "{b:02X}");
    }
    if bytes.len() > shown {
        out.push_str(" ...");
    }
    out
}
