//! Zero-dependency multi-file virtual project parser & `mirvm.toml` manifest reader
//! for the browser Playground WASM bundle (avoids pulling `serde_json`/`toml` into wasm32).

use std::collections::BTreeMap;

#[derive(Clone, Debug, Default)]
pub struct VirtualNamedAsset {
    pub name: String,
    pub mirx: String,
}

#[derive(Clone, Debug)]
pub struct VirtualFontAsset {
    pub name: String,
    pub mirx: String,
    pub size: u16,
}

impl Default for VirtualFontAsset {
    fn default() -> Self {
        Self {
            name: String::new(),
            mirx: String::new(),
            size: 16,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct VirtualExtAsset {
    pub name: String,
    pub kind: String,
    pub mirx: String,
}

#[derive(Clone, Debug, Default)]
pub struct VirtualProjectAssets {
    pub images: Vec<VirtualNamedAsset>,
    pub vectors: Vec<VirtualNamedAsset>,
    pub fonts: Vec<VirtualFontAsset>,
    pub frames: Vec<VirtualNamedAsset>,
    pub audio: Vec<VirtualNamedAsset>,
    pub ext: Vec<VirtualExtAsset>,
}

impl VirtualProjectAssets {
    pub fn is_empty(&self) -> bool {
        self.images.is_empty()
            && self.vectors.is_empty()
            && self.fonts.is_empty()
            && self.frames.is_empty()
            && self.audio.is_empty()
            && self.ext.is_empty()
    }
}

#[derive(Clone, Debug)]
pub struct VirtualManifest {
    pub entry: String,
    pub extensions: Vec<String>,
    pub images: Vec<VirtualNamedAsset>,
    pub vectors: Vec<VirtualNamedAsset>,
    pub fonts: Vec<VirtualFontAsset>,
    pub frames: Vec<VirtualNamedAsset>,
    pub audio: Vec<VirtualNamedAsset>,
    pub ext: Vec<VirtualExtAsset>,
}

impl Default for VirtualManifest {
    fn default() -> Self {
        Self {
            entry: String::from("lib.rs"),
            extensions: Vec::new(),
            images: Vec::new(),
            vectors: Vec::new(),
            fonts: Vec::new(),
            frames: Vec::new(),
            audio: Vec::new(),
            ext: Vec::new(),
        }
    }
}

impl VirtualManifest {
    pub fn into_assets(self) -> VirtualProjectAssets {
        VirtualProjectAssets {
            images: self.images,
            vectors: self.vectors,
            fonts: self.fonts,
            frames: self.frames,
            audio: self.audio,
            ext: self.ext,
        }
    }

    pub fn parse(text: &str) -> Result<Self, (usize, String)> {
        let mut manifest = Self::default();
        #[derive(Clone)]
        enum Section {
            None,
            Module,
            Image(usize),
            Vector(usize),
            Font(usize),
            Frames(usize),
            Audio(usize),
            Ext(usize),
            Other,
        }
        let mut section = Section::None;
        let mut pending_ext_array = false;

        for (idx, raw_line) in text.lines().enumerate() {
            let line_no = idx + 1;
            let line = strip_toml_comment(raw_line).trim();
            if line.is_empty() {
                continue;
            }
            if pending_ext_array {
                let closed = parse_toml_string_array_chunk(line, &mut manifest.extensions)
                    .map_err(|msg| (line_no, msg))?;
                if closed {
                    pending_ext_array = false;
                }
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                let header = line[1..line.len() - 1].trim();
                section = if header == "module" {
                    Section::Module
                } else if let Some(name) = header.strip_prefix("assets.images.") {
                    let trimmed = name.trim();
                    if trimmed.is_empty() {
                        return Err((line_no, "empty `[assets.images.<name>]` asset name".into()));
                    }
                    let pos = manifest.images.len();
                    manifest.images.push(VirtualNamedAsset {
                        name: trimmed.to_string(),
                        mirx: String::new(),
                    });
                    Section::Image(pos)
                } else if let Some(name) = header.strip_prefix("assets.vectors.") {
                    let trimmed = name.trim();
                    if trimmed.is_empty() {
                        return Err((line_no, "empty `[assets.vectors.<name>]` asset name".into()));
                    }
                    let pos = manifest.vectors.len();
                    manifest.vectors.push(VirtualNamedAsset {
                        name: trimmed.to_string(),
                        mirx: String::new(),
                    });
                    Section::Vector(pos)
                } else if let Some(name) = header.strip_prefix("assets.fonts.") {
                    let trimmed = name.trim();
                    if trimmed.is_empty() {
                        return Err((line_no, "empty `[assets.fonts.<name>]` asset name".into()));
                    }
                    let pos = manifest.fonts.len();
                    manifest.fonts.push(VirtualFontAsset {
                        name: trimmed.to_string(),
                        mirx: String::new(),
                        size: 16,
                    });
                    Section::Font(pos)
                } else if let Some(name) = header.strip_prefix("assets.frames.") {
                    let trimmed = name.trim();
                    if trimmed.is_empty() {
                        return Err((line_no, "empty `[assets.frames.<name>]` asset name".into()));
                    }
                    let pos = manifest.frames.len();
                    manifest.frames.push(VirtualNamedAsset {
                        name: trimmed.to_string(),
                        mirx: String::new(),
                    });
                    Section::Frames(pos)
                } else if let Some(name) = header.strip_prefix("assets.audio.") {
                    let trimmed = name.trim();
                    if trimmed.is_empty() {
                        return Err((line_no, "empty `[assets.audio.<name>]` asset name".into()));
                    }
                    let pos = manifest.audio.len();
                    manifest.audio.push(VirtualNamedAsset {
                        name: trimmed.to_string(),
                        mirx: String::new(),
                    });
                    Section::Audio(pos)
                } else if let Some(name) = header.strip_prefix("assets.ext.") {
                    let trimmed = name.trim();
                    if trimmed.is_empty() {
                        return Err((line_no, "empty `[assets.ext.<name>]` asset name".into()));
                    }
                    let pos = manifest.ext.len();
                    manifest.ext.push(VirtualExtAsset {
                        name: trimmed.to_string(),
                        kind: String::new(),
                        mirx: String::new(),
                    });
                    Section::Ext(pos)
                } else {
                    Section::Other
                };
                continue;
            }

            let Some((k, v)) = line.split_once('=') else {
                return Err((line_no, "expected `key = value` in mirvm.toml".to_string()));
            };
            let key = k.trim();
            let val = v.trim();

            match &section {
                Section::Module if key == "entry" => {
                    let s = parse_toml_string(val)
                        .ok_or_else(|| (line_no, "expected quoted string for `entry`".into()))?;
                    if s.is_empty() {
                        return Err((line_no, "`[module].entry` must not be empty".into()));
                    }
                    manifest.entry = s;
                }
                Section::Module if key == "extensions" => {
                    let Some(rest) = val.strip_prefix('[') else {
                        return Err((
                            line_no,
                            "expected string array for `[module].extensions`".into(),
                        ));
                    };
                    let closed = parse_toml_string_array_chunk(rest, &mut manifest.extensions)
                        .map_err(|msg| (line_no, msg))?;
                    if !closed {
                        pending_ext_array = true;
                    }
                }
                Section::Image(pos) if key == "mirx" => {
                    manifest.images[*pos].mirx = parse_toml_string(val)
                        .ok_or_else(|| (line_no, "expected quoted string for `mirx`".into()))?;
                }
                Section::Vector(pos) if key == "mirx" => {
                    manifest.vectors[*pos].mirx = parse_toml_string(val)
                        .ok_or_else(|| (line_no, "expected quoted string for `mirx`".into()))?;
                }
                Section::Frames(pos) if key == "mirx" => {
                    manifest.frames[*pos].mirx = parse_toml_string(val)
                        .ok_or_else(|| (line_no, "expected quoted string for `mirx`".into()))?;
                }
                Section::Audio(pos) if key == "mirx" => {
                    manifest.audio[*pos].mirx = parse_toml_string(val)
                        .ok_or_else(|| (line_no, "expected quoted string for `mirx`".into()))?;
                }
                Section::Font(pos) => match key {
                    "mirx" => {
                        manifest.fonts[*pos].mirx = parse_toml_string(val)
                            .ok_or_else(|| (line_no, "expected quoted string for `mirx`".into()))?;
                    }
                    "size" => {
                        let size = val.parse::<u16>().map_err(|_| {
                            (line_no, "expected positive integer for font `size`".into())
                        })?;
                        if size == 0 {
                            return Err((line_no, "font `size` must be greater than 0".into()));
                        }
                        manifest.fonts[*pos].size = size;
                    }
                    _ => {}
                },
                Section::Ext(pos) => {
                    let s = parse_toml_string(val)
                        .ok_or_else(|| (line_no, format!("expected quoted string for `{key}`")))?;
                    match key {
                        "kind" => manifest.ext[*pos].kind = s,
                        "mirx" => manifest.ext[*pos].mirx = s,
                        _ => {}
                    }
                }
                Section::None
                | Section::Module
                | Section::Image(_)
                | Section::Vector(_)
                | Section::Frames(_)
                | Section::Audio(_)
                | Section::Other => {}
            }
        }

        if pending_ext_array {
            return Err((
                text.lines().count().max(1),
                "unterminated `[module].extensions` array".into(),
            ));
        }

        for asset in &manifest.ext {
            if asset.kind.trim().is_empty() {
                return Err((
                    1,
                    format!(
                        "`[assets.ext.{}]` must specify `kind = \"...\"`",
                        asset.name
                    ),
                ));
            }
            if asset.mirx.trim().is_empty() {
                return Err((
                    1,
                    format!(
                        "`[assets.ext.{}]` must specify `mirx = \"...\"`",
                        asset.name
                    ),
                ));
            }
        }
        Ok(manifest)
    }

    pub fn generate_assets_rs(&self) -> String {
        let mut out = String::from(
            "// Auto-generated from mirvm.toml — read-only typed asset name constants.\n",
        );
        let emit_group = |out: &mut String, mod_name: &str, names: &[&str]| {
            if names.is_empty() {
                return;
            }
            out.push_str(&format!("\npub mod {mod_name} {{\n"));
            for &name in names {
                let const_name = sanitize_const_ident(name);
                out.push_str(&format!("    pub const {const_name}: &str = {name:?};\n"));
            }
            out.push_str("}\n");
        };
        let images: Vec<&str> = self.images.iter().map(|a| a.name.as_str()).collect();
        let vectors: Vec<&str> = self.vectors.iter().map(|a| a.name.as_str()).collect();
        let fonts: Vec<&str> = self.fonts.iter().map(|a| a.name.as_str()).collect();
        let frames: Vec<&str> = self.frames.iter().map(|a| a.name.as_str()).collect();
        let audio: Vec<&str> = self.audio.iter().map(|a| a.name.as_str()).collect();
        emit_group(&mut out, "images", &images);
        emit_group(&mut out, "vectors", &vectors);
        emit_group(&mut out, "fonts", &fonts);
        emit_group(&mut out, "frames", &frames);
        emit_group(&mut out, "audio", &audio);

        let mut ext_by_kind: BTreeMap<String, Vec<&str>> = BTreeMap::new();
        for asset in &self.ext {
            let group = sanitize_mod_ident(&asset.kind);
            ext_by_kind
                .entry(group)
                .or_default()
                .push(asset.name.as_str());
        }
        for (group, names) in &ext_by_kind {
            emit_group(&mut out, group, names);
        }
        out
    }
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut escaped = false;
    for (i, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && in_str {
            escaped = true;
            continue;
        }
        if ch == '"' {
            in_str = !in_str;
            continue;
        }
        if ch == '#' && !in_str {
            return &line[..i];
        }
    }
    line
}

fn parse_toml_string_array_chunk(mut chunk: &str, out: &mut Vec<String>) -> Result<bool, String> {
    loop {
        chunk = chunk.trim_start();
        if chunk.is_empty() {
            return Ok(false);
        }
        if let Some(rest) = chunk.strip_prefix(']') {
            if !rest.trim().is_empty() {
                return Err("unexpected trailing tokens after `]`".into());
            }
            return Ok(true);
        }
        if let Some(rest) = chunk.strip_prefix(',') {
            chunk = rest;
            continue;
        }
        if !chunk.starts_with('"') {
            return Err("expected quoted string inside `[module].extensions`".into());
        }
        let mut end = None;
        let mut escaped = false;
        for (idx, ch) in chunk[1..].char_indices() {
            if escaped {
                escaped = false;
                continue;
            }
            if ch == '\\' {
                escaped = true;
                continue;
            }
            if ch == '"' {
                end = Some(idx + 2);
                break;
            }
        }
        let Some(end_idx) = end else {
            return Err("unterminated string inside `[module].extensions`".into());
        };
        let raw = &chunk[..end_idx];
        let parsed = parse_toml_string(raw)
            .ok_or_else(|| String::from("invalid string escape in `[module].extensions`"))?;
        if parsed.trim().is_empty() {
            return Err("empty path in `[module].extensions`".into());
        }
        out.push(parsed);
        chunk = &chunk[end_idx..];
        let trimmed = chunk.trim_start();
        if let Some(rest) = trimmed.strip_prefix(',') {
            chunk = rest;
        } else if trimmed.starts_with(']') || trimmed.is_empty() {
            chunk = trimmed;
        } else {
            return Err("expected `,` or `]` in `[module].extensions`".into());
        }
    }
}

fn parse_toml_string(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    if bytes.len() < 2 || bytes[0] != b'"' || bytes[bytes.len() - 1] != b'"' {
        return None;
    }
    let mut out = String::new();
    let mut chars = raw[1..raw.len() - 1].chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => out.push(other),
            }
        } else {
            out.push(ch);
        }
    }
    Some(out)
}

fn sanitize_const_ident(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_uppercase());
        } else {
            out.push('_');
        }
    }
    if out.is_empty() || out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    out
}

fn sanitize_mod_ident(kind: &str) -> String {
    let mut out = String::with_capacity(kind.len());
    for ch in kind.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push('_');
        }
    }
    if out.is_empty() || out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    out
}

/// Parse a flat JSON object `{"file.rs": "content", ...}` into a `BTreeMap<String, String>`.
pub fn parse_files_json(raw: &str) -> Result<BTreeMap<String, String>, String> {
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    let skip_ws = |i: &mut usize| {
        while *i < bytes.len() && bytes[*i].is_ascii_whitespace() {
            *i += 1;
        }
    };
    let parse_str = |i: &mut usize| -> Result<String, String> {
        if *i >= bytes.len() || bytes[*i] != b'"' {
            return Err("expected JSON string".into());
        }
        *i += 1;
        let mut out = String::new();
        while *i < bytes.len() {
            let b = bytes[*i];
            if b == b'"' {
                *i += 1;
                return Ok(out);
            }
            if b == b'\\' {
                *i += 1;
                if *i >= bytes.len() {
                    return Err("unterminated JSON escape".into());
                }
                match bytes[*i] {
                    b'"' => {
                        out.push('"');
                        *i += 1;
                    }
                    b'\\' => {
                        out.push('\\');
                        *i += 1;
                    }
                    b'/' => {
                        out.push('/');
                        *i += 1;
                    }
                    b'n' => {
                        out.push('\n');
                        *i += 1;
                    }
                    b'r' => {
                        out.push('\r');
                        *i += 1;
                    }
                    b't' => {
                        out.push('\t');
                        *i += 1;
                    }
                    b'b' => {
                        out.push('\u{0008}');
                        *i += 1;
                    }
                    b'f' => {
                        out.push('\u{000C}');
                        *i += 1;
                    }
                    b'u' => {
                        *i += 1;
                        if *i + 4 > bytes.len() {
                            return Err("truncated \\uXXXX escape".into());
                        }
                        let hex = core::str::from_utf8(&bytes[*i..*i + 4])
                            .map_err(|_| String::from("invalid \\uXXXX escape"))?;
                        let code = u16::from_str_radix(hex, 16)
                            .map_err(|_| String::from("invalid \\uXXXX hex"))?;
                        *i += 4;
                        if (0xD800..=0xDBFF).contains(&code)
                            && *i + 6 <= bytes.len()
                            && bytes[*i] == b'\\'
                            && bytes[*i + 1] == b'u'
                        {
                            let lo_hex = core::str::from_utf8(&bytes[*i + 2..*i + 6])
                                .map_err(|_| String::from("invalid surrogate escape"))?;
                            let lo = u16::from_str_radix(lo_hex, 16)
                                .map_err(|_| String::from("invalid surrogate hex"))?;
                            if (0xDC00..=0xDFFF).contains(&lo) {
                                *i += 6;
                                let combined = 0x10000
                                    + (((u32::from(code) - 0xD800) << 10)
                                        | (u32::from(lo) - 0xDC00));
                                if let Some(ch) = char::from_u32(combined) {
                                    out.push(ch);
                                    continue;
                                }
                            }
                        }
                        if let Some(ch) = char::from_u32(u32::from(code)) {
                            out.push(ch);
                        }
                    }
                    other => {
                        out.push(other as char);
                        *i += 1;
                    }
                }
            } else {
                let rest = core::str::from_utf8(&bytes[*i..])
                    .map_err(|_| String::from("invalid UTF-8 in JSON"))?;
                let ch = rest.chars().next().ok_or("unexpected EOF")?;
                out.push(ch);
                *i += ch.len_utf8();
            }
        }
        Err("unterminated JSON string".into())
    };

    skip_ws(&mut i);
    if i >= bytes.len() || bytes[i] != b'{' {
        return Err("expected JSON object".into());
    }
    i += 1;
    let mut map = BTreeMap::new();
    skip_ws(&mut i);
    if i < bytes.len() && bytes[i] == b'}' {
        return Ok(map);
    }
    loop {
        skip_ws(&mut i);
        let key = parse_str(&mut i)?;
        skip_ws(&mut i);
        if i >= bytes.len() || bytes[i] != b':' {
            return Err("expected ':' in JSON object".into());
        }
        i += 1;
        skip_ws(&mut i);
        let val = parse_str(&mut i)?;
        map.insert(key, val);
        skip_ws(&mut i);
        if i >= bytes.len() {
            return Err("unterminated JSON object".into());
        }
        if bytes[i] == b',' {
            i += 1;
            continue;
        }
        if bytes[i] == b'}' {
            break;
        }
        return Err("expected ',' or '}' in JSON object".into());
    }
    Ok(map)
}

#[derive(Clone, Debug)]
pub struct MirxChunkSummary {
    pub tag: String,
    pub bytes: usize,
    pub detail: String,
}

#[derive(Clone, Debug)]
pub struct MirxInspectInfo {
    pub valid: bool,
    pub error: Option<String>,
    pub bytes: usize,
    pub detected_kind: Option<String>,
    pub summary: String,
    pub chunks: Vec<MirxChunkSummary>,
}

/// Inspect any `.mirx` container byte slice dynamically using `mirx::Reader`
/// and known chunk descriptors (never hardcoded per preset).
pub fn inspect_mirx_bytes(bytes: &[u8]) -> MirxInspectInfo {
    use mirx::reader::{PayloadLimits, ReadOptions};
    use mirx::{ChunkType, Reader};

    let reader = match Reader::open_with(bytes, &ReadOptions::host()) {
        Ok(r) => r,
        Err(err) => {
            return MirxInspectInfo {
                valid: false,
                error: Some(format!("{err:?}")),
                bytes: bytes.len(),
                detected_kind: None,
                summary: format!("invalid .mirx ({} B)", bytes.len()),
                chunks: Vec::new(),
            };
        }
    };

    let limits = &PayloadLimits::HOST;
    let mut chunks = Vec::new();
    let mut detected_kind: Option<String> = None;
    let mut summary_parts: Vec<String> = Vec::new();

    for chunk in reader.chunks() {
        let ty = chunk.chunk_type();
        let payload_len = chunk.payload().len();
        let (tag, detail) = if ty == ChunkType::IMAGE {
            if detected_kind.is_none() {
                detected_kind = Some("image".into());
            }
            let detail = match chunk.image() {
                Ok(Some(img)) => {
                    let surf = img.surface();
                    let layout = format_sample_layout(surf.sample_layout());
                    let s = format!("{}×{} {layout}", surf.width(), surf.height());
                    summary_parts.push(format!("IMAGE {s}"));
                    s
                }
                _ => String::from("image"),
            };
            ("IMAGE".to_string(), detail)
        } else if ty == mirui_sprite_stack::format::CHUNK_TYPE {
            detected_kind = Some("sprite-stack".into());
            let detail = match mirui_sprite_stack::format::StackDescriptor::from_reader(&reader) {
                Ok(desc) => {
                    let (cw, ch) = desc.canvas();
                    let layers = desc.layers().len();
                    let s = format!("{layers} layers · {cw}×{ch}");
                    summary_parts.insert(0, format!("SpriteStack {s}"));
                    s
                }
                Err(_) => String::from("sprite-stack descriptor"),
            };
            ("SSTK".to_string(), detail)
        } else if ty == mirui_sprite_stack::format::lod::CHUNK_TYPE {
            ("SLOD".to_string(), format!("{payload_len} B prebaked LOD"))
        } else if ty == ChunkType::FRAMES {
            if detected_kind.is_none() {
                detected_kind = Some("frames".into());
            }
            let detail = match chunk.frames(limits) {
                Ok(Some(frames)) => {
                    let surf = frames.surface();
                    let s = format!(
                        "{}×{} · {} frames",
                        surf.width(),
                        surf.height(),
                        frames.sequence().frame_count()
                    );
                    summary_parts.push(format!("FRAMES {s}"));
                    s
                }
                _ => String::from("frames"),
            };
            ("FRAMES".to_string(), detail)
        } else if ty == ChunkType::FONT {
            if detected_kind.is_none() {
                detected_kind = Some("font".into());
            }
            summary_parts.push(String::from("FONT"));
            ("FONT".to_string(), format!("{payload_len} B"))
        } else if ty == ChunkType::VECTOR {
            if detected_kind.is_none() {
                detected_kind = Some("vector".into());
            }
            summary_parts.push(String::from("VECTOR"));
            ("VECTOR".to_string(), format!("{payload_len} B"))
        } else if ty == ChunkType::AUDIO {
            if detected_kind.is_none() {
                detected_kind = Some("audio".into());
            }
            let detail = match chunk.audio(limits) {
                Ok(Some(audio)) => {
                    let s = format!(
                        "{}ch {}Hz {}ms QOA",
                        audio.channels(),
                        audio.sample_rate(),
                        audio.duration_ms()
                    );
                    summary_parts.push(format!("AUDIO {s}"));
                    s
                }
                _ => String::from("audio"),
            };
            ("AUDIO".to_string(), detail)
        } else if ty == ChunkType::PALETTE {
            let detail = match chunk.palette(limits) {
                Ok(Some(pal)) => format!("{} colors", pal.len()),
                _ => format!("{payload_len} B"),
            };
            ("PALETTE".to_string(), detail)
        } else if ty == ChunkType::META {
            ("META".to_string(), format!("{payload_len} B"))
        } else if ty == ChunkType::MODULE {
            if detected_kind.is_none() {
                detected_kind = Some("module".into());
            }
            summary_parts.push(String::from("MRVM"));
            ("MRVM".to_string(), format!("{payload_len} B"))
        } else {
            let raw = ty.raw();
            (format!("0x{raw:04X}"), format!("{payload_len} B"))
        };
        chunks.push(MirxChunkSummary {
            tag,
            bytes: payload_len,
            detail,
        });
    }

    let summary = if summary_parts.is_empty() {
        format!("MIRX container ({} chunks)", chunks.len())
    } else {
        summary_parts.join(" · ")
    };

    MirxInspectInfo {
        valid: true,
        error: None,
        bytes: bytes.len(),
        detected_kind,
        summary,
        chunks,
    }
}

pub fn summarize_mirx_bytes(bytes: &[u8]) -> String {
    inspect_mirx_bytes(bytes).summary
}

fn format_sample_layout(layout: mirx::image::SampleLayout) -> String {
    if let Some(fmt) = layout.color_format() {
        return format!("{fmt:?}");
    }
    match layout {
        mirx::image::SampleLayout::I420 => "I420".into(),
        mirx::image::SampleLayout::YV12 => "YV12".into(),
        mirx::image::SampleLayout::NV12 => "NV12".into(),
        mirx::image::SampleLayout::NV21 => "NV21".into(),
        mirx::image::SampleLayout::P010 => "P010".into(),
        mirx::image::SampleLayout::P016 => "P016".into(),
        other => format!("0x{:04X}", other.raw()),
    }
}

impl MirxInspectInfo {
    pub fn to_json(&self) -> String {
        use core::fmt::Write;
        let mut out = String::with_capacity(256);
        let _ = write!(
            out,
            "{{\"valid\":{},\"bytes\":{},\"error\":",
            self.valid, self.bytes
        );
        match &self.error {
            Some(err) => push_json_str(&mut out, err),
            None => out.push_str("null"),
        }
        out.push_str(",\"detected_kind\":");
        match &self.detected_kind {
            Some(kind) => push_json_str(&mut out, kind),
            None => out.push_str("null"),
        }
        out.push_str(",\"summary\":");
        push_json_str(&mut out, &self.summary);
        out.push_str(",\"chunks\":[");
        for (i, c) in self.chunks.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str("{\"tag\":");
            push_json_str(&mut out, &c.tag);
            let _ = write!(out, ",\"bytes\":{},\"detail\":", c.bytes);
            push_json_str(&mut out, &c.detail);
            out.push('}');
        }
        out.push_str("]}");
        out
    }
}

fn push_json_str(out: &mut String, s: &str) {
    use core::fmt::Write;
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
