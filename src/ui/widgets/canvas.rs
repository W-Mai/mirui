use alloc::vec::Vec;

use crate::ecs::{Entity, World};
use crate::render::command::DrawCommand;
use crate::types::{Fixed, Point, Rect};
use crate::ui::theme::ThemedColor;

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
        Self { ops: Vec::new() }
    }

    pub fn clear(&mut self) {
        self.ops.clear();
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
fn canvas_render(canvas: component!(), theme: res!(crate::ui::Theme), paint: paint!()) {
    if canvas.ops.is_empty() {
        return;
    }
    let rect = paint.rect();
    let transform = paint.transform();
    let canvas_clip = transform.apply_rect_bbox(rect);
    let Some(clip) = paint.clip().intersect(&canvas_clip) else {
        return;
    };
    let ox = rect.x;
    let oy = rect.y;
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
                let resolved = color.resolve(&theme);
                paint.draw_clipped(
                    &DrawCommand::Fill {
                        area: Rect::new(ox + x, oy + y, w, h),
                        transform,
                        quad: None,
                        color: resolved,
                        radius,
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
                let resolved = color.resolve(&theme);
                paint.draw_clipped(
                    &DrawCommand::Border {
                        area: Rect::new(ox + x, oy + y, w, h),
                        transform,
                        quad: None,
                        color: resolved,
                        width,
                        radius,
                        opa: resolved.a,
                    },
                    clip,
                );
            }
            CanvasOp::FillCircle { cx, cy, r, color } => {
                if r <= Fixed::ZERO {
                    continue;
                }
                let resolved = color.resolve(&theme);
                let d = r * 2;
                paint.draw_clipped(
                    &DrawCommand::Fill {
                        area: Rect::new(ox + cx - r, oy + cy - r, d, d),
                        transform,
                        quad: None,
                        color: resolved,
                        radius: r,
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
                let resolved = color.resolve(&theme);
                let d = r * 2;
                paint.draw_clipped(
                    &DrawCommand::Border {
                        area: Rect::new(ox + cx - r, oy + cy - r, d, d),
                        transform,
                        quad: None,
                        color: resolved,
                        width,
                        radius: r,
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
                let resolved = color.resolve(&theme);
                paint.draw_clipped(
                    &DrawCommand::Line {
                        p1: Point::new(ox + x1, oy + y1),
                        p2: Point::new(ox + x2, oy + y2),
                        transform,
                        color: resolved,
                        width,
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
                let resolved = color.resolve(&theme);
                paint.draw_clipped(
                    &DrawCommand::Arc {
                        center: Point::new(ox + cx, oy + cy),
                        radius: r,
                        start_angle: start_deg,
                        end_angle: end_deg,
                        transform,
                        color: resolved,
                        width,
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
