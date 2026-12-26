//! `gen-mirx vector` — pack a text scene description into a VECTOR chunk.
//!
//! Line-based grammar, one op per line, `#` comments and blank lines
//! ignored:
//!
//!   rect   <x> <y> <w> <h> <radius> <r> <g> <b> <a> <opa>
//!   border <x> <y> <w> <h> <width> <radius> <r> <g> <b> <a> <opa>
//!   line   <x1> <y1> <x2> <y2> <width> <r> <g> <b> <a> <opa>
//!   arc    <cx> <cy> <radius> <start_deg> <end_deg> <width> <r> <g> <b> <a> <opa>
//!   blit   <token> <px> <py> <sx> <sy> [opa <0-255>] [radius <r>] [composite <mode>]
//!          mode is one of: source-over (default) / add / screen / multiply / darken / lighten / difference
//!   group  <tx> <ty> [<opacity>] [disjoint]
//!   endgroup
//!
//! Coordinates are decimal (parsed into 24.8 fixed-point); colours and
//! opacity are 0-255. `<token>` values are single tokens. `fill_path` stays macro-only because the path
//! sub-grammar is awkward in a flat line-oriented file.

use std::fs;
use std::path::PathBuf;

use mirui::render::command::CompositeMode;
use mirui::render::scene::codec::encode_scene;
use mirui::render::scene::{ResourceRef, SceneOp};
use mirui::types::{Color, Fixed, Point, Rect, Transform};
use mirx::{ChunkFlags, ChunkType, Document, extension::Extension};

type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn run(args: &[String]) -> Result {
    let mut input: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--in" => {
                input = Some(PathBuf::from(args.get(i + 1).ok_or("--in needs a value")?));
                i += 2;
            }
            "--out" => {
                out = Some(PathBuf::from(args.get(i + 1).ok_or("--out needs a value")?));
                i += 2;
            }
            other => return Err(format!("unexpected arg: {other}").into()),
        }
    }
    let input = input.ok_or("missing --in")?;
    let out = out.ok_or("missing --out")?;

    let text = fs::read_to_string(&input)?;
    let ops = parse_scene(&text)?;
    let op_count = ops.len();
    let payload = encode_scene(&ops).map_err(|error| format!("encode failed: {error:?}"))?;
    let mut document = Document::new();
    document
        .push_extension(
            Extension::owned(ChunkType::VECTOR, payload).with_flags(ChunkFlags::CRITICAL),
        )
        .map_err(|error| format!("container rejected VECTOR payload: {error:?}"))?;
    let bytes = document
        .finish()
        .map_err(|error| format!("container encoding failed: {error:?}"))?;
    fs::write(&out, bytes.as_ref())?;

    println!(
        "wrote {} bytes to {} ({} ops)",
        bytes.len(),
        out.display(),
        op_count,
    );
    Ok(())
}

fn parse_scene(text: &str) -> Result<Vec<SceneOp>> {
    let mut ops = Vec::new();
    for (lineno, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut f = line.split_whitespace();
        let kind = f.next().unwrap();
        let rest: Vec<&str> = f.collect();
        let op = parse_op(kind, &rest).map_err(|e| format!("line {}: {e}", lineno + 1))?;
        ops.push(op);
    }
    Ok(ops)
}

fn parse_op(kind: &str, a: &[&str]) -> Result<SceneOp> {
    match kind {
        "rect" => {
            expect(a, 10, "rect")?;
            Ok(SceneOp::FillRect {
                area: rect(a, 0)?,
                transform: Transform::IDENTITY,
                quad: None,
                color: color(a, 5)?,
                radius: fixed(a[4])?,
                opa: byte(a[9])?,
            })
        }
        "line" => {
            expect(a, 10, "line")?;
            Ok(SceneOp::Line {
                p1: point(a, 0)?,
                p2: point(a, 2)?,
                transform: Transform::IDENTITY,
                color: color(a, 5)?,
                width: fixed(a[4])?,
                opa: byte(a[9])?,
            })
        }
        "arc" => {
            expect(a, 11, "arc")?;
            Ok(SceneOp::Arc {
                center: point(a, 0)?,
                transform: Transform::IDENTITY,
                radius: fixed(a[2])?,
                start_angle: fixed(a[3])?,
                end_angle: fixed(a[4])?,
                width: fixed(a[5])?,
                color: color(a, 6)?,
                opa: byte(a[10])?,
            })
        }
        "border" => {
            expect(a, 11, "border")?;
            Ok(SceneOp::Border {
                area: rect(a, 0)?,
                transform: Transform::IDENTITY,
                quad: None,
                width: fixed(a[4])?,
                radius: fixed(a[5])?,
                color: color(a, 6)?,
                opa: byte(a[10])?,
                overlay: mirui::render::OverlayKind::None,
            })
        }
        "blit" => {
            if a.len() < 5 {
                return Err(format!("`blit` expects ≥5 args, got {}", a.len()).into());
            }
            let texture = ResourceRef::Token(a[0].to_owned().into());
            let pos = point(a, 1)?;
            let size = point(a, 3)?;
            let mut opa = 255u8;
            let mut radius = Fixed::ZERO;
            let mut composite = CompositeMode::SourceOver;
            let mut i = 5;
            while i < a.len() {
                let key = a[i];
                let val = a
                    .get(i + 1)
                    .ok_or_else(|| format!("`blit {key}` expects a value"))?;
                match key {
                    "opa" => opa = byte(val)?,
                    "radius" => radius = fixed(val)?,
                    "composite" => composite = composite_from_token(val)?,
                    other => return Err(format!("unknown blit option `{other}`").into()),
                }
                i += 2;
            }
            Ok(SceneOp::Blit {
                texture,
                pos,
                size,
                transform: Transform::IDENTITY,
                quad: None,
                src_rect: None,
                opa,
                radius,
                composite,
            })
        }
        "group" => {
            if a.len() < 2 || a.len() > 4 {
                return Err(format!("`group` expects 2..=4 args, got {}", a.len()).into());
            }
            let opacity = if a.len() >= 3 {
                Some(byte(a[2])?)
            } else {
                None
            };
            let disjoint_hint = a.len() == 4 && a[3] == "disjoint";
            if a.len() == 4 && !disjoint_hint {
                return Err(
                    format!("`group` 4th arg must be literal `disjoint`, got `{}`", a[3]).into(),
                );
            }
            Ok(SceneOp::GroupBegin {
                transform: Some(Transform::translate(fixed(a[0])?, fixed(a[1])?)),
                projective: None,
                opacity,
                clip: None,
                mask: None,
                filter: None,
                disjoint_hint,
            })
        }
        "endgroup" => {
            expect(a, 0, "endgroup")?;
            Ok(SceneOp::GroupEnd)
        }
        other => Err(format!("unknown op `{other}`").into()),
    }
}

fn expect(a: &[&str], n: usize, kind: &str) -> Result {
    if a.len() != n {
        return Err(format!("`{kind}` expects {n} args, got {}", a.len()).into());
    }
    Ok(())
}

fn fixed(s: &str) -> Result<Fixed> {
    Ok(Fixed::from_f32(s.parse::<f32>()?))
}

fn byte(s: &str) -> Result<u8> {
    Ok(s.parse::<u8>()?)
}

fn point(a: &[&str], i: usize) -> Result<Point> {
    Ok(Point {
        x: fixed(a[i])?,
        y: fixed(a[i + 1])?,
    })
}

fn rect(a: &[&str], i: usize) -> Result<Rect> {
    Ok(Rect {
        x: fixed(a[i])?,
        y: fixed(a[i + 1])?,
        w: fixed(a[i + 2])?,
        h: fixed(a[i + 3])?,
    })
}

fn color(a: &[&str], i: usize) -> Result<Color> {
    Ok(Color {
        r: byte(a[i])?,
        g: byte(a[i + 1])?,
        b: byte(a[i + 2])?,
        a: byte(a[i + 3])?,
    })
}

fn composite_from_token(s: &str) -> Result<CompositeMode> {
    Ok(match s {
        "source-over" | "source_over" | "sourceover" => CompositeMode::SourceOver,
        "add" => CompositeMode::Add,
        "screen" => CompositeMode::Screen,
        "multiply" => CompositeMode::Multiply,
        "darken" => CompositeMode::Darken,
        "lighten" => CompositeMode::Lighten,
        "difference" => CompositeMode::Difference,
        other => return Err(format!("unknown composite mode `{other}`").into()),
    })
}

#[cfg(test)]
#[path = "../../tests/unit/gen_mirx/vector.rs"]
mod tests;
