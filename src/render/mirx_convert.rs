use alloc::borrow::Cow;
use alloc::vec::Vec;

use crate::render::command::CompositeMode;
use crate::render::paint::{
    GradientStop, GradientUnits, LinearGradient, Paint, RadialGradient, SpreadMode,
};
use crate::render::path::{Path, PathCmd};
use crate::render::raster::{FillRule, LineCap, LineJoin};
use crate::render::scene::{PosedGlyphBuffer, ResourceRef, Scene, SceneOp};
use crate::types::{Color, Fixed, Fixed64, Point, Rect, Transform, Transform3D, fixed::storage};

#[mirui::native(name = "From_MirxFixed_for_Fixed")]
impl From<mirx::types::Fixed> for Fixed {
    fn from(v: mirx::types::Fixed) -> Self {
        storage::from_mirx(v)
    }
}

#[mirui::native(name = "From_Fixed_for_MirxFixed")]
impl From<Fixed> for mirx::types::Fixed {
    fn from(v: Fixed) -> Self {
        storage::to_mirx(v)
    }
}

#[mirui::native(name = "From_MirxFixed64_for_Fixed64")]
impl From<mirx::types::Fixed64> for Fixed64 {
    fn from(value: mirx::types::Fixed64) -> Self {
        storage::from_mirx64(value)
    }
}

#[mirui::native(name = "From_Fixed64_for_MirxFixed64")]
impl From<Fixed64> for mirx::types::Fixed64 {
    fn from(value: Fixed64) -> Self {
        storage::to_mirx64(value)
    }
}

#[mirui::native(name = "From_MirxPoint_for_Point")]
impl From<mirx::types::Point> for Point {
    fn from(p: mirx::types::Point) -> Self {
        Self {
            x: p.x.into(),
            y: p.y.into(),
        }
    }
}

#[mirui::native(name = "From_Point_for_MirxPoint")]
impl From<Point> for mirx::types::Point {
    fn from(p: Point) -> Self {
        Self {
            x: p.x.into(),
            y: p.y.into(),
        }
    }
}

#[mirui::native(name = "From_MirxRect_for_Rect")]
impl From<mirx::types::Rect> for Rect {
    fn from(r: mirx::types::Rect) -> Self {
        Self {
            x: r.x.into(),
            y: r.y.into(),
            w: r.w.into(),
            h: r.h.into(),
        }
    }
}

#[mirui::native(name = "From_Rect_for_MirxRect")]
impl From<Rect> for mirx::types::Rect {
    fn from(r: Rect) -> Self {
        Self {
            x: r.x.into(),
            y: r.y.into(),
            w: r.w.into(),
            h: r.h.into(),
        }
    }
}

#[mirui::native(name = "From_MirxTransform_for_Transform")]
impl From<mirx::types::Transform> for Transform {
    fn from(t: mirx::types::Transform) -> Self {
        Self {
            m00: t.m00.into(),
            m01: t.m01.into(),
            tx: t.tx.into(),
            m10: t.m10.into(),
            m11: t.m11.into(),
            ty: t.ty.into(),
        }
    }
}

#[mirui::native(name = "From_Transform_for_MirxTransform")]
impl From<Transform> for mirx::types::Transform {
    fn from(t: Transform) -> Self {
        Self {
            m00: t.m00.into(),
            m01: t.m01.into(),
            tx: t.tx.into(),
            m10: t.m10.into(),
            m11: t.m11.into(),
            ty: t.ty.into(),
        }
    }
}

#[mirui::native(name = "From_MirxTransform3D_for_Transform3D")]
impl From<mirx::types::Transform3D> for Transform3D {
    fn from(value: mirx::types::Transform3D) -> Self {
        Self {
            m00: value.m00.into(),
            m01: value.m01.into(),
            m02: value.m02.into(),
            m10: value.m10.into(),
            m11: value.m11.into(),
            m12: value.m12.into(),
            m20: value.m20.into(),
            m21: value.m21.into(),
            m22: value.m22.into(),
        }
    }
}

#[mirui::native(name = "From_Transform3D_for_MirxTransform3D")]
impl From<Transform3D> for mirx::types::Transform3D {
    fn from(value: Transform3D) -> Self {
        Self {
            m00: value.m00.into(),
            m01: value.m01.into(),
            m02: value.m02.into(),
            m10: value.m10.into(),
            m11: value.m11.into(),
            m12: value.m12.into(),
            m20: value.m20.into(),
            m21: value.m21.into(),
            m22: value.m22.into(),
        }
    }
}

#[mirui::native(name = "From_MirxColor_for_Color")]
impl From<mirx::types::Color> for Color {
    fn from(c: mirx::types::Color) -> Self {
        Self {
            r: c.r,
            g: c.g,
            b: c.b,
            a: c.a,
        }
    }
}

#[mirui::native(name = "From_Color_for_MirxColor")]
impl From<Color> for mirx::types::Color {
    fn from(c: Color) -> Self {
        Self {
            r: c.r,
            g: c.g,
            b: c.b,
            a: c.a,
        }
    }
}

impl From<mirx::scene::PathCmd> for PathCmd {
    fn from(c: mirx::scene::PathCmd) -> Self {
        match c {
            mirx::scene::PathCmd::MoveTo(p) => Self::MoveTo(p.into()),
            mirx::scene::PathCmd::LineTo(p) => Self::LineTo(p.into()),
            mirx::scene::PathCmd::QuadTo { ctrl, end } => Self::QuadTo {
                ctrl: ctrl.into(),
                end: end.into(),
            },
            mirx::scene::PathCmd::CubicTo { ctrl1, ctrl2, end } => Self::CubicTo {
                ctrl1: ctrl1.into(),
                ctrl2: ctrl2.into(),
                end: end.into(),
            },
            mirx::scene::PathCmd::Close => Self::Close,
        }
    }
}

impl From<PathCmd> for mirx::scene::PathCmd {
    fn from(c: PathCmd) -> Self {
        match c {
            PathCmd::MoveTo(p) => Self::MoveTo(p.into()),
            PathCmd::LineTo(p) => Self::LineTo(p.into()),
            PathCmd::QuadTo { ctrl, end } => Self::QuadTo {
                ctrl: ctrl.into(),
                end: end.into(),
            },
            PathCmd::CubicTo { ctrl1, ctrl2, end } => Self::CubicTo {
                ctrl1: ctrl1.into(),
                ctrl2: ctrl2.into(),
                end: end.into(),
            },
            PathCmd::Close => Self::Close,
        }
    }
}

impl From<mirx::scene::Path> for Path {
    fn from(p: mirx::scene::Path) -> Self {
        let cmds: Vec<PathCmd> = p.cmds.into_iter().map(Into::into).collect();
        Self {
            cmds: Cow::Owned(cmds),
        }
    }
}

impl From<Path> for mirx::scene::Path {
    fn from(p: Path) -> Self {
        let cmds: Vec<mirx::scene::PathCmd> =
            p.cmds.into_owned().into_iter().map(Into::into).collect();
        Self::from_cmds(cmds)
    }
}

impl From<mirx::scene::ResourceRef> for ResourceRef {
    fn from(r: mirx::scene::ResourceRef) -> Self {
        match r {
            mirx::scene::ResourceRef::Token(s) => Self::Token(Cow::Owned(s)),
            mirx::scene::ResourceRef::Index(i) => Self::Index(i),
            mirx::scene::ResourceRef::Inline(p) => Self::Inline(p.into()),
        }
    }
}

impl From<ResourceRef> for mirx::scene::ResourceRef {
    fn from(r: ResourceRef) -> Self {
        match r {
            ResourceRef::Token(s) => Self::Token(s.into_owned()),
            ResourceRef::Index(i) => Self::Index(i),
            ResourceRef::Inline(p) => Self::Inline(p.into()),
        }
    }
}

impl From<mirx::scene::FillRule> for FillRule {
    fn from(r: mirx::scene::FillRule) -> Self {
        match r {
            mirx::scene::FillRule::EvenOdd => Self::EvenOdd,
            mirx::scene::FillRule::NonZero => Self::NonZero,
        }
    }
}

impl From<FillRule> for mirx::scene::FillRule {
    fn from(r: FillRule) -> Self {
        match r {
            FillRule::EvenOdd => Self::EvenOdd,
            FillRule::NonZero => Self::NonZero,
        }
    }
}

impl From<mirx::scene::LineCap> for LineCap {
    fn from(cap: mirx::scene::LineCap) -> Self {
        match cap {
            mirx::scene::LineCap::Butt => Self::Butt,
            mirx::scene::LineCap::Round => Self::Round,
            mirx::scene::LineCap::Square => Self::Square,
        }
    }
}

impl From<LineCap> for mirx::scene::LineCap {
    fn from(cap: LineCap) -> Self {
        match cap {
            LineCap::Butt => Self::Butt,
            LineCap::Round => Self::Round,
            LineCap::Square => Self::Square,
        }
    }
}

impl From<mirx::scene::LineJoin> for LineJoin {
    fn from(join: mirx::scene::LineJoin) -> Self {
        match join {
            mirx::scene::LineJoin::Miter => Self::Miter,
            mirx::scene::LineJoin::Round => Self::Round,
            mirx::scene::LineJoin::Bevel => Self::Bevel,
        }
    }
}

impl From<LineJoin> for mirx::scene::LineJoin {
    fn from(join: LineJoin) -> Self {
        match join {
            LineJoin::Miter => Self::Miter,
            LineJoin::Round => Self::Round,
            LineJoin::Bevel => Self::Bevel,
        }
    }
}

impl From<mirx::scene::SpreadMode> for SpreadMode {
    fn from(mode: mirx::scene::SpreadMode) -> Self {
        match mode {
            mirx::scene::SpreadMode::Pad => Self::Pad,
            mirx::scene::SpreadMode::Reflect => Self::Reflect,
            mirx::scene::SpreadMode::Repeat => Self::Repeat,
        }
    }
}

impl From<SpreadMode> for mirx::scene::SpreadMode {
    fn from(mode: SpreadMode) -> Self {
        match mode {
            SpreadMode::Pad => Self::Pad,
            SpreadMode::Reflect => Self::Reflect,
            SpreadMode::Repeat => Self::Repeat,
        }
    }
}

impl From<mirx::scene::GradientUnits> for GradientUnits {
    fn from(units: mirx::scene::GradientUnits) -> Self {
        match units {
            mirx::scene::GradientUnits::UserSpaceOnUse => Self::UserSpaceOnUse,
            mirx::scene::GradientUnits::ObjectBoundingBox => Self::ObjectBoundingBox,
        }
    }
}

impl From<GradientUnits> for mirx::scene::GradientUnits {
    fn from(units: GradientUnits) -> Self {
        match units {
            GradientUnits::UserSpaceOnUse => Self::UserSpaceOnUse,
            GradientUnits::ObjectBoundingBox => Self::ObjectBoundingBox,
        }
    }
}

impl From<mirx::scene::GradientStop> for GradientStop {
    fn from(stop: mirx::scene::GradientStop) -> Self {
        Self {
            offset: stop.offset.into(),
            color: stop.color.into(),
        }
    }
}

impl From<GradientStop> for mirx::scene::GradientStop {
    fn from(stop: GradientStop) -> Self {
        Self {
            offset: stop.offset.into(),
            color: stop.color.into(),
        }
    }
}

impl From<mirx::scene::LinearGradient> for LinearGradient {
    fn from(gradient: mirx::scene::LinearGradient) -> Self {
        Self {
            start: gradient.start.into(),
            end: gradient.end.into(),
            stops: Cow::Owned(gradient.stops.iter().copied().map(Into::into).collect()),
            spread: gradient.spread.into(),
            units: gradient.units.into(),
            transform: gradient.transform.into(),
        }
    }
}

impl From<LinearGradient> for mirx::scene::LinearGradient {
    fn from(gradient: LinearGradient) -> Self {
        Self {
            start: gradient.start.into(),
            end: gradient.end.into(),
            stops: Cow::Owned(gradient.stops.iter().copied().map(Into::into).collect()),
            spread: gradient.spread.into(),
            units: gradient.units.into(),
            transform: gradient.transform.into(),
        }
    }
}

impl From<mirx::scene::RadialGradient> for RadialGradient {
    fn from(gradient: mirx::scene::RadialGradient) -> Self {
        Self {
            center: gradient.center.into(),
            radius: gradient.radius.into(),
            focal: gradient.focal.into(),
            focal_radius: gradient.focal_radius.into(),
            stops: Cow::Owned(gradient.stops.iter().copied().map(Into::into).collect()),
            spread: gradient.spread.into(),
            units: gradient.units.into(),
            transform: gradient.transform.into(),
        }
    }
}

impl From<RadialGradient> for mirx::scene::RadialGradient {
    fn from(gradient: RadialGradient) -> Self {
        Self {
            center: gradient.center.into(),
            radius: gradient.radius.into(),
            focal: gradient.focal.into(),
            focal_radius: gradient.focal_radius.into(),
            stops: Cow::Owned(gradient.stops.iter().copied().map(Into::into).collect()),
            spread: gradient.spread.into(),
            units: gradient.units.into(),
            transform: gradient.transform.into(),
        }
    }
}

impl From<mirx::scene::Paint> for Paint {
    fn from(paint: mirx::scene::Paint) -> Self {
        match paint {
            mirx::scene::Paint::Color(color) => Self::Color(color.into()),
            mirx::scene::Paint::LinearGradient(gradient) => Self::LinearGradient(gradient.into()),
            mirx::scene::Paint::RadialGradient(gradient) => Self::RadialGradient(gradient.into()),
        }
    }
}

impl From<Paint> for mirx::scene::Paint {
    fn from(paint: Paint) -> Self {
        match paint {
            Paint::Color(color) => Self::Color(color.into()),
            Paint::LinearGradient(gradient) => Self::LinearGradient(gradient.into()),
            Paint::RadialGradient(gradient) => Self::RadialGradient(gradient.into()),
        }
    }
}

impl From<mirx::scene::CompositeMode> for CompositeMode {
    fn from(m: mirx::scene::CompositeMode) -> Self {
        match m {
            mirx::scene::CompositeMode::SourceOver => Self::SourceOver,
            mirx::scene::CompositeMode::Add => Self::Add,
            mirx::scene::CompositeMode::Screen => Self::Screen,
            mirx::scene::CompositeMode::Multiply => Self::Multiply,
            mirx::scene::CompositeMode::Darken => Self::Darken,
            mirx::scene::CompositeMode::Lighten => Self::Lighten,
            mirx::scene::CompositeMode::Difference => Self::Difference,
        }
    }
}

impl From<CompositeMode> for mirx::scene::CompositeMode {
    fn from(m: CompositeMode) -> Self {
        match m {
            CompositeMode::SourceOver => Self::SourceOver,
            CompositeMode::Add => Self::Add,
            CompositeMode::Screen => Self::Screen,
            CompositeMode::Multiply => Self::Multiply,
            CompositeMode::Darken => Self::Darken,
            CompositeMode::Lighten => Self::Lighten,
            CompositeMode::Difference => Self::Difference,
        }
    }
}

impl From<mirx::scene::SceneOp> for SceneOp {
    fn from(op: mirx::scene::SceneOp) -> Self {
        match op {
            mirx::scene::SceneOp::GroupBegin {
                transform,
                projective,
                opacity,
                clip,
                mask,
                filter,
                disjoint_hint,
            } => Self::GroupBegin {
                transform: transform.map(Into::into),
                projective: projective.map(Into::into),
                opacity,
                clip: clip.map(Into::into),
                mask: mask.map(Into::into),
                filter: filter.map(Into::into),
                disjoint_hint,
            },
            mirx::scene::SceneOp::GroupEnd => Self::GroupEnd,
            mirx::scene::SceneOp::PushClip {
                path,
                transform,
                fill_rule,
            } => Self::PushClip {
                path: path.into(),
                transform: transform.into(),
                fill_rule: fill_rule.into(),
            },
            mirx::scene::SceneOp::PopClip => Self::PopClip,
            mirx::scene::SceneOp::FillPath {
                path,
                transform,
                paint,
                opa,
                fill_rule,
            } => Self::FillPath {
                path: path.into(),
                transform: transform.into(),
                paint: paint.into(),
                opa,
                fill_rule: fill_rule.into(),
            },
            mirx::scene::SceneOp::StrokePath {
                path,
                transform,
                paint,
                width,
                opa,
                line_cap,
                line_join,
                miter_limit,
                dash,
            } => Self::StrokePath {
                path: path.into(),
                transform: transform.into(),
                paint: paint.into(),
                width: width.into(),
                opa,
                line_cap: line_cap.into(),
                line_join: line_join.into(),
                miter_limit: miter_limit.into(),
                dash: dash
                    .iter()
                    .copied()
                    .map(Into::into)
                    .collect::<alloc::vec::Vec<_>>()
                    .into(),
            },
            mirx::scene::SceneOp::FillRect {
                area,
                transform,
                quad,
                color,
                radius,
                opa,
            } => Self::FillRect {
                area: area.into(),
                transform: transform.into(),
                quad: quad.map(|q| [q[0].into(), q[1].into(), q[2].into(), q[3].into()]),
                color: color.into(),
                radius: radius.into(),
                opa,
            },
            mirx::scene::SceneOp::Border {
                area,
                transform,
                quad,
                color,
                width,
                radius,
                opa,
                overlay,
            } => Self::Border {
                area: area.into(),
                transform: transform.into(),
                quad: quad.map(|q| [q[0].into(), q[1].into(), q[2].into(), q[3].into()]),
                color: color.into(),
                width: width.into(),
                radius: radius.into(),
                opa,
                overlay: match overlay {
                    mirx::scene::OverlayKind::None => crate::render::OverlayKind::None,
                    mirx::scene::OverlayKind::Frame => crate::render::OverlayKind::Frame,
                    mirx::scene::OverlayKind::FocusAccent => {
                        crate::render::OverlayKind::FocusAccent
                    }
                },
            },
            mirx::scene::SceneOp::GlyphRun {
                font,
                ppem,
                pos,
                transform,
                color,
                style,
                opa,
                glyphs,
            } => Self::GlyphRun {
                font: font.into(),
                ppem,
                pos: pos.into(),
                transform: transform.into(),
                color: color.into(),
                style: glyph_style_from_mirx(style),
                opa,
                glyphs: glyphs
                    .into_iter()
                    .map(|glyph| {
                        textflow::shaping::PositionedGlyph::new(
                            crate::render::font::GlyphId::new(glyph.glyph_id()),
                            textflow::shaping::FlowPoint {
                                x: crate::types::fixed::to_textflow(glyph.origin().x.into()),
                                y: crate::types::fixed::to_textflow(glyph.origin().y.into()),
                            },
                        )
                        .with_offset(textflow::shaping::FlowPoint {
                            x: crate::types::fixed::to_textflow(glyph.offset().x.into()),
                            y: crate::types::fixed::to_textflow(glyph.offset().y.into()),
                        })
                    })
                    .collect::<alloc::vec::Vec<_>>()
                    .into(),
            },
            mirx::scene::SceneOp::PosedGlyphRun {
                font,
                ppem,
                pos,
                transform,
                color,
                style,
                opa,
                glyphs,
            } => {
                let mut positioned = Vec::with_capacity(glyphs.len());
                let mut frames = Vec::with_capacity(glyphs.len());
                for glyph in glyphs {
                    positioned.push(textflow::shaping::PositionedGlyph::new(
                        crate::render::font::GlyphId::new(glyph.glyph_id()),
                        textflow::shaping::FlowPoint { x: 0, y: 0 },
                    ));
                    frames.push(textflow::placement::GlyphFrame {
                        local_origin: textflow::shaping::FlowPoint {
                            x: crate::types::fixed::to_textflow(glyph.origin().x.into()),
                            y: crate::types::fixed::to_textflow(glyph.origin().y.into()),
                        },
                        unit_tangent: textflow::shaping::FlowPoint {
                            x: crate::types::fixed::to_textflow(glyph.tangent().x.into()),
                            y: crate::types::fixed::to_textflow(glyph.tangent().y.into()),
                        },
                    });
                }
                Self::PosedGlyphRun {
                    font: font.into(),
                    ppem,
                    pos: pos.into(),
                    transform: transform.into(),
                    color: color.into(),
                    style: glyph_style_from_mirx(style),
                    opa,
                    glyphs: PosedGlyphBuffer::new(positioned, frames)
                        .expect("decoded glyph pose lengths match"),
                }
            }
            mirx::scene::SceneOp::Line {
                p1,
                p2,
                transform,
                color,
                width,
                opa,
            } => Self::Line {
                p1: p1.into(),
                p2: p2.into(),
                transform: transform.into(),
                color: color.into(),
                width: width.into(),
                opa,
            },
            mirx::scene::SceneOp::Arc {
                center,
                transform,
                radius,
                start_angle,
                end_angle,
                color,
                width,
                opa,
            } => Self::Arc {
                center: center.into(),
                transform: transform.into(),
                radius: radius.into(),
                start_angle: start_angle.into(),
                end_angle: end_angle.into(),
                color: color.into(),
                width: width.into(),
                opa,
            },
            mirx::scene::SceneOp::Blit {
                texture,
                pos,
                size,
                transform,
                quad,
                src_rect,
                opa,
                radius,
                composite,
            } => Self::Blit {
                texture: texture.into(),
                pos: pos.into(),
                size: size.into(),
                transform: transform.into(),
                quad: quad.map(|q| [q[0].into(), q[1].into(), q[2].into(), q[3].into()]),
                src_rect: src_rect.map(Into::into),
                opa,
                radius: radius.into(),
                composite: composite.into(),
            },
        }
    }
}

impl From<SceneOp> for mirx::scene::SceneOp {
    fn from(op: SceneOp) -> Self {
        match op {
            SceneOp::GroupBegin {
                transform,
                projective,
                opacity,
                clip,
                mask,
                filter,
                disjoint_hint,
            } => Self::GroupBegin {
                transform: transform.map(Into::into),
                projective: projective.map(Into::into),
                opacity,
                clip: clip.map(Into::into),
                mask: mask.map(Into::into),
                filter: filter.map(Into::into),
                disjoint_hint,
            },
            SceneOp::GroupEnd => Self::GroupEnd,
            SceneOp::PushClip {
                path,
                transform,
                fill_rule,
            } => Self::PushClip {
                path: path.into(),
                transform: transform.into(),
                fill_rule: fill_rule.into(),
            },
            SceneOp::PopClip => Self::PopClip,
            SceneOp::FillPath {
                path,
                transform,
                paint,
                opa,
                fill_rule,
            } => Self::FillPath {
                path: path.into(),
                transform: transform.into(),
                paint: paint.into(),
                opa,
                fill_rule: fill_rule.into(),
            },
            SceneOp::StrokePath {
                path,
                transform,
                paint,
                width,
                opa,
                line_cap,
                line_join,
                miter_limit,
                dash,
            } => Self::StrokePath {
                path: path.into(),
                transform: transform.into(),
                paint: paint.into(),
                width: width.into(),
                opa,
                line_cap: line_cap.into(),
                line_join: line_join.into(),
                miter_limit: miter_limit.into(),
                dash: dash
                    .iter()
                    .copied()
                    .map(Into::into)
                    .collect::<alloc::vec::Vec<_>>()
                    .into(),
            },
            SceneOp::FillRect {
                area,
                transform,
                quad,
                color,
                radius,
                opa,
            } => Self::FillRect {
                area: area.into(),
                transform: transform.into(),
                quad: quad.map(|q| [q[0].into(), q[1].into(), q[2].into(), q[3].into()]),
                color: color.into(),
                radius: radius.into(),
                opa,
            },
            SceneOp::Border {
                area,
                transform,
                quad,
                color,
                width,
                radius,
                opa,
                overlay,
            } => Self::Border {
                area: area.into(),
                transform: transform.into(),
                quad: quad.map(|q| [q[0].into(), q[1].into(), q[2].into(), q[3].into()]),
                color: color.into(),
                width: width.into(),
                radius: radius.into(),
                opa,
                overlay: match overlay {
                    crate::render::OverlayKind::None => mirx::scene::OverlayKind::None,
                    crate::render::OverlayKind::Frame => mirx::scene::OverlayKind::Frame,
                    crate::render::OverlayKind::FocusAccent => {
                        mirx::scene::OverlayKind::FocusAccent
                    }
                },
            },
            SceneOp::GlyphRun {
                font,
                ppem,
                pos,
                transform,
                color,
                style,
                opa,
                glyphs,
            } => Self::GlyphRun {
                font: font.into(),
                ppem,
                pos: pos.into(),
                transform: transform.into(),
                color: color.into(),
                style: glyph_style_to_mirx(style),
                opa,
                glyphs: glyphs
                    .iter()
                    .map(|glyph| {
                        mirx::scene::GlyphPlacement::new(
                            glyph.glyph_id().value(),
                            mirx::types::Point::new(
                                crate::types::fixed::from_textflow(glyph.origin.x).into(),
                                crate::types::fixed::from_textflow(glyph.origin.y).into(),
                            ),
                        )
                        .with_offset(mirx::types::Point::new(
                            crate::types::fixed::from_textflow(glyph.offset.x).into(),
                            crate::types::fixed::from_textflow(glyph.offset.y).into(),
                        ))
                    })
                    .collect(),
            },
            SceneOp::PosedGlyphRun {
                font,
                ppem,
                pos,
                transform,
                color,
                style,
                opa,
                glyphs,
            } => Self::PosedGlyphRun {
                font: font.into(),
                ppem,
                pos: pos.into(),
                transform: transform.into(),
                color: color.into(),
                style: glyph_style_to_mirx(style),
                opa,
                glyphs: glyphs
                    .glyphs()
                    .iter()
                    .zip(glyphs.frames())
                    .map(|(glyph, frame)| {
                        mirx::scene::GlyphPose::new(
                            glyph.glyph_id().value(),
                            mirx::types::Point::new(
                                crate::types::fixed::from_textflow(frame.local_origin.x).into(),
                                crate::types::fixed::from_textflow(frame.local_origin.y).into(),
                            ),
                            mirx::types::Point::new(
                                crate::types::fixed::from_textflow(frame.unit_tangent.x).into(),
                                crate::types::fixed::from_textflow(frame.unit_tangent.y).into(),
                            ),
                        )
                    })
                    .collect(),
            },
            SceneOp::Line {
                p1,
                p2,
                transform,
                color,
                width,
                opa,
            } => Self::Line {
                p1: p1.into(),
                p2: p2.into(),
                transform: transform.into(),
                color: color.into(),
                width: width.into(),
                opa,
            },
            SceneOp::Arc {
                center,
                transform,
                radius,
                start_angle,
                end_angle,
                color,
                width,
                opa,
            } => Self::Arc {
                center: center.into(),
                transform: transform.into(),
                radius: radius.into(),
                start_angle: start_angle.into(),
                end_angle: end_angle.into(),
                color: color.into(),
                width: width.into(),
                opa,
            },
            SceneOp::Blit {
                texture,
                pos,
                size,
                transform,
                quad,
                src_rect,
                opa,
                radius,
                composite,
            } => Self::Blit {
                texture: texture.into(),
                pos: pos.into(),
                size: size.into(),
                transform: transform.into(),
                quad: quad.map(|q| [q[0].into(), q[1].into(), q[2].into(), q[3].into()]),
                src_rect: src_rect.map(Into::into),
                opa,
                radius: radius.into(),
                composite: composite.into(),
            },
        }
    }
}

fn underline_style_from_mirx(style: mirx::scene::UnderlineStyle) -> crate::render::UnderlineStyle {
    match style {
        mirx::scene::UnderlineStyle::Single => crate::render::UnderlineStyle::Single,
        mirx::scene::UnderlineStyle::Double => crate::render::UnderlineStyle::Double,
        mirx::scene::UnderlineStyle::Curly => crate::render::UnderlineStyle::Curly,
        mirx::scene::UnderlineStyle::Dotted => crate::render::UnderlineStyle::Dotted,
        mirx::scene::UnderlineStyle::Dashed => crate::render::UnderlineStyle::Dashed,
    }
}

fn underline_style_to_mirx(style: crate::render::UnderlineStyle) -> mirx::scene::UnderlineStyle {
    match style {
        crate::render::UnderlineStyle::Single => mirx::scene::UnderlineStyle::Single,
        crate::render::UnderlineStyle::Double => mirx::scene::UnderlineStyle::Double,
        crate::render::UnderlineStyle::Curly => mirx::scene::UnderlineStyle::Curly,
        crate::render::UnderlineStyle::Dotted => mirx::scene::UnderlineStyle::Dotted,
        crate::render::UnderlineStyle::Dashed => mirx::scene::UnderlineStyle::Dashed,
    }
}

fn glyph_style_from_mirx(style: mirx::scene::GlyphStyle) -> crate::render::GlyphStyle {
    let underline = style
        .underline_spec()
        .map(|ul| crate::render::GlyphUnderline {
            style: underline_style_from_mirx(ul.style),
            color: ul.color.map(Into::into),
        });
    crate::render::GlyphStyle::from_raw(style.bits(), underline)
}

fn glyph_style_to_mirx(style: crate::render::GlyphStyle) -> mirx::scene::GlyphStyle {
    let underline = style
        .underline_spec()
        .map(|ul| mirx::scene::GlyphUnderline {
            style: underline_style_to_mirx(ul.style),
            color: ul.color.map(Into::into),
        });
    mirx::scene::GlyphStyle::from_raw(style.bits(), underline)
}

impl From<mirx::scene::Scene> for Scene {
    fn from(s: mirx::scene::Scene) -> Self {
        let ops: Vec<SceneOp> = s.ops.into_iter().map(Into::into).collect();
        Self { ops }
    }
}

impl From<Scene> for mirx::scene::Scene {
    fn from(s: Scene) -> Self {
        Self::from_ops(s.ops.into_iter().map(Into::into).collect())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/render/mirx_convert.rs"]
mod tests;
