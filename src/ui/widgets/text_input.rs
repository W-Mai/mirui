use crate::ecs::{Entity, World};

use crate::render::command::DrawCommand;
use crate::text::TextGeometry;
use crate::types::{Fixed, Point, Rect};
use crate::ui::outputs::Outputs;
use crate::ui::theme::{ColorToken, ThemedColor};

use super::text::TabSize;
use super::text_document::TextEditError;
use super::text_editing::{CursorBlinkPhase, TabKey, TextEditing};

/// Single-line editor appearance. TextEditing supplies its document and input behavior.
#[mirui::native(component)]
#[crate::component(requires(TextEditing))]
#[derive(Clone)]
pub struct TextInput {
    pub placeholder_color: ThemedColor,
    pub cursor_color: ThemedColor,
    pub focus_border_color: Option<ThemedColor>,
    pub selection_color: ThemedColor,
    pub preedit_underline_color: ThemedColor,
    /// Rows of text shown at once. One is a field, a single line that scrolls
    /// sideways and sends `Submitted` on Return; more is a text area, which
    /// wraps, takes a line break on Return and scrolls up and down.
    pub lines: u8,
    /// Optional upper bound for auto-growing inputs (`0` = fixed at `lines`).
    /// When `max_rows > lines`, the input wraps and grows from `lines` up to
    /// `max_rows` before scrolling vertically.
    pub max_rows: u8,
}

#[mirui::native]
impl TextInput {
    pub fn new() -> Self {
        Self {
            placeholder_color: ThemedColor::Token(ColorToken::OnSurfaceVariant),
            cursor_color: ThemedColor::Token(ColorToken::OnSurface),
            focus_border_color: Some(ThemedColor::Token(ColorToken::Primary)),
            selection_color: ThemedColor::Token(ColorToken::Primary),
            preedit_underline_color: ThemedColor::Token(ColorToken::Primary),
            lines: 1,
            max_rows: 0,
        }
    }

    pub fn with_lines(mut self, lines: u8) -> Self {
        self.lines = lines.max(1);
        self
    }

    pub fn with_max_rows(mut self, max_rows: u8) -> Self {
        self.max_rows = max_rows;
        self
    }

    /// Configure an auto-growing multiline input spanning `min_lines..=max_lines`.
    pub fn with_auto_grow(mut self, min_lines: u8, max_lines: u8) -> Self {
        let min_l = min_lines.max(1);
        self.lines = min_l;
        self.max_rows = max_lines.max(min_l);
        self
    }

    pub const fn effective_min_lines(&self) -> u8 {
        if self.lines < 1 { 1 } else { self.lines }
    }

    pub const fn effective_max_lines(&self) -> u8 {
        let min_l = self.effective_min_lines();
        if self.max_rows > min_l {
            self.max_rows
        } else {
            min_l
        }
    }

    pub const fn is_auto_grow(&self) -> bool {
        self.effective_max_lines() > self.effective_min_lines()
    }

    pub const fn is_multiline(&self) -> bool {
        self.effective_max_lines() > 1
    }

    pub fn with_placeholder_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.placeholder_color = color.into();
        self
    }

    pub fn with_cursor_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.cursor_color = color.into();
        self
    }

    pub fn with_focus_border_color(mut self, color: impl Into<Option<ThemedColor>>) -> Self {
        self.focus_border_color = color.into();
        self
    }

    pub fn without_focus_border(mut self) -> Self {
        self.focus_border_color = None;
        self
    }

    pub fn with_selection_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.selection_color = color.into();
        self
    }

    pub fn with_preedit_underline_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.preedit_underline_color = color.into();
        self
    }

    #[native(skip)]
    pub fn build() -> TextInputBuilder {
        TextInputBuilder {
            text_input: TextInput::new(),
            editing: None,
            style: (),
            direct: None,
            explicit: 0,
            placeholder: None,
            properties: (),
            bindings: (),
        }
    }
}

#[mirui::native]
impl Default for TextInput {
    fn default() -> Self {
        Self::new()
    }
}

pub struct TextInputBuilder<P = (), B = (), S = ()> {
    text_input: TextInput,
    editing: Option<TextEditing>,
    style: S,
    direct: Option<crate::ui::Style>,
    explicit: u64,
    placeholder: Option<alloc::borrow::Cow<'static, str>>,
    properties: P,
    bindings: B,
}

impl<P, B, S> TextInputBuilder<P, B, S> {
    pub fn capacity(mut self, capacity: usize) -> Result<Self, TextEditError> {
        self.editing = Some(self.editing.unwrap_or_default().with_capacity(capacity)?);
        Ok(self)
    }

    pub fn preedit_capacity(mut self, capacity: usize) -> Result<Self, TextEditError> {
        self.editing = Some(
            self.editing
                .unwrap_or_default()
                .with_preedit_capacity(capacity)?,
        );
        Ok(self)
    }

    pub fn placeholder(mut self, ph: impl Into<alloc::borrow::Cow<'static, str>>) -> Self {
        self.placeholder = Some(ph.into());
        self
    }

    pub fn font(mut self, token: impl Into<crate::render::font::FontToken>) -> Self {
        let bit = crate::ui::style::StyleField::font_stack.bit();
        assert!(self.explicit & bit == 0, "duplicate direct style property");
        self.explicit |= bit;
        self.direct.get_or_insert_default().set_font_token(token);
        self
    }

    pub fn font_stack(mut self, stack: impl Into<crate::render::font::FontStack>) -> Self {
        let bit = crate::ui::style::StyleField::font_stack.bit();
        assert!(self.explicit & bit == 0, "duplicate direct style property");
        self.explicit |= bit;
        self.direct.get_or_insert_default().set_font_stack(stack);
        self
    }

    pub fn font_size(mut self, size: impl Into<crate::ui::FontSize>) -> Self {
        let bit = crate::ui::style::StyleField::font_size.bit();
        assert!(self.explicit & bit == 0, "duplicate direct style property");
        self.explicit |= bit;
        self.direct.get_or_insert_default().set_font_size(size);
        self
    }

    pub fn text_color(mut self, color: impl Into<ThemedColor>) -> Self {
        let bit = crate::ui::style::StyleField::text_color.bit();
        assert!(self.explicit & bit == 0, "duplicate direct style property");
        self.explicit |= bit;
        self.direct.get_or_insert_default().set_text_color(color);
        self
    }

    pub fn placeholder_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.text_input.placeholder_color = color.into();
        self
    }

    pub fn cursor_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.text_input.cursor_color = color.into();
        self
    }

    pub fn focus_border_color(mut self, color: impl Into<Option<ThemedColor>>) -> Self {
        self.text_input.focus_border_color = color.into();
        self
    }

    pub fn without_focus_border(mut self) -> Self {
        self.text_input.focus_border_color = None;
        self
    }

    pub fn selection_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.text_input.selection_color = color.into();
        self
    }

    pub fn preedit_underline_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.text_input.preedit_underline_color = color.into();
        self
    }

    pub fn lines(mut self, lines: u8) -> Self {
        self.text_input.lines = lines.max(1);
        self
    }

    pub fn max_rows(mut self, max_rows: u8) -> Self {
        self.text_input.max_rows = max_rows;
        self
    }

    pub fn auto_grow(mut self, min_lines: u8, max_lines: u8) -> Self {
        let min_l = min_lines.max(1);
        self.text_input.lines = min_l;
        self.text_input.max_rows = max_lines.max(min_l);
        self
    }

    pub fn tab_key(mut self, tab_key: TabKey) -> Self {
        self.editing = Some(self.editing.unwrap_or_default().with_tab_key(tab_key));
        self
    }

    pub fn tab_size(mut self, tab_size: TabSize) -> Self {
        self.editing = Some(self.editing.unwrap_or_default().with_tab_size(tab_size));
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(TextInputBuilder,TextInput => TextEditing, data(text_input,editing,placeholder,direct,explicit));

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for TextInputBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> ((S, P), B) {
        crate::ui::view::insert_component(world, entity, self.text_input);
        if let Some(editing) = self.editing {
            crate::ui::view::insert_component(world, entity, editing);
        }

        if let Some(ph) = self.placeholder {
            world.insert(entity, Placeholder(ph));
        }
        if let Some(style) = self.direct {
            if let Some(node) = world.get_mut::<crate::ui::Widget>(entity) {
                node.claim(self.explicit);
            }
            crate::ui::style::apply_direct(world, entity, style, self.explicit);
        }
        ((self.style, self.properties), self.bindings)
    }
}

/// Optional placeholder text rendered when the buffer is empty. Stored
/// as a separate component so the common case (no placeholder) doesn't
/// pay extra bytes inside `TextInput`.
#[crate::component]
#[mirui::native(component)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placeholder(pub alloc::borrow::Cow<'static, str>);

#[mirui::native]
impl Placeholder {
    pub fn new(text: impl Into<alloc::borrow::Cow<'static, str>>) -> Self {
        Self(text.into())
    }

    #[native(skip)]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<&'static str> for Placeholder {
    fn from(text: &'static str) -> Self {
        Self(alloc::borrow::Cow::Borrowed(text))
    }
}

impl From<alloc::string::String> for Placeholder {
    fn from(text: alloc::string::String) -> Self {
        Self(alloc::borrow::Cow::Owned(text))
    }
}

impl From<alloc::borrow::Cow<'static, str>> for Placeholder {
    fn from(text: alloc::borrow::Cow<'static, str>) -> Self {
        Self(text)
    }
}

use super::text_editing::geometry::{
    Field, LineAlign, TextEditingLayoutHandle, input_content_rect_for_line, viewport,
};

#[crate::view(
    component = TextInput,
    name = "TextInput",
    invalidation = Layout,
    priority = 70
)]
fn text_input_render(
    // Placeholder remains a dependency of the prepared layout.
    rows: query!(
        TextInput,
        TextEditing,
        TextEditingLayoutHandle,
        optional Placeholder,
        optional crate::ui::text_input::TextInputCaret
    ),
    entity: entity!(),
    outputs: res!(optional Outputs<TextGeometry>),
    manager: res!(optional crate::render::font::FontManager),
    theme: res!(crate::ui::Theme),
    phase: res!(optional CursorBlinkPhase),
    paint: paint!(),
) {
    let Some((ti, editing, handle, _, caret_comp)) = rows.get(entity) else {
        return;
    };
    let Some(outputs) = outputs else {
        return;
    };
    let storage = outputs.storage();
    let face_limit = storage.layouts.limits().fallback_faces;
    let typography = paint.typography();
    let Ok(Some(fonts)) = storage.resolve_font_stack(
        manager.as_deref(),
        typography.font_stack,
        typography.font_size,
        face_limit,
    ) else {
        return;
    };
    let Some(layout) = storage.layouts.get(handle.0) else {
        return;
    };
    let metrics = fonts.metrics();
    let state = paint.state();
    let rect = paint.rect();
    let text_color = typography.text_color.resolve_in(&theme, state);
    let placeholder_color = ti.placeholder_color.resolve_in(&theme, state);
    let cursor_color = ti.cursor_color.resolve_in(&theme, state);
    let selection_color = ti.selection_color.resolve_in(&theme, state);
    let preedit_underline_color = ti.preedit_underline_color.resolve_in(&theme, state);

    let rows =
        super::text_editing::geometry::visible_rows(ti, rect, paint.style(), metrics.line_height);
    let multiline = ti.is_multiline();
    let field = Field {
        content: input_content_rect_for_line(
            rect,
            paint.style().border_inset(),
            paint.border_radius(),
            metrics.line_height,
            metrics.line_height * i32::from(rows),
            paint.style().layout.padding,
            if multiline {
                LineAlign::Top
            } else {
                LineAlign::Middle
            },
        ),
        line_height: metrics.line_height,
        rows,
        multiline,
    };
    let content_rect = field.content;
    let content_bounds = paint.transform().apply_rect_bbox(content_rect);
    let Some(content_clip) = paint.clip().intersect(&content_bounds) else {
        return;
    };
    let display_empty = editing.is_display_empty();
    let color = if display_empty {
        placeholder_color
    } else {
        text_color
    };
    let view = viewport(&layout, editing, &field);
    let (caret, scroll) = (view.caret, view.scroll_x);
    let transform = paint.transform();
    for (selection, underline) in [
        (editing.display_selection(), false),
        (editing.preedit_range().unwrap_or(0..0), true),
    ] {
        if editing.focused() && !selection.is_empty() && !display_empty {
            let selection = selection.start as u32..selection.end as u32;
            for line in layout.lines() {
                let range = line.carets();
                let carets = &layout.carets()[range.start as usize..range.end as usize];
                for run in layout.runs_for(*line).unwrap_or_default() {
                    let span = carets
                        .windows(2)
                        .filter(|pair| {
                            super::text::selected_pair(
                                pair,
                                run.text(),
                                run.bidi_level(),
                                &selection,
                            )
                        })
                        .fold(None, |span: Option<(i32, i32)>, pair| {
                            let left = pair[0].position.x.min(pair[1].position.x);
                            let right = pair[0].position.x.max(pair[1].position.x);
                            Some(span.map_or((left, right), |(start, end)| {
                                (start.min(left), end.max(right))
                            }))
                        });
                    if let Some((left, right)) = span.filter(|(left, right)| left < right) {
                        let line_top = crate::types::fixed::from_textflow(line.origin().y)
                            - super::text::baseline_in_line(metrics, metrics.line_height);
                        let sel_area = Rect {
                            x: content_rect.x - scroll + crate::types::fixed::from_textflow(left),
                            y: content_rect.y - view.scroll_y
                                + line_top
                                + if underline {
                                    metrics.line_height - Fixed::ONE
                                } else {
                                    Fixed::ZERO
                                },
                            w: crate::types::fixed::from_textflow(right - left),
                            h: if underline {
                                Fixed::ONE
                            } else {
                                metrics.line_height
                            },
                        };
                        let draw_color = if underline {
                            preedit_underline_color
                        } else {
                            selection_color
                        };
                        let draw_opa = if underline || draw_color.a < 255 {
                            255
                        } else {
                            80
                        };
                        paint.draw_clipped(
                            &DrawCommand::Fill {
                                area: sel_area,
                                transform,
                                quad: paint.quad_for(sel_area),
                                color: draw_color,
                                radius: Fixed::ZERO,
                                opa: draw_opa,
                            },
                            content_clip,
                        );
                    }
                }
            }
        }
    }
    super::text::draw_text_layout(
        paint,
        &layout,
        &fonts,
        super::text::TextPaint::new(
            Point {
                x: content_rect.x - scroll,
                y: content_rect.y - view.scroll_y,
            },
            transform,
            &content_clip,
            color,
        ),
        None,
    );

    if editing.focused() {
        let caret_cfg = caret_comp.copied().unwrap_or_default();
        let blink_on = !caret_cfg.blinking || phase.map(|phase| phase.0).unwrap_or(true);
        if blink_on
            && caret_cfg.shape != crate::ui::text_input::CursorShape::Hidden
            && let Some(caret) = caret
        {
            let caret_h = metrics.line_height.min(content_rect.h);
            let caret_x = content_rect.x + caret - scroll;
            let caret_y = content_rect.y + metrics.line_height * view.line as i32 - view.scroll_y;
            let cell_native = metrics.line_height <= Fixed::ONE;
            let (area, opa) = match caret_cfg.shape {
                crate::ui::text_input::CursorShape::Bar => (
                    Rect {
                        x: caret_x,
                        y: caret_y,
                        w: Fixed::ONE,
                        h: caret_h,
                    },
                    if cell_native { 96 } else { 255 },
                ),
                crate::ui::text_input::CursorShape::Block => (
                    Rect {
                        x: caret_x,
                        y: caret_y,
                        w: fonts.space_advance().max(Fixed::ONE),
                        h: caret_h,
                    },
                    140,
                ),
                crate::ui::text_input::CursorShape::Underline => (
                    Rect {
                        x: caret_x,
                        y: caret_y + (caret_h - Fixed::ONE).max(Fixed::ZERO),
                        w: fonts.space_advance().max(Fixed::ONE),
                        h: Fixed::ONE,
                    },
                    if cell_native { 96 } else { 255 },
                ),
                crate::ui::text_input::CursorShape::Hidden => unreachable!(),
            };
            paint.draw_clipped(
                &DrawCommand::Fill {
                    area,
                    transform: paint.transform(),
                    quad: paint.quad_for(area),
                    color: cursor_color,
                    radius: Fixed::ZERO,
                    opa,
                },
                content_clip,
            );
        }
    }
}

pub(crate) use text_input_render::declaration as view_declaration;

pub fn view() -> crate::ui::View {
    text_input_render::view()
        .with_cursor(|_, _, _, enabled, _| enabled.then_some(crate::surface::CursorIcon::Text))
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/text_input/tests.rs"]
mod tests;
