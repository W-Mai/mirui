use core::ops::{BitOr, BitOrAssign};

use crate::render::font::Font;
use crate::types::{Color, Fixed, Opa, Point, Rect};

/// Text underline pattern shared across UI styling, render commands, and terminal SGR.
///
/// Absence of underline is modeled as `Option<TextUnderline>` / `Option<GlyphUnderline>`,
/// making invalid combinations such as "no underline with a custom underline color"
/// unrepresentable at compile time.
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum UnderlineStyle {
    Single = 1,
    Double = 2,
    Curly = 3,
    Dotted = 4,
    Dashed = 5,
}

/// Resolved render-layer underline specification.
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct GlyphUnderline {
    pub style: UnderlineStyle,
    /// `None` inherits the glyph run's foreground color.
    pub color: Option<Color>,
}

const BIT_BOLD: u8 = 1 << 0;
const BIT_ITALIC: u8 = 1 << 1;
const BIT_DIM: u8 = 1 << 2;
const BIT_STRIKETHROUGH: u8 = 1 << 3;
const VALID_BITS: u8 = BIT_BOLD | BIT_ITALIC | BIT_DIM | BIT_STRIKETHROUGH;

/// Resolved 7-byte (align 1) `Copy` emphasis and decoration carried by
/// [`crate::render::command::DrawCommand::GlyphRun`] and `PosedGlyphRun`.
#[mirui::native(opaque(fields))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct GlyphStyle {
    bits: u8,
    underline: Option<GlyphUnderline>,
}

#[mirui::native]
impl GlyphStyle {
    pub const PLAIN: Self = Self {
        bits: 0,
        underline: None,
    };
    pub const BOLD: Self = Self {
        bits: BIT_BOLD,
        underline: None,
    };
    pub const ITALIC: Self = Self {
        bits: BIT_ITALIC,
        underline: None,
    };
    pub const DIM: Self = Self {
        bits: BIT_DIM,
        underline: None,
    };
    pub const STRIKETHROUGH: Self = Self {
        bits: BIT_STRIKETHROUGH,
        underline: None,
    };

    #[inline]
    #[must_use]
    pub const fn bold(mut self) -> Self {
        self.bits |= BIT_BOLD;
        self
    }

    #[inline]
    #[must_use]
    pub const fn italic(mut self) -> Self {
        self.bits |= BIT_ITALIC;
        self
    }

    #[inline]
    #[must_use]
    pub const fn dim(mut self) -> Self {
        self.bits |= BIT_DIM;
        self
    }

    #[inline]
    #[must_use]
    pub const fn strikethrough(mut self) -> Self {
        self.bits |= BIT_STRIKETHROUGH;
        self
    }

    #[inline]
    #[must_use]
    pub const fn underline(mut self, style: UnderlineStyle) -> Self {
        self.underline = Some(GlyphUnderline { style, color: None });
        self
    }

    #[inline]
    #[must_use]
    pub const fn with_underline(mut self, underline: GlyphUnderline) -> Self {
        self.underline = Some(underline);
        self
    }

    #[inline]
    #[must_use]
    pub const fn underline_colored(mut self, style: UnderlineStyle, color: Color) -> Self {
        self.underline = Some(GlyphUnderline {
            style,
            color: Some(color),
        });
        self
    }

    #[inline]
    #[must_use]
    pub const fn undercurl(self, color: Color) -> Self {
        self.underline_colored(UnderlineStyle::Curly, color)
    }

    #[inline]
    #[must_use]
    pub const fn is_plain(self) -> bool {
        self.bits == 0 && self.underline.is_none()
    }

    #[inline]
    #[must_use]
    pub const fn is_bold(self) -> bool {
        self.bits & BIT_BOLD != 0
    }

    #[inline]
    #[must_use]
    pub const fn is_italic(self) -> bool {
        self.bits & BIT_ITALIC != 0
    }

    #[inline]
    #[must_use]
    pub const fn is_dim(self) -> bool {
        self.bits & BIT_DIM != 0
    }

    #[inline]
    #[must_use]
    pub const fn is_strikethrough(self) -> bool {
        self.bits & BIT_STRIKETHROUGH != 0
    }

    #[inline]
    #[must_use]
    pub const fn underline_spec(self) -> Option<GlyphUnderline> {
        self.underline
    }

    #[inline]
    #[must_use]
    pub const fn merge(self, other: Self) -> Self {
        Self {
            bits: (self.bits | other.bits) & VALID_BITS,
            underline: match other.underline {
                Some(ul) => Some(ul),
                None => self.underline,
            },
        }
    }

    /// Effective opacity after applying [`Self::DIM`] attenuation.
    #[inline]
    #[must_use]
    pub const fn effective_opa(self, opa: Opa) -> Opa {
        if self.is_dim() {
            ((opa as u16 * 165) / 255) as u8
        } else {
            opa
        }
    }

    #[inline]
    pub(crate) const fn bits(self) -> u8 {
        self.bits
    }

    #[inline]
    pub(crate) const fn from_raw(bits: u8, underline: Option<GlyphUnderline>) -> Self {
        Self {
            bits: bits & VALID_BITS,
            underline,
        }
    }
}

impl BitOr for GlyphStyle {
    type Output = Self;

    #[inline]
    fn bitor(self, rhs: Self) -> Self::Output {
        self.merge(rhs)
    }
}

impl BitOrAssign for GlyphStyle {
    #[inline]
    fn bitor_assign(&mut self, rhs: Self) {
        *self = self.merge(rhs);
    }
}

/// Geometric primitive emitted post-glyph by pixel backends for underline,
/// undercurl, and strikethrough decorations without polluting glyph caches.
#[derive(Clone, Copy, Debug)]
pub(crate) enum GlyphDecoration {
    Rect {
        rect: Rect,
        color: Color,
        opa: Opa,
    },
    Line {
        p1: Point,
        p2: Point,
        width: Fixed,
        color: Color,
        opa: Opa,
    },
}

/// Emit post-glyph decoration primitives in logical coordinates for a glyph run.
/// Allocates nothing and returns immediately when `style` has neither underline
/// nor strikethrough.
pub(crate) fn for_each_glyph_decoration(
    pos: Point,
    glyphs: &[textflow::shaping::PositionedGlyph],
    font: &Font,
    color: Color,
    opa: Opa,
    style: GlyphStyle,
    mut emit: impl FnMut(GlyphDecoration),
) {
    if glyphs.is_empty()
        || opa == 0
        || (!style.is_strikethrough() && style.underline_spec().is_none())
    {
        return;
    }
    let first = glyphs[0].origin;
    let ppem = font.size.max(1);
    let mut min_x = 0i32;
    let mut max_x = 0i32;
    let mut first_span = true;
    for glyph in glyphs {
        let x0 = glyph.origin.x.saturating_sub(first.x);
        let adv_x = if glyph.advance.x != 0 {
            glyph.advance.x
        } else {
            font.glyph_advance(glyph.glyph_id(), ppem)
                .map_or(0, crate::types::fixed::to_textflow)
        };
        let x1 = x0.saturating_add(adv_x);
        let lo = x0.min(x1);
        let hi = x0.max(x1);
        if first_span {
            min_x = lo;
            max_x = hi;
            first_span = false;
        } else {
            min_x = min_x.min(lo);
            max_x = max_x.max(hi);
        }
    }
    let run_w = crate::types::fixed::from_textflow(max_x.saturating_sub(min_x));
    if run_w <= Fixed::ZERO {
        return;
    }
    let run_x = pos.x + crate::types::fixed::from_textflow(min_x);
    let metrics = font.metrics(font.size.max(1));
    let thickness = (metrics.line_height / Fixed::from_int(14))
        .max(Fixed::ONE)
        .round();
    let eff_opa = style.effective_opa(opa);

    if style.is_strikethrough() {
        let strike_y = pos.y + (metrics.ascender * Fixed::from_int(3) / Fixed::from_int(5)).round();
        emit(GlyphDecoration::Rect {
            rect: Rect {
                x: run_x,
                y: strike_y,
                w: run_w,
                h: thickness,
            },
            color,
            opa: eff_opa,
        });
    }

    if let Some(ul) = style.underline_spec() {
        let ul_color = ul.color.unwrap_or(color);
        let max_y = (pos.y + metrics.line_height - thickness).max(pos.y);
        let ul_y = (pos.y + metrics.ascender + thickness).min(max_y);
        match ul.style {
            UnderlineStyle::Single => {
                emit(GlyphDecoration::Rect {
                    rect: Rect {
                        x: run_x,
                        y: ul_y,
                        w: run_w,
                        h: thickness,
                    },
                    color: ul_color,
                    opa: eff_opa,
                });
            }
            UnderlineStyle::Double => {
                let top_y = (ul_y - thickness).max(pos.y);
                let bot_y = (top_y + thickness * Fixed::from_int(2)).min(max_y);
                emit(GlyphDecoration::Rect {
                    rect: Rect {
                        x: run_x,
                        y: top_y,
                        w: run_w,
                        h: thickness,
                    },
                    color: ul_color,
                    opa: eff_opa,
                });
                emit(GlyphDecoration::Rect {
                    rect: Rect {
                        x: run_x,
                        y: bot_y,
                        w: run_w,
                        h: thickness,
                    },
                    color: ul_color,
                    opa: eff_opa,
                });
            }
            UnderlineStyle::Dotted => {
                let step = (thickness * Fixed::from_int(2)).max(Fixed::from_int(2));
                let mut x = run_x;
                let end = run_x + run_w;
                while x < end {
                    let w = thickness.min(end - x);
                    emit(GlyphDecoration::Rect {
                        rect: Rect {
                            x,
                            y: ul_y,
                            w,
                            h: thickness,
                        },
                        color: ul_color,
                        opa: eff_opa,
                    });
                    x += step;
                }
            }
            UnderlineStyle::Dashed => {
                let dash = (thickness * Fixed::from_int(3)).max(Fixed::from_int(3));
                let step = (thickness * Fixed::from_int(5)).max(Fixed::from_int(5));
                let mut x = run_x;
                let end = run_x + run_w;
                while x < end {
                    let w = dash.min(end - x);
                    emit(GlyphDecoration::Rect {
                        rect: Rect {
                            x,
                            y: ul_y,
                            w,
                            h: thickness,
                        },
                        color: ul_color,
                        opa: eff_opa,
                    });
                    x += step;
                }
            }
            UnderlineStyle::Curly => {
                let amp = thickness.max(Fixed::ONE);
                let half_period = (thickness * Fixed::from_int(2)).max(Fixed::from_int(2));
                let mid_y = ul_y.min((pos.y + metrics.line_height - amp).max(pos.y));
                let mut x = run_x;
                let end = run_x + run_w;
                let mut up = true;
                while x < end {
                    let next_x = (x + half_period).min(end);
                    let y0 = if up { mid_y - amp } else { mid_y + amp };
                    let y1 = if up { mid_y + amp } else { mid_y - amp };
                    emit(GlyphDecoration::Line {
                        p1: Point::new(x, y0),
                        p2: Point::new(next_x, y1),
                        width: thickness,
                        color: ul_color,
                        opa: eff_opa,
                    });
                    x = next_x;
                    up = !up;
                }
            }
        }
    }
}
