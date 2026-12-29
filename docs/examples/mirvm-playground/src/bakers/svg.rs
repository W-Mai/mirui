//! Bounded zero-dependency SVG subset compiler -> canonical `ChunkType::VECTOR` `.mirx`.
//!
//! Supports `<svg>`, `<g>`, `<path>`, `<rect>`, `<circle>`, `<ellipse>`, `<line>`,
//! `<polyline>`, and `<polygon>` with full SVG path grammar (`M/m/L/l/H/h/V/v/C/c/S/s/Q/q/T/t/A/a/Z/z`),
//! inherited fill/stroke/opacity/fill-rule attributes, and inline `style="..."`.

use mirx::document::EncodeOptions;
use mirx::scene::{FillRule, LineCap, LineJoin, Paint, Path, PathCmd, Scene, SceneOp};
use mirx::types::{Color, Fixed, Point, Transform};

const MAX_SVG_BYTES: usize = 256 * 1024;
const MAX_ELEMENTS: usize = 512;
const MAX_GROUP_DEPTH: usize = 16;
const MAX_PATH_CMDS: usize = 4096;
const MAX_SCENE_OPS: usize = 512;

#[derive(Clone, Debug)]
struct StyleState {
    fill: Option<Color>,
    stroke: Option<Color>,
    stroke_width: f32,
    opacity: f32,
    fill_opacity: f32,
    stroke_opacity: f32,
    fill_rule: FillRule,
    line_cap: LineCap,
    line_join: LineJoin,
}

impl Default for StyleState {
    fn default() -> Self {
        Self {
            fill: Some(Color::rgba(0, 0, 0, 255)),
            stroke: None,
            stroke_width: 1.0,
            opacity: 1.0,
            fill_opacity: 1.0,
            stroke_opacity: 1.0,
            fill_rule: FillRule::NonZero,
            line_cap: LineCap::Butt,
            line_join: LineJoin::Miter,
        }
    }
}

/// Compile a bounded SVG document into a canonical `ChunkType::VECTOR` `.mirx` container.
pub fn encode_svg_vector_mirx(svg_text: &str) -> Result<Vec<u8>, String> {
    if svg_text.len() > MAX_SVG_BYTES {
        return Err(format!(
            "SVG exceeds maximum size ({} KB)",
            MAX_SVG_BYTES / 1024
        ));
    }

    let mut ops: Vec<SceneOp> = Vec::new();
    let mut style_stack: Vec<StyleState> = vec![StyleState::default()];
    let mut elem_count = 0usize;
    let mut saw_svg = false;

    let bytes = svg_text.as_bytes();
    let mut pos = 0usize;

    while pos < bytes.len() {
        let Some(lt_rel) = bytes[pos..].iter().position(|&b| b == b'<') else {
            break;
        };
        pos += lt_rel;

        if svg_text[pos..].starts_with("<!--") {
            let Some(end_rel) = svg_text[pos + 4..].find("-->") else {
                return Err(String::from("unterminated SVG comment"));
            };
            pos += 4 + end_rel + 3;
            continue;
        }
        if svg_text[pos..].starts_with("<?") {
            let Some(end_rel) = svg_text[pos + 2..].find("?>") else {
                return Err(String::from("unterminated XML processing instruction"));
            };
            pos += 2 + end_rel + 2;
            continue;
        }
        if svg_text[pos..].starts_with("<!") {
            let Some(end_rel) = svg_text[pos + 2..].find('>') else {
                return Err(String::from("unterminated XML declaration"));
            };
            pos += 2 + end_rel + 1;
            continue;
        }

        let Some((tag_end, tag_body)) = scan_tag(svg_text, pos) else {
            return Err(String::from("unterminated SVG tag"));
        };
        pos = tag_end;

        let trimmed = tag_body.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(closing) = trimmed.strip_prefix('/') {
            let raw_close = closing.split_whitespace().next().unwrap_or("");
            let tag_name = raw_close
                .rsplit(':')
                .next()
                .unwrap_or(raw_close)
                .to_ascii_lowercase();
            if matches!(tag_name.as_str(), "g" | "svg") && style_stack.len() > 1 {
                style_stack.pop();
            }
            continue;
        }

        let self_closing = trimmed.ends_with('/');
        let inner = if self_closing {
            trimmed[..trimmed.len() - 1].trim_end()
        } else {
            trimmed
        };
        let (raw_name, attr_str) = split_tag_name(inner);
        let tag_name = raw_name
            .rsplit(':')
            .next()
            .unwrap_or(raw_name)
            .to_ascii_lowercase();

        elem_count += 1;
        if elem_count > MAX_ELEMENTS {
            return Err(format!("SVG exceeds element limit ({MAX_ELEMENTS})"));
        }

        let attrs = parse_attributes(attr_str);
        let mut style = style_stack.last().cloned().unwrap_or_default();
        apply_style_attributes(&mut style, &attrs);

        if tag_name == "svg" {
            saw_svg = true;
            if !self_closing {
                if style_stack.len() >= MAX_GROUP_DEPTH {
                    return Err(String::from("SVG nesting depth limit exceeded"));
                }
                style_stack.push(style);
            }
            continue;
        }
        if tag_name == "g" {
            if !self_closing {
                if style_stack.len() >= MAX_GROUP_DEPTH {
                    return Err(String::from("SVG nesting depth limit exceeded"));
                }
                style_stack.push(style);
            }
            continue;
        }

        let cmds = match tag_name.as_str() {
            "path" => {
                if let Some(d) = find_attr(&attrs, "d") {
                    parse_svg_path_data(d)?
                } else {
                    Vec::new()
                }
            }
            "rect" => build_rect_cmds(&attrs),
            "circle" => build_circle_cmds(&attrs),
            "ellipse" => build_ellipse_cmds(&attrs),
            "line" => build_line_cmds(&attrs),
            "polyline" => build_poly_cmds(&attrs, false),
            "polygon" => build_poly_cmds(&attrs, true),
            _ => continue,
        };

        if cmds.is_empty() {
            continue;
        }

        let path = Path::from_cmds(cmds);
        if let Some(fill) = style.fill {
            let opa = ((style.opacity * style.fill_opacity).clamp(0.0, 1.0) * 255.0).round() as u8;
            if opa > 0 && fill.a > 0 {
                if ops.len() >= MAX_SCENE_OPS {
                    return Err(format!("SVG exceeds vector op limit ({MAX_SCENE_OPS})"));
                }
                ops.push(SceneOp::FillPath {
                    path: path.clone(),
                    transform: Transform::IDENTITY,
                    paint: Paint::Color(fill),
                    opa,
                    fill_rule: style.fill_rule,
                });
            }
        }
        if let Some(stroke) = style.stroke {
            let opa =
                ((style.opacity * style.stroke_opacity).clamp(0.0, 1.0) * 255.0).round() as u8;
            if opa > 0 && stroke.a > 0 && style.stroke_width > 0.0 {
                if ops.len() >= MAX_SCENE_OPS {
                    return Err(format!("SVG exceeds vector op limit ({MAX_SCENE_OPS})"));
                }
                ops.push(SceneOp::StrokePath {
                    path,
                    transform: Transform::IDENTITY,
                    paint: Paint::Color(stroke),
                    opa,
                    width: fixed(style.stroke_width),
                    line_cap: style.line_cap,
                    line_join: style.line_join,
                    miter_limit: fixed(4.0),
                    dash: std::borrow::Cow::Borrowed(&[]),
                });
            }
        }
    }

    if !saw_svg && ops.is_empty() {
        return Err(String::from("input does not contain an `<svg>` element"));
    }
    if ops.is_empty() {
        return Err(String::from(
            "SVG contains no supported vector paths or shapes",
        ));
    }

    let scene = Scene::from_ops(ops);
    let mut doc = mirx::Document::new_with_limits(&mirx::reader::PayloadLimits::HOST);
    let id = doc
        .push_vector(&scene)
        .map_err(|err| format!("push VECTOR chunk failed: {err:?}"))?;
    doc.set_primary(id)
        .map_err(|err| format!("set primary VECTOR failed: {err:?}"))?;
    doc.encode(&EncodeOptions::default())
        .map_err(|err| format!("encode VECTOR .mirx failed: {err:?}"))
}

fn scan_tag(src: &str, lt_pos: usize) -> Option<(usize, &str)> {
    let bytes = src.as_bytes();
    let mut i = lt_pos + 1;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else if b == b'"' || b == b'\'' {
            quote = Some(b);
        } else if b == b'>' {
            return Some((i + 1, &src[lt_pos + 1..i]));
        }
        i += 1;
    }
    None
}

fn split_tag_name(s: &str) -> (&str, &str) {
    match s.find(|c: char| c.is_ascii_whitespace()) {
        Some(idx) => (&s[..idx], &s[idx..]),
        None => (s, ""),
    }
}

fn parse_attributes(src: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let bytes = src.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' {
            i += 1;
        }
        let name = src[name_start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let val = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let q = bytes[i];
            i += 1;
            let start = i;
            while i < bytes.len() && bytes[i] != q {
                i += 1;
            }
            let v = src[start..i].to_owned();
            if i < bytes.len() {
                i += 1;
            }
            v
        } else {
            let start = i;
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            src[start..i].to_owned()
        };
        if !name.is_empty() {
            out.push((name, val));
        }
    }
    out
}

fn find_attr<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

fn parse_attr_f32(attrs: &[(String, String)], key: &str, default: f32) -> f32 {
    find_attr(attrs, key)
        .and_then(|v| {
            let clean = v
                .trim()
                .trim_end_matches("px")
                .trim_end_matches("pt")
                .trim();
            clean.parse::<f32>().ok()
        })
        .filter(|v| v.is_finite())
        .unwrap_or(default)
}

fn apply_style_attributes(style: &mut StyleState, attrs: &[(String, String)]) {
    let apply_kv = |style: &mut StyleState, k: &str, v: &str| {
        let v = v.trim();
        match k {
            "fill" => {
                if v.eq_ignore_ascii_case("none") {
                    style.fill = None;
                } else if let Some(c) = parse_svg_color(v) {
                    style.fill = Some(c);
                }
            }
            "stroke" => {
                if v.eq_ignore_ascii_case("none") {
                    style.stroke = None;
                } else if let Some(c) = parse_svg_color(v) {
                    style.stroke = Some(c);
                }
            }
            "stroke-width" => {
                if let Ok(w) = v.trim_end_matches("px").trim().parse::<f32>()
                    && w.is_finite()
                    && w >= 0.0
                {
                    style.stroke_width = w;
                }
            }
            "opacity" => {
                if let Ok(o) = v.parse::<f32>()
                    && o.is_finite()
                {
                    style.opacity = (style.opacity * o).clamp(0.0, 1.0);
                }
            }
            "fill-opacity" => {
                if let Ok(o) = v.parse::<f32>()
                    && o.is_finite()
                {
                    style.fill_opacity = o.clamp(0.0, 1.0);
                }
            }
            "stroke-opacity" => {
                if let Ok(o) = v.parse::<f32>()
                    && o.is_finite()
                {
                    style.stroke_opacity = o.clamp(0.0, 1.0);
                }
            }
            "fill-rule" => {
                if v.eq_ignore_ascii_case("evenodd") {
                    style.fill_rule = FillRule::EvenOdd;
                } else if v.eq_ignore_ascii_case("nonzero") {
                    style.fill_rule = FillRule::NonZero;
                }
            }
            "stroke-linecap" => match v.to_ascii_lowercase().as_str() {
                "round" => style.line_cap = LineCap::Round,
                "square" => style.line_cap = LineCap::Square,
                _ => style.line_cap = LineCap::Butt,
            },
            "stroke-linejoin" => match v.to_ascii_lowercase().as_str() {
                "round" => style.line_join = LineJoin::Round,
                "bevel" => style.line_join = LineJoin::Bevel,
                _ => style.line_join = LineJoin::Miter,
            },
            _ => {}
        }
    };

    for (k, v) in attrs {
        if k == "style" {
            for decl in v.split(';') {
                if let Some((sk, sv)) = decl.split_once(':') {
                    apply_kv(style, sk.trim().to_ascii_lowercase().as_str(), sv);
                }
            }
        } else {
            apply_kv(style, k.as_str(), v.as_str());
        }
    }
}

fn parse_svg_color(raw: &str) -> Option<Color> {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix('#') {
        if !hex.is_ascii() {
            return None;
        }
        return match hex.len() {
            3 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                Some(Color::rgba(r, g, b, 255))
            }
            6 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                Some(Color::rgba(r, g, b, 255))
            }
            8 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
                Some(Color::rgba(r, g, b, a))
            }
            _ => None,
        };
    }
    if let Some(inner) = s
        .strip_prefix("rgb(")
        .or_else(|| s.strip_prefix("rgba("))
        .and_then(|rest| rest.strip_suffix(')'))
    {
        let parts: Vec<&str> = inner
            .split([',', ' ', '/'])
            .filter(|p| !p.is_empty())
            .collect();
        if parts.len() >= 3 {
            let r = parts[0].parse::<f32>().ok()?.clamp(0.0, 255.0).round() as u8;
            let g = parts[1].parse::<f32>().ok()?.clamp(0.0, 255.0).round() as u8;
            let b = parts[2].parse::<f32>().ok()?.clamp(0.0, 255.0).round() as u8;
            let a = if parts.len() >= 4 {
                let av = parts[3].parse::<f32>().ok()?;
                if av <= 1.0 {
                    (av.clamp(0.0, 1.0) * 255.0).round() as u8
                } else {
                    av.clamp(0.0, 255.0).round() as u8
                }
            } else {
                255
            };
            return Some(Color::rgba(r, g, b, a));
        }
    }
    match s.to_ascii_lowercase().as_str() {
        "currentcolor" | "white" => Some(Color::rgba(255, 255, 255, 255)),
        "black" => Some(Color::rgba(0, 0, 0, 255)),
        "red" => Some(Color::rgba(255, 0, 0, 255)),
        "green" => Some(Color::rgba(0, 128, 0, 255)),
        "lime" => Some(Color::rgba(0, 255, 0, 255)),
        "blue" => Some(Color::rgba(0, 0, 255, 255)),
        "yellow" => Some(Color::rgba(255, 255, 0, 255)),
        "cyan" | "aqua" => Some(Color::rgba(0, 255, 255, 255)),
        "magenta" | "fuchsia" => Some(Color::rgba(255, 0, 255, 255)),
        "orange" => Some(Color::rgba(255, 165, 0, 255)),
        "purple" => Some(Color::rgba(128, 0, 128, 255)),
        "gray" | "grey" => Some(Color::rgba(128, 128, 128, 255)),
        "transparent" => Some(Color::rgba(0, 0, 0, 0)),
        _ => None,
    }
}

#[inline]
fn fixed(v: f32) -> Fixed {
    Fixed::from(mirui::types::Fixed::from_f32(v.clamp(-32_000.0, 32_000.0)))
}

#[inline]
fn pt(x: f32, y: f32) -> Point {
    Point::new(fixed(x), fixed(y))
}

fn build_rect_cmds(attrs: &[(String, String)]) -> Vec<PathCmd> {
    let x = parse_attr_f32(attrs, "x", 0.0);
    let y = parse_attr_f32(attrs, "y", 0.0);
    let w = parse_attr_f32(attrs, "width", 0.0);
    let h = parse_attr_f32(attrs, "height", 0.0);
    if w <= 0.0 || h <= 0.0 {
        return Vec::new();
    }
    let rx_raw = parse_attr_f32(attrs, "rx", 0.0).max(0.0);
    let ry_raw = parse_attr_f32(attrs, "ry", rx_raw).max(0.0);
    let rx = rx_raw.min(w * 0.5);
    let ry = ry_raw.min(h * 0.5);
    if rx <= 0.0 || ry <= 0.0 {
        return vec![
            PathCmd::MoveTo(pt(x, y)),
            PathCmd::LineTo(pt(x + w, y)),
            PathCmd::LineTo(pt(x + w, y + h)),
            PathCmd::LineTo(pt(x, y + h)),
            PathCmd::Close,
        ];
    }
    const KAPPA: f32 = 0.552_284_8;
    let kx = rx * KAPPA;
    let ky = ry * KAPPA;
    vec![
        PathCmd::MoveTo(pt(x + rx, y)),
        PathCmd::LineTo(pt(x + w - rx, y)),
        PathCmd::CubicTo {
            ctrl1: pt(x + w - rx + kx, y),
            ctrl2: pt(x + w, y + ry - ky),
            end: pt(x + w, y + ry),
        },
        PathCmd::LineTo(pt(x + w, y + h - ry)),
        PathCmd::CubicTo {
            ctrl1: pt(x + w, y + h - ry + ky),
            ctrl2: pt(x + w - rx + kx, y + h),
            end: pt(x + w - rx, y + h),
        },
        PathCmd::LineTo(pt(x + rx, y + h)),
        PathCmd::CubicTo {
            ctrl1: pt(x + rx - kx, y + h),
            ctrl2: pt(x, y + h - ry + ky),
            end: pt(x, y + h - ry),
        },
        PathCmd::LineTo(pt(x, y + ry)),
        PathCmd::CubicTo {
            ctrl1: pt(x, y + ry - ky),
            ctrl2: pt(x + rx - kx, y),
            end: pt(x + rx, y),
        },
        PathCmd::Close,
    ]
}

fn build_ellipse_points(cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<PathCmd> {
    if rx <= 0.0 || ry <= 0.0 {
        return Vec::new();
    }
    const KAPPA: f32 = 0.552_284_8;
    let kx = rx * KAPPA;
    let ky = ry * KAPPA;
    vec![
        PathCmd::MoveTo(pt(cx + rx, cy)),
        PathCmd::CubicTo {
            ctrl1: pt(cx + rx, cy + ky),
            ctrl2: pt(cx + kx, cy + ry),
            end: pt(cx, cy + ry),
        },
        PathCmd::CubicTo {
            ctrl1: pt(cx - kx, cy + ry),
            ctrl2: pt(cx - rx, cy + ky),
            end: pt(cx - rx, cy),
        },
        PathCmd::CubicTo {
            ctrl1: pt(cx - rx, cy - ky),
            ctrl2: pt(cx - kx, cy - ry),
            end: pt(cx, cy - ry),
        },
        PathCmd::CubicTo {
            ctrl1: pt(cx + kx, cy - ry),
            ctrl2: pt(cx + rx, cy - ky),
            end: pt(cx + rx, cy),
        },
        PathCmd::Close,
    ]
}

fn build_circle_cmds(attrs: &[(String, String)]) -> Vec<PathCmd> {
    let cx = parse_attr_f32(attrs, "cx", 0.0);
    let cy = parse_attr_f32(attrs, "cy", 0.0);
    let r = parse_attr_f32(attrs, "r", 0.0);
    build_ellipse_points(cx, cy, r, r)
}

fn build_ellipse_cmds(attrs: &[(String, String)]) -> Vec<PathCmd> {
    let cx = parse_attr_f32(attrs, "cx", 0.0);
    let cy = parse_attr_f32(attrs, "cy", 0.0);
    let rx = parse_attr_f32(attrs, "rx", 0.0);
    let ry = parse_attr_f32(attrs, "ry", 0.0);
    build_ellipse_points(cx, cy, rx, ry)
}

fn build_line_cmds(attrs: &[(String, String)]) -> Vec<PathCmd> {
    let x1 = parse_attr_f32(attrs, "x1", 0.0);
    let y1 = parse_attr_f32(attrs, "y1", 0.0);
    let x2 = parse_attr_f32(attrs, "x2", 0.0);
    let y2 = parse_attr_f32(attrs, "y2", 0.0);
    vec![PathCmd::MoveTo(pt(x1, y1)), PathCmd::LineTo(pt(x2, y2))]
}

fn build_poly_cmds(attrs: &[(String, String)], close: bool) -> Vec<PathCmd> {
    let Some(raw) = find_attr(attrs, "points") else {
        return Vec::new();
    };
    let mut scanner = NumberScanner::new(raw);
    let mut cmds = Vec::new();
    let mut first = true;
    while let (Some(x), Some(y)) = (scanner.next_number(), scanner.next_number()) {
        if cmds.len() >= MAX_PATH_CMDS {
            break;
        }
        if first {
            cmds.push(PathCmd::MoveTo(pt(x, y)));
            first = false;
        } else {
            cmds.push(PathCmd::LineTo(pt(x, y)));
        }
    }
    if close && !cmds.is_empty() {
        cmds.push(PathCmd::Close);
    }
    cmds
}

struct NumberScanner<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> NumberScanner<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    fn skip_sep(&mut self) {
        while self.pos < self.bytes.len()
            && (self.bytes[self.pos].is_ascii_whitespace() || self.bytes[self.pos] == b',')
        {
            self.pos += 1;
        }
    }

    fn peek_cmd(&mut self) -> Option<u8> {
        self.skip_sep();
        let b = *self.bytes.get(self.pos)?;
        b.is_ascii_alphabetic().then_some(b)
    }

    fn next_flag(&mut self) -> Option<bool> {
        self.skip_sep();
        let b = *self.bytes.get(self.pos)?;
        match b {
            b'0' => {
                self.pos += 1;
                Some(false)
            }
            b'1' => {
                self.pos += 1;
                Some(true)
            }
            _ => None,
        }
    }

    fn next_number(&mut self) -> Option<f32> {
        self.skip_sep();
        let start = self.pos;
        if self.pos >= self.bytes.len() {
            return None;
        }
        if matches!(self.bytes[self.pos], b'+' | b'-') {
            self.pos += 1;
        }
        let mut saw_digit = false;
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
            saw_digit = true;
            self.pos += 1;
        }
        if self.pos < self.bytes.len() && self.bytes[self.pos] == b'.' {
            self.pos += 1;
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                saw_digit = true;
                self.pos += 1;
            }
        }
        if !saw_digit {
            self.pos = start;
            return None;
        }
        if self.pos < self.bytes.len() && matches!(self.bytes[self.pos], b'e' | b'E') {
            let exp_start = self.pos;
            self.pos += 1;
            if self.pos < self.bytes.len() && matches!(self.bytes[self.pos], b'+' | b'-') {
                self.pos += 1;
            }
            let mut exp_digits = false;
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                exp_digits = true;
                self.pos += 1;
            }
            if !exp_digits {
                self.pos = exp_start;
            }
        }
        self.src[start..self.pos]
            .parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
    }
}

fn parse_svg_path_data(d: &str) -> Result<Vec<PathCmd>, String> {
    let mut sc = NumberScanner::new(d);
    let mut cmds = Vec::new();
    let mut cur = (0.0f32, 0.0f32);
    let mut start = (0.0f32, 0.0f32);
    let mut last_cubic_ctrl: Option<(f32, f32)> = None;
    let mut last_quad_ctrl: Option<(f32, f32)> = None;
    let mut active_cmd: Option<u8> = None;

    loop {
        if cmds.len() >= MAX_PATH_CMDS {
            return Err(format!("SVG path exceeds command limit ({MAX_PATH_CMDS})"));
        }
        if let Some(cmd) = sc.peek_cmd() {
            sc.pos += 1;
            active_cmd = Some(cmd);
        }
        let Some(cmd) = active_cmd else {
            break;
        };
        match cmd {
            b'M' | b'm' => {
                let (Some(x), Some(y)) = (sc.next_number(), sc.next_number()) else {
                    break;
                };
                let to = if cmd == b'm' {
                    (cur.0 + x, cur.1 + y)
                } else {
                    (x, y)
                };
                cmds.push(PathCmd::MoveTo(pt(to.0, to.1)));
                cur = to;
                start = to;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
                active_cmd = Some(if cmd == b'm' { b'l' } else { b'L' });
            }
            b'L' | b'l' => {
                let (Some(x), Some(y)) = (sc.next_number(), sc.next_number()) else {
                    break;
                };
                let to = if cmd == b'l' {
                    (cur.0 + x, cur.1 + y)
                } else {
                    (x, y)
                };
                cmds.push(PathCmd::LineTo(pt(to.0, to.1)));
                cur = to;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            b'H' | b'h' => {
                let Some(x) = sc.next_number() else {
                    break;
                };
                let to_x = if cmd == b'h' { cur.0 + x } else { x };
                cur.0 = to_x;
                cmds.push(PathCmd::LineTo(pt(cur.0, cur.1)));
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            b'V' | b'v' => {
                let Some(y) = sc.next_number() else {
                    break;
                };
                let to_y = if cmd == b'v' { cur.1 + y } else { y };
                cur.1 = to_y;
                cmds.push(PathCmd::LineTo(pt(cur.0, cur.1)));
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            b'C' | b'c' => {
                let (Some(x1), Some(y1), Some(x2), Some(y2), Some(x), Some(y)) = (
                    sc.next_number(),
                    sc.next_number(),
                    sc.next_number(),
                    sc.next_number(),
                    sc.next_number(),
                    sc.next_number(),
                ) else {
                    break;
                };
                let (c1, c2, to) = if cmd == b'c' {
                    (
                        (cur.0 + x1, cur.1 + y1),
                        (cur.0 + x2, cur.1 + y2),
                        (cur.0 + x, cur.1 + y),
                    )
                } else {
                    ((x1, y1), (x2, y2), (x, y))
                };
                cmds.push(PathCmd::CubicTo {
                    ctrl1: pt(c1.0, c1.1),
                    ctrl2: pt(c2.0, c2.1),
                    end: pt(to.0, to.1),
                });
                cur = to;
                last_cubic_ctrl = Some(c2);
                last_quad_ctrl = None;
            }
            b'S' | b's' => {
                let (Some(x2), Some(y2), Some(x), Some(y)) = (
                    sc.next_number(),
                    sc.next_number(),
                    sc.next_number(),
                    sc.next_number(),
                ) else {
                    break;
                };
                let c1 = match last_cubic_ctrl {
                    Some((px, py)) => (2.0 * cur.0 - px, 2.0 * cur.1 - py),
                    None => cur,
                };
                let (c2, to) = if cmd == b's' {
                    ((cur.0 + x2, cur.1 + y2), (cur.0 + x, cur.1 + y))
                } else {
                    ((x2, y2), (x, y))
                };
                cmds.push(PathCmd::CubicTo {
                    ctrl1: pt(c1.0, c1.1),
                    ctrl2: pt(c2.0, c2.1),
                    end: pt(to.0, to.1),
                });
                cur = to;
                last_cubic_ctrl = Some(c2);
                last_quad_ctrl = None;
            }
            b'Q' | b'q' => {
                let (Some(x1), Some(y1), Some(x), Some(y)) = (
                    sc.next_number(),
                    sc.next_number(),
                    sc.next_number(),
                    sc.next_number(),
                ) else {
                    break;
                };
                let (c1, to) = if cmd == b'q' {
                    ((cur.0 + x1, cur.1 + y1), (cur.0 + x, cur.1 + y))
                } else {
                    ((x1, y1), (x, y))
                };
                cmds.push(PathCmd::QuadTo {
                    ctrl: pt(c1.0, c1.1),
                    end: pt(to.0, to.1),
                });
                cur = to;
                last_quad_ctrl = Some(c1);
                last_cubic_ctrl = None;
            }
            b'T' | b't' => {
                let (Some(x), Some(y)) = (sc.next_number(), sc.next_number()) else {
                    break;
                };
                let c1 = match last_quad_ctrl {
                    Some((px, py)) => (2.0 * cur.0 - px, 2.0 * cur.1 - py),
                    None => cur,
                };
                let to = if cmd == b't' {
                    (cur.0 + x, cur.1 + y)
                } else {
                    (x, y)
                };
                cmds.push(PathCmd::QuadTo {
                    ctrl: pt(c1.0, c1.1),
                    end: pt(to.0, to.1),
                });
                cur = to;
                last_quad_ctrl = Some(c1);
                last_cubic_ctrl = None;
            }
            b'A' | b'a' => {
                let (
                    Some(rx),
                    Some(ry),
                    Some(x_rot),
                    Some(large_arc),
                    Some(sweep),
                    Some(x),
                    Some(y),
                ) = (
                    sc.next_number(),
                    sc.next_number(),
                    sc.next_number(),
                    sc.next_flag(),
                    sc.next_flag(),
                    sc.next_number(),
                    sc.next_number(),
                )
                else {
                    break;
                };
                let to = if cmd == b'a' {
                    (cur.0 + x, cur.1 + y)
                } else {
                    (x, y)
                };
                append_svg_arc(&mut cmds, cur, rx, ry, x_rot, large_arc, sweep, to);
                cur = to;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
            }
            b'Z' | b'z' => {
                cmds.push(PathCmd::Close);
                cur = start;
                last_cubic_ctrl = None;
                last_quad_ctrl = None;
                active_cmd = None;
            }
            _ => return Err(format!("unsupported SVG path command `{}`", cmd as char)),
        }
    }

    Ok(cmds)
}

/// Convert an SVG elliptical arc into <= 4 cubic Bézier segments (W3C SVG F.6.5/F.6.6).
#[allow(clippy::too_many_arguments)]
fn append_svg_arc(
    cmds: &mut Vec<PathCmd>,
    from: (f32, f32),
    mut rx: f32,
    mut ry: f32,
    x_rot_deg: f32,
    large_arc: bool,
    sweep: bool,
    to: (f32, f32),
) {
    if (from.0 - to.0).abs() < 1e-4 && (from.1 - to.1).abs() < 1e-4 {
        return;
    }
    rx = rx.abs();
    ry = ry.abs();
    if rx < 1e-4 || ry < 1e-4 {
        cmds.push(PathCmd::LineTo(pt(to.0, to.1)));
        return;
    }
    let phi = x_rot_deg.to_radians();
    let (sin_p, cos_p) = phi.sin_cos();
    let dx2 = (from.0 - to.0) * 0.5;
    let dy2 = (from.1 - to.1) * 0.5;
    let x1p = cos_p * dx2 + sin_p * dy2;
    let y1p = -sin_p * dx2 + cos_p * dy2;

    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }
    let rx2 = rx * rx;
    let ry2 = ry * ry;
    let x1p2 = x1p * x1p;
    let y1p2 = y1p * y1p;
    let denom = rx2 * y1p2 + ry2 * x1p2;
    if denom < 1e-8 {
        cmds.push(PathCmd::LineTo(pt(to.0, to.1)));
        return;
    }
    let num = (rx2 * ry2 - denom).max(0.0);
    let sign = if large_arc == sweep { -1.0 } else { 1.0 };
    let coef = sign * (num / denom).sqrt();
    let cxp = coef * (rx * y1p / ry);
    let cyp = coef * (-ry * x1p / rx);
    let cx = cos_p * cxp - sin_p * cyp + (from.0 + to.0) * 0.5;
    let cy = sin_p * cxp + cos_p * cyp + (from.1 + to.1) * 0.5;

    let angle = |ux: f32, uy: f32, vx: f32, vy: f32| -> f32 {
        let dot = ux * vx + uy * vy;
        let len = ((ux * ux + uy * uy) * (vx * vx + vy * vy)).sqrt().max(1e-8);
        let c = (dot / len).clamp(-1.0, 1.0);
        let a = c.acos();
        if ux * vy - uy * vx < 0.0 { -a } else { a }
    };
    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;
    let theta1 = angle(1.0, 0.0, ux, uy);
    let mut dtheta = angle(ux, uy, vx, vy);
    if !sweep && dtheta > 0.0 {
        dtheta -= core::f32::consts::TAU;
    } else if sweep && dtheta < 0.0 {
        dtheta += core::f32::consts::TAU;
    }

    let segs = ((dtheta.abs() / core::f32::consts::FRAC_PI_2).ceil() as usize).clamp(1, 4);
    let step = dtheta / segs as f32;
    let alpha = (4.0 / 3.0) * (step * 0.25).tan();

    let map_pt = |ex: f32, ey: f32| -> (f32, f32) {
        (
            cx + cos_p * rx * ex - sin_p * ry * ey,
            cy + sin_p * rx * ex + cos_p * ry * ey,
        )
    };

    for s in 0..segs {
        if cmds.len() >= MAX_PATH_CMDS {
            break;
        }
        let t0 = theta1 + step * s as f32;
        let t1 = t0 + step;
        let (s0, c0) = t0.sin_cos();
        let (s1, c1) = t1.sin_cos();
        let p1 = map_pt(c0 - alpha * s0, s0 + alpha * c0);
        let p2 = map_pt(c1 + alpha * s1, s1 - alpha * c1);
        let p3 = if s + 1 == segs { to } else { map_pt(c1, s1) };
        cmds.push(PathCmd::CubicTo {
            ctrl1: pt(p1.0, p1.1),
            ctrl2: pt(p2.0, p2.1),
            end: pt(p3.0, p3.1),
        });
    }
}
