use alloc::borrow::Cow;

use textflow::bidi::Direction;
use textflow::shaping::{ShapeRequest, ShapedGlyph, TextRange};
use textflow::unicode::Script;

use crate::ecs::{Entity, World};
use crate::render::command::DrawCommand;
use crate::render::font::{Font, FontManager};
use crate::render::text_style::GlyphStyle;
use crate::text::{FlowPoint, GlyphId, PositionedGlyph};
use crate::types::{
    Color, Fixed, Point, Rect,
    fixed::{from_textflow, to_textflow},
};
use crate::ui::theme::{ColorToken, ThemedColor};
use crate::ui::view::PaintCtx;

/// Orientation of a [`Divider`] rule.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DividerOrientation {
    #[default]
    Horizontal,
    Vertical,
}

/// Visual separator rule (horizontal or vertical) with optional centered label.
///
/// Renders a crisp 1px rule on GUI backends and box-drawing `─`/`│` lines on
/// terminal cell grids, with automatic full-axis sizing when the cross/main
/// dimension is left at `Dimension::Auto`.
#[mirui::native(opaque(fields, owned), component)]
#[crate::component]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Divider {
    #[property(layout)]
    pub orientation: DividerOrientation,
    #[property(layout)]
    pub label: Cow<'static, str>,
    #[property]
    pub color: ThemedColor,
    /// Rule thickness in logical units (`0` = auto: 1px GUI / 1 cell TUI).
    #[property(layout)]
    pub thickness: Fixed,
}

#[mirui::native]
impl Default for Divider {
    fn default() -> Self {
        Self::horizontal()
    }
}

impl Divider {
    pub const fn new() -> Self {
        Self::horizontal()
    }

    pub const fn horizontal() -> Self {
        Self {
            orientation: DividerOrientation::Horizontal,
            label: Cow::Borrowed(""),
            color: ThemedColor::Token(ColorToken::Outline),
            thickness: Fixed::ZERO,
        }
    }

    pub const fn vertical() -> Self {
        Self {
            orientation: DividerOrientation::Vertical,
            label: Cow::Borrowed(""),
            color: ThemedColor::Token(ColorToken::Outline),
            thickness: Fixed::ZERO,
        }
    }

    pub const fn with_orientation(mut self, orientation: DividerOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    pub fn with_label(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.label = label.into();
        self
    }

    pub fn with_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.color = color.into();
        self
    }

    pub fn with_thickness(mut self, thickness: impl Into<Fixed>) -> Self {
        self.thickness = thickness.into();
        self
    }

    #[inline]
    pub fn resolved_thickness(&self) -> Fixed {
        if self.thickness > Fixed::ZERO {
            self.thickness
        } else {
            Fixed::ONE
        }
    }

    pub fn build() -> DividerBuilder {
        DividerBuilder {
            divider: Divider::horizontal(),
            style: (),
            properties: (),
            bindings: (),
        }
    }
}

pub struct DividerBuilder<P = (), B = (), S = ()> {
    divider: Divider,
    style: S,
    properties: P,
    bindings: B,
}

impl<P, B, S> DividerBuilder<P, B, S> {
    pub fn orientation(mut self, orientation: DividerOrientation) -> Self {
        self.divider.orientation = orientation;
        self
    }

    pub fn label(mut self, label: impl Into<Cow<'static, str>>) -> Self {
        self.divider.label = label.into();
        self
    }

    pub fn color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.divider.color = color.into();
        self
    }

    pub fn thickness(mut self, thickness: impl Into<Fixed>) -> Self {
        self.divider.thickness = thickness.into();
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(DividerBuilder, Divider, data(divider));

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for DividerBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> ((S, P), B) {
        crate::ui::view::insert_component(world, entity, self.divider);

        ((self.style, self.properties), self.bindings)
    }
}

const LABEL_CAPACITY: usize = 96;

struct ShapedLabel {
    glyphs: [PositionedGlyph; LABEL_CAPACITY],
    len: usize,
    width: Fixed,
}

fn shape_label_stack(font: &Font, text: &str, max_width: Fixed) -> ShapedLabel {
    let blank_pos = PositionedGlyph::new(GlyphId::new(0), FlowPoint { x: 0, y: 0 });
    let mut out = ShapedLabel {
        glyphs: [blank_pos; LABEL_CAPACITY],
        len: 0,
        width: Fixed::ZERO,
    };
    if text.is_empty() || max_width <= Fixed::ZERO {
        return out;
    }

    let mut shaped = [ShapedGlyph::new(GlyphId::new(0), TextRange::new(0, 0)); LABEL_CAPACITY];
    let req = ShapeRequest::new(text, 0..text.len(), Direction::LeftToRight, Script::Common);
    if let Ok(count) = font.shape_into(font.size, &req, &mut shaped) {
        let mut pen_x = Fixed::ZERO;
        for glyph in &shaped[..count] {
            let adv = from_textflow(glyph.advance.x);
            if out.len == LABEL_CAPACITY || pen_x + adv > max_width {
                break;
            }
            out.glyphs[out.len] = PositionedGlyph::new(
                glyph.glyph_id(),
                FlowPoint {
                    x: to_textflow(pen_x),
                    y: 0,
                },
            )
            .with_offset(glyph.offset)
            .with_advance(glyph.advance);
            out.len += 1;
            pen_x += adv;
        }
        out.width = pen_x;
        return out;
    }

    // Fallback char-by-char mapping when the font provider declines shaping.
    let mut pen_x = Fixed::ZERO;
    for ch in text.chars() {
        let Some(id) = font.map_char(ch) else {
            continue;
        };
        let adv = font.glyph_advance(id, font.size).unwrap_or(Fixed::ZERO);
        if out.len == LABEL_CAPACITY || pen_x + adv > max_width {
            break;
        }
        out.glyphs[out.len] = PositionedGlyph::new(
            id,
            FlowPoint {
                x: to_textflow(pen_x),
                y: 0,
            },
        );
        out.len += 1;
        pen_x += adv;
    }
    out.width = pen_x;
    out
}

#[allow(clippy::too_many_arguments)]
fn draw_cell_rule(
    paint: &mut PaintCtx<'_>,
    font: &Font,
    orientation: DividerOrientation,
    x: Fixed,
    y: Fixed,
    len: Fixed,
    thickness: Fixed,
    color: Color,
) -> bool {
    let ch = match (orientation, thickness >= Fixed::from_int(2)) {
        (DividerOrientation::Horizontal, false) => '─',
        (DividerOrientation::Horizontal, true) => '━',
        (DividerOrientation::Vertical, false) => '│',
        (DividerOrientation::Vertical, true) => '┃',
    };
    let count = len.round().to_int().max(0) as usize;
    super::cell_helpers::draw_cell_glyph_strip(
        paint,
        font,
        Point::new(x, y),
        matches!(orientation, DividerOrientation::Horizontal),
        count,
        ch,
        color,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn draw_horizontal_segment(
    paint: &mut PaintCtx<'_>,
    font: Option<&Font>,
    is_tui_cell: bool,
    x: Fixed,
    rect_y: Fixed,
    rect_h: Fixed,
    width: Fixed,
    thickness: Fixed,
    color: Color,
) {
    if width <= Fixed::ZERO {
        return;
    }
    if is_tui_cell {
        if let Some(font) = font {
            let row_y =
                rect_y + ((rect_h - Fixed::ONE).max(Fixed::ZERO) / Fixed::from_int(2)).round();
            if draw_cell_rule(
                paint,
                font,
                DividerOrientation::Horizontal,
                x,
                row_y,
                width,
                thickness,
                color,
            ) {
                return;
            }
        }
    }
    let line_h = thickness.min(rect_h);
    let line_rect = Rect {
        x,
        y: rect_y + (rect_h - line_h) / Fixed::from_int(2),
        w: width,
        h: line_h,
    };
    paint.draw(&DrawCommand::Fill {
        area: line_rect,
        transform: paint.transform(),
        quad: paint.quad_for(line_rect),
        color,
        radius: Fixed::ZERO,
        opa: 255,
    });
}

#[crate::view(component = Divider, name = "Divider", invalidation = Layout, priority = 60)]
fn divider_render(
    div: component!(),
    theme: res!(crate::ui::Theme),
    fonts: res!(optional FontManager),
    paint: paint!(),
) {
    let rect = paint.padding_rect();
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return;
    }
    let state = paint.state();
    let rule_color = div.color.resolve_in(&theme, state);
    let thickness = div.resolved_thickness();

    super::cell_helpers::with_paint_font(fonts.as_deref(), paint, |paint, font, lh| {
        let is_tui_cell = lh <= Fixed::ONE;
        match div.orientation {
            DividerOrientation::Vertical => {
                if is_tui_cell {
                    if let Some(font) = font {
                        let col_x = rect.x
                            + ((rect.w - Fixed::ONE).max(Fixed::ZERO) / Fixed::from_int(2)).round();
                        if draw_cell_rule(
                            paint,
                            font,
                            DividerOrientation::Vertical,
                            col_x,
                            rect.y,
                            rect.h,
                            thickness,
                            rule_color,
                        ) {
                            return;
                        }
                    }
                }
                let line_w = thickness.min(rect.w);
                let line_rect = Rect {
                    x: rect.x + (rect.w - line_w) / Fixed::from_int(2),
                    y: rect.y,
                    w: line_w,
                    h: rect.h,
                };
                paint.draw(&DrawCommand::Fill {
                    area: line_rect,
                    transform: paint.transform(),
                    quad: paint.quad_for(line_rect),
                    color: rule_color,
                    radius: Fixed::ZERO,
                    opa: 255,
                });
            }
            DividerOrientation::Horizontal => {
                let label = (!div.label.is_empty()).then_some(div.label.as_ref());
                let Some((label_text, font)) = label.zip(font) else {
                    draw_horizontal_segment(
                        paint,
                        font,
                        is_tui_cell,
                        rect.x,
                        rect.y,
                        rect.h,
                        rect.w,
                        thickness,
                        rule_color,
                    );
                    return;
                };
                let gap = if is_tui_cell {
                    Fixed::ONE
                } else {
                    (lh / Fixed::from_int(2)).max(Fixed::from_int(4))
                };
                let shaped = shape_label_stack(font, label_text, rect.w);
                if shaped.len == 0 {
                    draw_horizontal_segment(
                        paint,
                        Some(font),
                        is_tui_cell,
                        rect.x,
                        rect.y,
                        rect.h,
                        rect.w,
                        thickness,
                        rule_color,
                    );
                    return;
                }
                let label_x =
                    rect.x + ((rect.w - shaped.width) / Fixed::from_int(2)).max(Fixed::ZERO);
                let label_x = if is_tui_cell {
                    label_x.round()
                } else {
                    label_x
                };
                let left_end = (label_x - gap).max(rect.x);
                let right_start = (label_x + shaped.width + gap).min(rect.x + rect.w);

                draw_horizontal_segment(
                    paint,
                    Some(font),
                    is_tui_cell,
                    rect.x,
                    rect.y,
                    rect.h,
                    left_end - rect.x,
                    thickness,
                    rule_color,
                );
                let text_y = if is_tui_cell {
                    rect.y + ((rect.h - Fixed::ONE).max(Fixed::ZERO) / Fixed::from_int(2)).round()
                } else {
                    rect.y + ((rect.h - lh) / Fixed::from_int(2)).max(Fixed::ZERO)
                };
                let text_color = paint
                    .style()
                    .text_color
                    .unwrap_or(ThemedColor::Token(ColorToken::OnSurfaceVariant))
                    .resolve_in(&theme, state);
                paint.draw(&DrawCommand::GlyphRun {
                    pos: Point::new(label_x, text_y),
                    transform: paint.transform(),
                    glyphs: &shaped.glyphs[..shaped.len],
                    font,
                    color: text_color,
                    style: GlyphStyle::PLAIN,
                    opa: 255,
                });
                draw_horizontal_segment(
                    paint,
                    Some(font),
                    is_tui_cell,
                    right_start,
                    rect.y,
                    rect.h,
                    (rect.x + rect.w) - right_start,
                    thickness,
                    rule_color,
                );
            }
        }
    });
}

fn apply_leaf_intrinsic(
    world: &World,
    entity: Entity,
    style: &crate::ui::Style,
    _layout: &crate::ui::layout::LayoutStyle,
    node: &mut crate::ui::layout::SnapshotNode,
) {
    let Some(div) = world.get::<Divider>(entity) else {
        return;
    };
    let t = div.resolved_thickness();
    let bw2 = style.border_inset() * Fixed::from_int(2);
    match div.orientation {
        DividerOrientation::Horizontal => {
            let has_label = !div.label.is_empty();
            let ih = if has_label {
                crate::ui::render_system::resolve_inherited_line_height(world, entity, style).max(t)
            } else {
                t
            };
            node.set_intrinsic_height(ih + bw2);
        }
        DividerOrientation::Vertical => {
            node.set_intrinsic_width(Some(t + bw2));
        }
    }
}

pub(crate) use divider_render::declaration as view_declaration;
pub fn view() -> crate::ui::View {
    divider_render::view().with_leaf_intrinsic(apply_leaf_intrinsic, true)
}
