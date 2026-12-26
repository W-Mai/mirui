use alloc::vec::Vec;

use crate::ecs::{Entity, World};
use crate::render::command::DrawCommand;
use crate::types::{Fixed, Point, Rect, Transform};
use crate::ui::theme::ThemedColor;

/// Logical drawing coordinate dimensions for a [`Canvas`].
///
/// [`CanvasViewBox::NONE`] (`0 × 0`, the default) disables view-box scaling and draws
/// directly in widget-rect coordinates. Accepts `(width, height)` tuples via [`From`]
/// (e.g. `Canvas (view_box: (240, 100))`) so author code draws in a stable 1:1 coordinate
/// space across GUI and non-square-pixel surfaces (such as 1×1 cell-native TUI).
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CanvasViewBox {
    pub width: Fixed,
    pub height: Fixed,
}

#[mirui::native]
impl CanvasViewBox {
    /// Disabled view box (`0 × 0`): draw directly in widget-rect coordinates.
    #[native(skip)]
    pub const NONE: Self = Self {
        width: Fixed::ZERO,
        height: Fixed::ZERO,
    };

    pub fn new(width: impl Into<Fixed>, height: impl Into<Fixed>) -> Self {
        Self {
            width: width.into(),
            height: height.into(),
        }
    }

    /// Returns `true` when both `width` and `height` are strictly positive.
    pub const fn is_active(self) -> bool {
        self.width.to_bits() > 0 && self.height.to_bits() > 0
    }
}

impl<W: Into<Fixed>, H: Into<Fixed>> From<(W, H)> for CanvasViewBox {
    fn from((w, h): (W, H)) -> Self {
        Self {
            width: w.into(),
            height: h.into(),
        }
    }
}

/// How a [`Canvas`] maps an explicit [`view_box`][Canvas::with_view_box] into its layout rect.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CanvasFit {
    /// Scale uniformly in physical visual space (respecting `DisplayInfo::pixel_aspect`) and
    /// center inside the layout rect, preserving 1:1 circles and angles (default).
    #[default]
    Contain,
    /// Scale uniformly in physical visual space to fill the entire layout rect, clipping overflow.
    Cover,
    /// Stretch independently to fill the layout rect without letterboxing.
    Stretch,
}

/// Retained 2D vector primitive rendered inside a [`Canvas`] widget's local
/// coordinate space (origin at the widget's top-left corner).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanvasOp {
    FillRect {
        x: Fixed,
        y: Fixed,
        w: Fixed,
        h: Fixed,
        radius: Fixed,
        color: ThemedColor,
    },
    StrokeRect {
        x: Fixed,
        y: Fixed,
        w: Fixed,
        h: Fixed,
        radius: Fixed,
        width: Fixed,
        color: ThemedColor,
    },
    FillCircle {
        cx: Fixed,
        cy: Fixed,
        r: Fixed,
        color: ThemedColor,
    },
    StrokeCircle {
        cx: Fixed,
        cy: Fixed,
        r: Fixed,
        width: Fixed,
        color: ThemedColor,
    },
    Line {
        x1: Fixed,
        y1: Fixed,
        x2: Fixed,
        y2: Fixed,
        width: Fixed,
        color: ThemedColor,
    },
    Arc {
        cx: Fixed,
        cy: Fixed,
        r: Fixed,
        start_deg: Fixed,
        end_deg: Fixed,
        width: Fixed,
        color: ThemedColor,
    },
}

/// Lightweight retained 2D drawing surface for both native Rust and `mirvm`
/// dynamic modules. Reuses its internal `Vec<CanvasOp>` across frames via
/// [`Canvas::clear`] to keep steady-state heap allocations at zero.
#[crate::component]
#[mirui::native(opaque, component)]
#[derive(Clone)]
pub struct Canvas {
    #[native(skip)]
    pub ops: Vec<CanvasOp>,
    #[native(skip)]
    pub view_box: CanvasViewBox,
    #[native(skip)]
    pub fit: CanvasFit,
}

#[mirui::native]
impl Default for Canvas {
    fn default() -> Self {
        Self::new()
    }
}

#[mirui::native]
impl Canvas {
    pub fn new() -> Self {
        Self {
            ops: Vec::new(),
            view_box: CanvasViewBox::NONE,
            fit: CanvasFit::Contain,
        }
    }

    pub fn clear(&mut self) {
        self.ops.clear();
    }

    /// Set a logical drawing coordinate space mapped into the widget's layout rect
    /// according to [`Self::fit`] and `DisplayInfo::pixel_aspect`.
    #[native(skip)]
    pub fn with_view_box(mut self, view_box: impl Into<CanvasViewBox>) -> Self {
        self.set_view_box(view_box);
        self
    }

    /// Update the logical drawing coordinate space. Non-positive dimensions clear it.
    #[native(skip)]
    pub fn set_view_box(&mut self, view_box: impl Into<CanvasViewBox>) {
        let vb = view_box.into();
        self.view_box = if vb.is_active() {
            vb
        } else {
            CanvasViewBox::NONE
        };
    }

    /// Update the logical drawing coordinate space using explicit width and height values.
    pub fn set_view_box_size(&mut self, w: impl Into<Fixed>, h: impl Into<Fixed>) {
        self.set_view_box(CanvasViewBox::new(w, h));
    }

    /// Revert to direct widget-rect logical coordinates.
    pub fn clear_view_box(&mut self) {
        self.view_box = CanvasViewBox::NONE;
    }

    /// Current active logical view box, if configured.
    #[native(skip)]
    pub const fn view_box(&self) -> Option<CanvasViewBox> {
        if self.view_box.is_active() {
            Some(self.view_box)
        } else {
            None
        }
    }

    /// Set how [`Self::view_box`] fits inside the layout rect (default: [`CanvasFit::Contain`]).
    pub fn with_fit(mut self, fit: CanvasFit) -> Self {
        self.fit = fit;
        self
    }

    /// Update how [`Self::view_box`] fits inside the layout rect.
    pub fn set_fit(&mut self, fit: CanvasFit) {
        self.fit = fit;
    }

    /// Active view-box fit policy.
    pub const fn fit(&self) -> CanvasFit {
        self.fit
    }

    pub fn fill_rect(
        &mut self,
        x: impl Into<Fixed>,
        y: impl Into<Fixed>,
        w: impl Into<Fixed>,
        h: impl Into<Fixed>,
        color: impl Into<ThemedColor>,
    ) {
        self.ops.push(CanvasOp::FillRect {
            x: x.into(),
            y: y.into(),
            w: w.into(),
            h: h.into(),
            radius: Fixed::ZERO,
            color: color.into(),
        });
    }

    pub fn fill_rounded_rect(
        &mut self,
        x: impl Into<Fixed>,
        y: impl Into<Fixed>,
        w: impl Into<Fixed>,
        h: impl Into<Fixed>,
        radius: impl Into<Fixed>,
        color: impl Into<ThemedColor>,
    ) {
        self.ops.push(CanvasOp::FillRect {
            x: x.into(),
            y: y.into(),
            w: w.into(),
            h: h.into(),
            radius: radius.into(),
            color: color.into(),
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn stroke_rect(
        &mut self,
        x: impl Into<Fixed>,
        y: impl Into<Fixed>,
        w: impl Into<Fixed>,
        h: impl Into<Fixed>,
        radius: impl Into<Fixed>,
        width: impl Into<Fixed>,
        color: impl Into<ThemedColor>,
    ) {
        self.ops.push(CanvasOp::StrokeRect {
            x: x.into(),
            y: y.into(),
            w: w.into(),
            h: h.into(),
            radius: radius.into(),
            width: width.into(),
            color: color.into(),
        });
    }

    pub fn fill_circle(
        &mut self,
        cx: impl Into<Fixed>,
        cy: impl Into<Fixed>,
        r: impl Into<Fixed>,
        color: impl Into<ThemedColor>,
    ) {
        self.ops.push(CanvasOp::FillCircle {
            cx: cx.into(),
            cy: cy.into(),
            r: r.into(),
            color: color.into(),
        });
    }

    pub fn stroke_circle(
        &mut self,
        cx: impl Into<Fixed>,
        cy: impl Into<Fixed>,
        r: impl Into<Fixed>,
        width: impl Into<Fixed>,
        color: impl Into<ThemedColor>,
    ) {
        self.ops.push(CanvasOp::StrokeCircle {
            cx: cx.into(),
            cy: cy.into(),
            r: r.into(),
            width: width.into(),
            color: color.into(),
        });
    }

    pub fn line(
        &mut self,
        x1: impl Into<Fixed>,
        y1: impl Into<Fixed>,
        x2: impl Into<Fixed>,
        y2: impl Into<Fixed>,
        width: impl Into<Fixed>,
        color: impl Into<ThemedColor>,
    ) {
        self.ops.push(CanvasOp::Line {
            x1: x1.into(),
            y1: y1.into(),
            x2: x2.into(),
            y2: y2.into(),
            width: width.into(),
            color: color.into(),
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn arc(
        &mut self,
        cx: impl Into<Fixed>,
        cy: impl Into<Fixed>,
        r: impl Into<Fixed>,
        start_deg: impl Into<Fixed>,
        end_deg: impl Into<Fixed>,
        width: impl Into<Fixed>,
        color: impl Into<ThemedColor>,
    ) {
        self.ops.push(CanvasOp::Arc {
            cx: cx.into(),
            cy: cy.into(),
            r: r.into(),
            start_deg: start_deg.into(),
            end_deg: end_deg.into(),
            width: width.into(),
            color: color.into(),
        });
    }

    #[native(skip)]
    pub fn build() -> CanvasBuilder {
        CanvasBuilder {
            canvas: Canvas::new(),
            style: (),
            properties: (),
            bindings: (),
        }
    }
}

pub struct CanvasBuilder<P = (), B = (), S = ()> {
    canvas: Canvas,
    style: S,
    properties: P,
    bindings: B,
}

impl<P, B, S> CanvasBuilder<P, B, S> {
    /// Declare an explicit logical view-box `(width, height)` for isotropic drawing across
    /// GUI and non-square-pixel surfaces (such as 1×1 cell-native TUI).
    pub fn view_box(mut self, view_box: impl Into<CanvasViewBox>) -> Self {
        self.canvas.set_view_box(view_box);
        self
    }

    /// Configure how the logical [`Self::view_box`] fits inside the canvas frame.
    pub fn fit(mut self, fit: CanvasFit) -> Self {
        self.canvas.set_fit(fit);
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(CanvasBuilder, Canvas, data(canvas));

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for CanvasBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> ((S, P), B) {
        crate::ui::view::insert_component(world, entity, self.canvas);

        ((self.style, self.properties), self.bindings)
    }
}

#[crate::view(component = Canvas, name = "Canvas", priority = 50)]
fn canvas_render(
    canvas: component!(),
    theme: res!(crate::ui::Theme),
    display: res!(optional crate::surface::DisplayInfo),
    paint: paint!(),
) {
    if canvas.ops.is_empty() {
        return;
    }
    let rect = paint.padding_rect();
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return;
    }
    let base_transform = paint.transform();
    let canvas_clip = base_transform.apply_rect_bbox(rect);
    let Some(clip) = paint.clip().intersect(&canvas_clip) else {
        return;
    };
    let (ox, oy, uniform_scale, transform) = if canvas.view_box.is_active() {
        let (vw, vh) = (canvas.view_box.width, canvas.view_box.height);
        let aspect = display.as_deref().map_or(
            Fixed::ONE,
            crate::surface::DisplayInfo::effective_pixel_aspect,
        );
        let vw_f = vw.to_f32();
        let vh_f = vh.to_f32();
        let aspect_f = aspect.to_f32();
        let vis_w = rect.w.to_f32();
        let vis_h = rect.h.to_f32() / aspect_f;
        let (sx_vis, sy_vis) = match canvas.fit {
            CanvasFit::Contain => {
                let s = (vis_w / vw_f).min(vis_h / vh_f);
                (s, s)
            }
            CanvasFit::Cover => {
                let s = (vis_w / vw_f).max(vis_h / vh_f);
                (s, s)
            }
            CanvasFit::Stretch => (vis_w / vw_f, vis_h / vh_f),
        };
        let sx = Fixed::from_f32(sx_vis);
        let sy = Fixed::from_f32(sy_vis * aspect_f);
        if sx <= Fixed::ZERO || sy <= Fixed::ZERO {
            return;
        }
        // Center using the post-quantization mapped span so Q24.8 rounding never biases top-left.
        let tx = rect.x + (rect.w - vw * sx) / 2;
        let ty = rect.y + (rect.h - vh * sy) / 2;
        if sx == sy && aspect == Fixed::ONE {
            // Uniform scale on square-pixel surfaces (all standard GUI `Contain`/`Cover` and
            // `VIRTUAL_8X16` TUI): pre-scale primitive geometry & stroke widths directly so GPU
            // rect/border shaders without affine scale render natively with exact strokes.
            // Non-square-pixel surfaces (`aspect != 1`) keep `Transform::scale(sx, sy)` even if
            // `CanvasFit::Stretch` happens to land on `sx == sy` in logical units (visually
            // `sx_vis != sy_vis`, and subcell renderers rely on the scale transform to distinguish
            // scaled vector primitives from unscaled UI boxes).
            (tx, ty, sx, base_transform)
        } else {
            (
                Fixed::ZERO,
                Fixed::ZERO,
                Fixed::ONE,
                base_transform
                    .compose(&Transform::translate(tx, ty))
                    .compose(&Transform::scale(sx, sy)),
            )
        }
    } else {
        (rect.x, rect.y, Fixed::ONE, base_transform)
    };
    let is_affine_tf = !matches!(
        transform.classify(),
        crate::types::TransformClass::Identity | crate::types::TransformClass::Translate
    );
    let quad_for_area = |area: Rect| -> Option<[Point; 4]> {
        if !is_affine_tf || area.w <= Fixed::ZERO || area.h <= Fixed::ZERO {
            return None;
        }
        let q = transform.apply_rect(area);
        let ax = i128::from(q[1].x.to_bits()) - i128::from(q[0].x.to_bits());
        let ay = i128::from(q[1].y.to_bits()) - i128::from(q[0].y.to_bits());
        let bx = i128::from(q[3].x.to_bits()) - i128::from(q[0].x.to_bits());
        let by = i128::from(q[3].y.to_bits()) - i128::from(q[0].y.to_bits());
        (ax * by != ay * bx).then_some(q)
    };
    let scale_stroke = |width: Fixed| -> Fixed {
        let scaled = width * uniform_scale;
        if scaled <= Fixed::ZERO && width > Fixed::ZERO {
            Fixed::from_bits(1)
        } else {
            scaled
        }
    };
    let state = paint.state();
    for &op in &canvas.ops {
        match op {
            CanvasOp::FillRect {
                x,
                y,
                w,
                h,
                radius,
                color,
            } => {
                if w <= Fixed::ZERO || h <= Fixed::ZERO {
                    continue;
                }
                let resolved = color.resolve_in(&theme, state);
                let area = Rect::new(
                    ox + x * uniform_scale,
                    oy + y * uniform_scale,
                    w * uniform_scale,
                    h * uniform_scale,
                );
                paint.draw_clipped(
                    &DrawCommand::Fill {
                        area,
                        transform,
                        quad: quad_for_area(area),
                        color: resolved,
                        radius: radius * uniform_scale,
                        opa: resolved.a,
                    },
                    clip,
                );
            }
            CanvasOp::StrokeRect {
                x,
                y,
                w,
                h,
                radius,
                width,
                color,
            } => {
                if w <= Fixed::ZERO || h <= Fixed::ZERO || width <= Fixed::ZERO {
                    continue;
                }
                let resolved = color.resolve_in(&theme, state);
                let area = Rect::new(
                    ox + x * uniform_scale,
                    oy + y * uniform_scale,
                    w * uniform_scale,
                    h * uniform_scale,
                );
                paint.draw_clipped(
                    &DrawCommand::Border {
                        area,
                        transform,
                        quad: quad_for_area(area),
                        color: resolved,
                        width: scale_stroke(width),
                        radius: radius * uniform_scale,
                        opa: resolved.a,
                    },
                    clip,
                );
            }
            CanvasOp::FillCircle { cx, cy, r, color } => {
                if r <= Fixed::ZERO {
                    continue;
                }
                let resolved = color.resolve_in(&theme, state);
                let sr = r * uniform_scale;
                let d = sr * 2;
                let area = Rect::new(
                    ox + cx * uniform_scale - sr,
                    oy + cy * uniform_scale - sr,
                    d,
                    d,
                );
                paint.draw_clipped(
                    &DrawCommand::Fill {
                        area,
                        transform,
                        quad: quad_for_area(area),
                        color: resolved,
                        radius: sr,
                        opa: resolved.a,
                    },
                    clip,
                );
            }
            CanvasOp::StrokeCircle {
                cx,
                cy,
                r,
                width,
                color,
            } => {
                if r <= Fixed::ZERO || width <= Fixed::ZERO {
                    continue;
                }
                let resolved = color.resolve_in(&theme, state);
                let sr = r * uniform_scale;
                let d = sr * 2;
                let area = Rect::new(
                    ox + cx * uniform_scale - sr,
                    oy + cy * uniform_scale - sr,
                    d,
                    d,
                );
                paint.draw_clipped(
                    &DrawCommand::Border {
                        area,
                        transform,
                        quad: quad_for_area(area),
                        color: resolved,
                        width: scale_stroke(width),
                        radius: sr,
                        opa: resolved.a,
                    },
                    clip,
                );
            }
            CanvasOp::Line {
                x1,
                y1,
                x2,
                y2,
                width,
                color,
            } => {
                if width <= Fixed::ZERO {
                    continue;
                }
                let resolved = color.resolve_in(&theme, state);
                paint.draw_clipped(
                    &DrawCommand::Line {
                        p1: Point::new(ox + x1 * uniform_scale, oy + y1 * uniform_scale),
                        p2: Point::new(ox + x2 * uniform_scale, oy + y2 * uniform_scale),
                        transform,
                        color: resolved,
                        width: scale_stroke(width),
                        opa: resolved.a,
                    },
                    clip,
                );
            }
            CanvasOp::Arc {
                cx,
                cy,
                r,
                start_deg,
                end_deg,
                width,
                color,
            } => {
                if r <= Fixed::ZERO || width <= Fixed::ZERO {
                    continue;
                }
                let resolved = color.resolve_in(&theme, state);
                paint.draw_clipped(
                    &DrawCommand::Arc {
                        center: Point::new(ox + cx * uniform_scale, oy + cy * uniform_scale),
                        radius: r * uniform_scale,
                        start_angle: start_deg,
                        end_angle: end_deg,
                        transform,
                        color: resolved,
                        width: scale_stroke(width),
                        opa: resolved.a,
                    },
                    clip,
                );
            }
        }
    }
}

pub(crate) use canvas_render::declaration as view_declaration;
pub use canvas_render::view;

#[cfg(all(test, feature = "std"))]
#[path = "../../../tests/unit/ui/widgets/canvas.rs"]
mod tests;
