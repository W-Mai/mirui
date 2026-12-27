//! Contextual keybinding hint bar reading [`KeymapState`]
//! (and/or explicit [`HelpHint`] entries) to render compact footer shortcuts across GUI & TUI.

use alloc::borrow::Cow;

use crate::ecs::{Entity, World};
use crate::input::event::keymap::KeymapState;
use crate::render::command::DrawCommand;
use crate::render::font::{Font, FontManager};
use crate::render::text_style::GlyphStyle;
use crate::text::{FlowPoint, GlyphId, PositionedGlyph};
use crate::types::{Dimension, Fixed, Point, Rect, fixed::to_textflow};
use crate::ui::theme::{ColorToken, Theme, ThemedColor};
use crate::ui::view::PaintCtx;

/// Explicit static key hint item for [`HelpBar`] (when not driven solely by [`KeymapState`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HelpHint {
    pub key: &'static str,
    pub label: &'static str,
}

impl HelpHint {
    pub const fn new(key: &'static str, label: &'static str) -> Self {
        Self { key, label }
    }
}

/// Contextual footer shortcut bar automatically synchronized with [`KeymapState`].
///
/// When `KeymapState` is populated (for example by `KeymapPlugin`), `HelpBar` renders
/// active bindings for the current scope and narrows live to matching completions while a
/// multi-key chord prefix is pending. Falls back to explicit `hints` when provided.
#[mirui::native(opaque(fields, owned), component)]
#[crate::component]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HelpBar {
    #[property]
    #[native(skip)]
    pub hints: Cow<'static, [HelpHint]>,
    #[property]
    pub key_color: ThemedColor,
    #[property]
    pub label_color: ThemedColor,
    #[property]
    pub separator: &'static str,
    #[property]
    pub max_items: u8,
}

#[mirui::native]
impl Default for HelpBar {
    fn default() -> Self {
        Self::new()
    }
}

impl HelpBar {
    pub const fn new() -> Self {
        Self {
            hints: Cow::Borrowed(&[]),
            key_color: ThemedColor::Token(ColorToken::Primary),
            label_color: ThemedColor::Token(ColorToken::OnSurfaceVariant),
            separator: "  ",
            max_items: 8,
        }
    }

    pub fn with_hints(mut self, hints: impl Into<Cow<'static, [HelpHint]>>) -> Self {
        self.hints = hints.into();
        self
    }

    pub const fn with_max_items(mut self, max_items: u8) -> Self {
        self.max_items = max_items;
        self
    }

    pub fn with_key_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.key_color = color.into();
        self
    }

    pub fn with_label_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.label_color = color.into();
        self
    }

    pub const fn with_separator(mut self, separator: &'static str) -> Self {
        self.separator = separator;
        self
    }

    pub fn build() -> HelpBarBuilder {
        HelpBarBuilder {
            bar: HelpBar::new(),
            style: (),
            properties: (),
            bindings: (),
        }
    }
}

pub struct HelpBarBuilder<P = (), B = (), S = ()> {
    bar: HelpBar,
    style: S,
    properties: P,
    bindings: B,
}

impl<P, B, S> HelpBarBuilder<P, B, S> {
    pub fn hints(mut self, hints: impl Into<Cow<'static, [HelpHint]>>) -> Self {
        self.bar.hints = hints.into();
        self
    }

    pub fn max_items(mut self, max_items: u8) -> Self {
        self.bar.max_items = max_items;
        self
    }

    pub fn key_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.bar.key_color = color.into();
        self
    }

    pub fn label_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.bar.label_color = color.into();
        self
    }

    pub fn separator(mut self, separator: &'static str) -> Self {
        self.bar.separator = separator;
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(HelpBarBuilder, HelpBar, data(bar));

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for HelpBarBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> ((S, P), B) {
        crate::ui::view::insert_component(world, entity, self.bar);
        ((self.style, self.properties), self.bindings)
    }
}

const MAX_RUN_GLYPHS: usize = 64;

fn measure_stack_text(
    font: &Font,
    text: &str,
    is_tui: bool,
    out: &mut [PositionedGlyph; MAX_RUN_GLYPHS],
) -> (usize, Fixed) {
    let mut len = 0usize;
    let mut pen_x = Fixed::ZERO;
    for ch in text.chars() {
        if len >= MAX_RUN_GLYPHS {
            break;
        }
        let adv = if is_tui {
            let mut buf = [0u8; 4];
            let s = ch.encode_utf8(&mut buf);
            Fixed::from_int(textflow::unicode::display_width(s) as i32).max(Fixed::ONE)
        } else if let Some(id) = font.map_char(ch) {
            font.glyph_advance(id, font.size).unwrap_or(Fixed::ZERO)
        } else {
            Fixed::ZERO
        };
        if let Some(id) = font.map_char(ch) {
            out[len] = PositionedGlyph::new(
                id,
                FlowPoint {
                    x: to_textflow(pen_x),
                    y: 0,
                },
            );
            len += 1;
        }
        pen_x += adv;
    }
    (len, pen_x)
}

#[allow(clippy::too_many_arguments)]
fn draw_stack_text(
    paint: &mut PaintCtx<'_>,
    font: &Font,
    text: &str,
    pos: Point,
    color: crate::types::Color,
    clip: Rect,
    is_tui: bool,
    glyphs: &mut [PositionedGlyph; MAX_RUN_GLYPHS],
) -> Fixed {
    let (len, width) = measure_stack_text(font, text, is_tui, glyphs);
    if len > 0 {
        paint.draw_clipped(
            &DrawCommand::GlyphRun {
                pos,
                transform: paint.transform(),
                glyphs: &glyphs[..len],
                font,
                color,
                style: GlyphStyle::PLAIN,
                opa: 255,
            },
            clip,
        );
    }
    width
}

/// Format a single GUI keycap token (uppercasing single ASCII letters and trailing letters
/// after `+`, e.g. `"Ctrl+k"` -> `"Ctrl+K"`, `"g"` -> `"G"`, while keeping `"Esc"` / `"Space"`).
fn format_gui_keycap<'a>(token: &'a str, out: &'a mut [u8; 48]) -> &'a str {
    let mut len = 0usize;
    let bytes = token.as_bytes();
    if bytes.len() == 1 && bytes[0].is_ascii_lowercase() {
        out[0] = bytes[0].to_ascii_uppercase();
        return core::str::from_utf8(&out[..1]).unwrap_or(token);
    }
    for (idx, &b) in bytes.iter().enumerate() {
        if len >= out.len() {
            break;
        }
        let is_trailing_key = idx + 1 == bytes.len() && idx > 0 && bytes[idx - 1] == b'+';
        out[len] = if is_trailing_key && b.is_ascii_lowercase() {
            b.to_ascii_uppercase()
        } else {
            b
        };
        len += 1;
    }
    core::str::from_utf8(&out[..len]).unwrap_or(token)
}

fn apply_layout_style(world: &World, entity: Entity, layout: &mut crate::ui::layout::LayoutStyle) {
    if !world.has::<HelpBar>(entity) {
        return;
    }
    if layout.width == Dimension::Auto && layout.grow == Fixed::ZERO {
        layout.width = Dimension::FULL;
    }
}

fn apply_leaf_intrinsic(
    world: &World,
    entity: Entity,
    style: &crate::ui::Style,
    _layout: &crate::ui::layout::LayoutStyle,
    node: &mut crate::ui::layout::SnapshotNode,
) {
    if node.intrinsic_width().is_some()
        || node.intrinsic_height().is_some()
        || !world.has::<HelpBar>(entity)
    {
        return;
    }
    let lh = crate::ui::render_system::resolve_inherited_line_height(world, entity, style);
    let bw2 = style.border_inset() * Fixed::from_int(2);
    let ih = if lh <= Fixed::ONE {
        Fixed::ONE
    } else {
        (lh + Fixed::from_int(6)).round()
    };
    node.set_intrinsic_height(ih + bw2);
}

#[crate::view(
    component = HelpBar,
    name = "HelpBar",
    invalidation = Visual,
    priority = 60
)]
fn help_bar_render(
    node: entity!(),
    bars: query!(HelpBar),
    keymap: res!(optional KeymapState),
    fonts: res!(optional FontManager),
    theme: res!(Theme),
    paint: paint!(),
) {
    let Some(bar) = bars.get(node) else {
        return;
    };
    let rect = paint.padding_rect();
    let Some(clip) = paint.clip().intersect(&rect) else {
        return;
    };
    super::cell_helpers::with_paint_font(fonts.as_deref(), paint, |paint, font, lh| {
        let Some(font) = font else {
            return;
        };
        let is_tui = lh <= Fixed::ONE;
        let key_color = bar.key_color.resolve_in(&theme, paint.state());
        let label_color = bar.label_color.resolve_in(&theme, paint.state());
        let cap_tint = theme.resolve(ColorToken::OnSurface);
        let cap_border = theme.resolve(ColorToken::Outline);
        let cap_fg = if matches!(bar.key_color, ThemedColor::Token(ColorToken::Primary)) {
            theme.resolve(ColorToken::OnSurface)
        } else {
            key_color
        };

        let text_y = if is_tui {
            rect.y.round()
        } else {
            rect.y + ((rect.h - lh) / Fixed::from_int(2)).max(Fixed::ZERO)
        };
        let mut cursor_x = rect.x;
        let max_x = rect.x + rect.w;
        let limit = usize::from(bar.max_items.max(1));
        let mut drawn = 0usize;
        let blank = PositionedGlyph::new(GlyphId::new(0), FlowPoint { x: 0, y: 0 });
        let mut glyphs = [blank; MAX_RUN_GLYPHS];

        let mut emit_pair =
            |paint: &mut PaintCtx<'_>, key_text: &str, label_text: &str, x: &mut Fixed| -> bool {
                if *x >= max_x || drawn >= limit {
                    return false;
                }
                if is_tui {
                    if drawn > 0 {
                        let sep_w = draw_stack_text(
                            paint,
                            font,
                            bar.separator,
                            Point::new(*x, text_y),
                            label_color,
                            clip,
                            true,
                            &mut glyphs,
                        );
                        *x += sep_w;
                    }
                    if *x >= max_x {
                        return false;
                    }
                    let kw = draw_stack_text(
                        paint,
                        font,
                        key_text,
                        Point::new(*x, text_y),
                        key_color,
                        clip,
                        true,
                        &mut glyphs,
                    );
                    *x += kw;
                    let sp = draw_stack_text(
                        paint,
                        font,
                        " ",
                        Point::new(*x, text_y),
                        label_color,
                        clip,
                        true,
                        &mut glyphs,
                    );
                    *x += sp;
                    let lw = draw_stack_text(
                        paint,
                        font,
                        label_text,
                        Point::new(*x, text_y),
                        label_color,
                        clip,
                        true,
                        &mut glyphs,
                    );
                    *x += lw;
                    drawn += 1;
                    return true;
                }

                // GUI rendering: crisp bordered keycap badges + comfortable rhythm.
                if drawn > 0 {
                    *x += Fixed::from_int(14);
                }
                if *x >= max_x {
                    return false;
                }

                let cap_pad_x = Fixed::from_int(5);
                let cap_h = (lh + Fixed::from_int(4)).min(rect.h).max(lh);
                let cap_y = rect.y + ((rect.h - cap_h) / Fixed::from_int(2)).floor();
                let cap_radius = Fixed::from_int(4);
                let cap_text_y = cap_y + ((cap_h - lh) / Fixed::from_int(2)).max(Fixed::ZERO);

                for (cap_idx, token) in key_text.split_whitespace().enumerate() {
                    if cap_idx > 0 {
                        *x += Fixed::from_int(3);
                    }
                    if *x >= max_x {
                        return false;
                    }
                    let mut fmt_buf = [0u8; 48];
                    let formatted = format_gui_keycap(token, &mut fmt_buf);
                    let (run_len, run_width) =
                        measure_stack_text(font, formatted, false, &mut glyphs);
                    let cap_w = (run_width + cap_pad_x * Fixed::from_int(2))
                        .round()
                        .max(cap_h);
                    if *x + cap_w > max_x && drawn > 0 {
                        return false;
                    }
                    let cap_rect = Rect::new(*x, cap_y, cap_w, cap_h);
                    paint.draw_clipped(
                        &DrawCommand::Fill {
                            area: cap_rect,
                            transform: paint.transform(),
                            quad: paint.quad_for(cap_rect),
                            color: cap_tint,
                            radius: cap_radius,
                            opa: 14,
                        },
                        clip,
                    );
                    paint.draw_clipped(
                        &DrawCommand::Border {
                            area: cap_rect,
                            transform: paint.transform(),
                            quad: paint.quad_for(cap_rect),
                            color: cap_border,
                            width: Fixed::ONE,
                            radius: cap_radius,
                            opa: 215,
                        },
                        clip,
                    );
                    if run_len > 0 {
                        let gx = *x + ((cap_w - run_width) / Fixed::from_int(2)).max(Fixed::ZERO);
                        paint.draw_clipped(
                            &DrawCommand::GlyphRun {
                                pos: Point::new(gx, cap_text_y),
                                transform: paint.transform(),
                                glyphs: &glyphs[..run_len],
                                font,
                                color: cap_fg,
                                style: GlyphStyle::PLAIN,
                                opa: 255,
                            },
                            clip,
                        );
                    }
                    *x += cap_w;
                }

                if !label_text.is_empty() {
                    *x += Fixed::from_int(6);
                    if *x < max_x {
                        let lw = draw_stack_text(
                            paint,
                            font,
                            label_text,
                            Point::new(*x, text_y),
                            label_color,
                            clip,
                            false,
                            &mut glyphs,
                        );
                        *x += lw;
                    }
                }
                drawn += 1;
                true
            };

        if let Some(km) = keymap.as_deref() {
            let mut chord_buf = [0u8; 48];
            let dedup_actions = km.pending().is_empty();
            let mut seen_actions: [&str; 16] = [""; 16];
            let mut seen_len = 0usize;
            for binding in km.active_bindings() {
                if dedup_actions && seen_actions[..seen_len].contains(&binding.action) {
                    continue;
                }
                if dedup_actions && seen_len < seen_actions.len() {
                    seen_actions[seen_len] = binding.action;
                    seen_len += 1;
                }
                let chord_str = binding.chord.format_label(&mut chord_buf);
                if !emit_pair(&mut *paint, chord_str, binding.label, &mut cursor_x) {
                    break;
                }
            }
        }
        for hint in bar.hints.iter() {
            if !emit_pair(&mut *paint, hint.key, hint.label, &mut cursor_x) {
                break;
            }
        }
    });
}

pub(crate) use help_bar_render::declaration as view_declaration;
pub fn view() -> crate::ui::View {
    help_bar_render::view()
        .with_leaf_intrinsic(apply_leaf_intrinsic, true)
        .with_layout_style(apply_layout_style)
}
