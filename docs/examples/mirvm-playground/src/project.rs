//! Zero-dependency multi-file virtual project parser & `mirvm.toml` manifest reader
//! for the browser Playground WASM bundle (avoids pulling `serde_json`/`toml` into wasm32).

use std::collections::BTreeMap;

#[derive(Clone, Debug, Default)]
pub struct VirtualExtAsset {
    pub name: String,
    pub kind: String,
    pub mirx: String,
}

#[derive(Clone, Debug)]
pub struct VirtualManifest {
    pub entry: String,
    pub images: Vec<String>,
    pub vectors: Vec<String>,
    pub fonts: Vec<String>,
    pub frames: Vec<String>,
    pub ext: Vec<VirtualExtAsset>,
}

impl Default for VirtualManifest {
    fn default() -> Self {
        Self {
            entry: String::from("lib.rs"),
            images: Vec::new(),
            vectors: Vec::new(),
            fonts: Vec::new(),
            frames: Vec::new(),
            ext: Vec::new(),
        }
    }
}

impl VirtualManifest {
    pub fn parse(text: &str) -> Result<Self, (usize, String)> {
        let mut manifest = Self::default();
        #[derive(Clone)]
        enum Section {
            None,
            Module,
            Image,
            Vector,
            Font,
            Frames,
            Ext(usize),
            Other,
        }
        let mut section = Section::None;

        for (idx, raw_line) in text.lines().enumerate() {
            let line_no = idx + 1;
            let line = strip_toml_comment(raw_line).trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                let header = line[1..line.len() - 1].trim();
                section = if header == "module" {
                    Section::Module
                } else if let Some(name) = header.strip_prefix("assets.images.") {
                    manifest.images.push(name.trim().to_string());
                    Section::Image
                } else if let Some(name) = header.strip_prefix("assets.vectors.") {
                    manifest.vectors.push(name.trim().to_string());
                    Section::Vector
                } else if let Some(name) = header.strip_prefix("assets.fonts.") {
                    manifest.fonts.push(name.trim().to_string());
                    Section::Font
                } else if let Some(name) = header.strip_prefix("assets.frames.") {
                    manifest.frames.push(name.trim().to_string());
                    Section::Frames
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
                | Section::Image
                | Section::Vector
                | Section::Font
                | Section::Frames
                | Section::Other => {}
            }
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
        let images: Vec<&str> = self.images.iter().map(String::as_str).collect();
        let vectors: Vec<&str> = self.vectors.iter().map(String::as_str).collect();
        let fonts: Vec<&str> = self.fonts.iter().map(String::as_str).collect();
        let frames: Vec<&str> = self.frames.iter().map(String::as_str).collect();
        emit_group(&mut out, "images", &images);
        emit_group(&mut out, "vectors", &vectors);
        emit_group(&mut out, "fonts", &fonts);
        emit_group(&mut out, "frames", &frames);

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
