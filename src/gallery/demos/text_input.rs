extern crate alloc;

#[cfg(feature = "std")]
use crate::app::plugins::{ArrowFocus, KeyboardFocusPlugin};
#[cfg(feature = "std")]
use crate::core::history::HistoryLimits;
#[cfg(feature = "std")]
use crate::prelude::plugin::FpsSummaryPlugin;
use crate::prelude::*;
use crate::ui::IgnoreHitTest;
use crate::ui::text_input::{CursorShape, TextInputCaret};
use crate::ui::widgets::{
    ButtonSize, ParagraphStyle, Placeholder, TabKey, TextDocument, TextEditing,
};

const INITIAL_COMPOSER_TEXT: &str =
    "Auto-growing composer (1..4 rows).\nPress Tab, Return, or Undo/Redo.";

#[component]
struct ComposerField;

const fn cursor_shape_label(shape: CursorShape) -> &'static str {
    match shape {
        CursorShape::Bar => "Cur: Bar",
        CursorShape::Block => "Cur: Block",
        CursorShape::Underline => "Cur: Line",
        CursorShape::Hidden => "Cur: Off",
    }
}

const fn tab_key_label(tab: TabKey) -> &'static str {
    match tab {
        TabKey::Insert => "Tab: Insert",
        TabKey::Focus => "Tab: Focus",
    }
}

#[compose]
fn build_widgets_with_doc(doc: model!(optional TextDocument)) {
    let cursor_shape = Signal::new(CursorShape::Bar);
    let tab_mode = Signal::new(TabKey::Insert);

    let cursor_label = cursor_shape.clone();
    let tab_label = tab_mode.clone();
    let undo_doc = doc.clone();
    let undo_color_doc = doc.clone();
    let redo_doc = doc.clone();
    let redo_color_doc = doc.clone();

    let composer_editing = match doc {
        Some(shared) => TextEditing::new(shared).with_tab_key(TabKey::Insert),
        None => TextEditing::default()
            .with_tab_key(TabKey::Insert)
            .with_text(INITIAL_COMPOSER_TEXT)
            .unwrap_or_default(),
    };

    //~focus-start
    ui! {
        Column (
            style: StylePreset::CENTER,
            padding: 14,
            gap: 8,
            bg_color: ColorToken::Surface
        ) {
            Text (
                "Text input",
                frame: (Dimension::FULL, 24),
                max_width: 420,
                font_size: 18,
                text_color: ColorToken::OnSurface,
                paragraph: ParagraphStyle::label_start()
            )
            Row (
                width: Dimension::FULL,
                max_width: 420,
                height: 26,
                gap: 5,
                align: AlignItems::Center
            ) {
                Button (
                    id: "text_input_cursor_btn",
                    size: ButtonSize::Custom,
                    grow: 1,
                    height: 26,
                    padding: (4, 0),
                    border_radius: 6,
                    border: (ColorToken::Outline, 1),
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: ColorToken::Primary,
                    style: StylePreset::CENTER
                ) [
                    PointerFocus::Preserve,
                ] {
                    Text (
                        ${ cursor_shape_label(cursor_label.get()) },
                        grow: 1,
                        height: Dimension::FULL,
                        font_size: 11,
                        text_color: ColorToken::OnSurface,
                        paragraph: ParagraphStyle::label()
                    ) [
                        IgnoreHitTest,
                    ]
                } on Tap(|carets: query!(mut TextInputCaret)| {
                    let next = match cursor_shape.get() {
                        CursorShape::Bar => CursorShape::Block,
                        CursorShape::Block => CursorShape::Underline,
                        CursorShape::Underline | CursorShape::Hidden => CursorShape::Bar,
                    };
                    cursor_shape.set(next);
                    for mut caret in carets {
                        caret.shape = next;
                    }
                })
                Button (
                    id: "text_input_tab_btn",
                    size: ButtonSize::Custom,
                    grow: 1,
                    height: 26,
                    padding: (4, 0),
                    border_radius: 6,
                    border: (ColorToken::Outline, 1),
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: ColorToken::Primary,
                    style: StylePreset::CENTER
                ) [
                    PointerFocus::Preserve,
                ] {
                    Text (
                        ${ tab_key_label(tab_label.get()) },
                        grow: 1,
                        height: Dimension::FULL,
                        font_size: 11,
                        text_color: ColorToken::OnSurface,
                        paragraph: ParagraphStyle::label()
                    ) [
                        IgnoreHitTest,
                    ]
                } on Tap(|editors: query!(mut TextEditing; with ComposerField;)| {
                    let next = match tab_mode.get() {
                        TabKey::Insert => TabKey::Focus,
                        TabKey::Focus => TabKey::Insert,
                    };
                    tab_mode.set(next);
                    for mut editing in editors {
                        editing.set_tab_key(next);
                    }
                })
                Button (
                    id: "text_input_undo_btn",
                    size: ButtonSize::Custom,
                    frame: (52, 26),
                    padding: (4, 0),
                    border_radius: 6,
                    border: (ColorToken::Outline, 1),
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: ColorToken::Primary,
                    style: StylePreset::CENTER
                ) [
                    PointerFocus::Preserve,
                ] {
                    Text (
                        "Undo",
                        grow: 1,
                        height: Dimension::FULL,
                        font_size: 11,
                        text_color: ${
                            if undo_color_doc.as_ref().is_some_and(|d| d.history_summary().can_undo) {
                                ColorToken::Primary
                            } else {
                                ColorToken::OnSurfaceVariant
                            }
                        },
                        paragraph: ParagraphStyle::label()
                    ) [
                        IgnoreHitTest,
                    ]
                } on Tap {
                    if let Some(d) = &undo_doc {
                        let _ = d.undo();
                    }
                }
                Button (
                    id: "text_input_redo_btn",
                    size: ButtonSize::Custom,
                    frame: (52, 26),
                    padding: (4, 0),
                    border_radius: 6,
                    border: (ColorToken::Outline, 1),
                    normal_color: ColorToken::SurfaceVariant,
                    pressed_color: ColorToken::Primary,
                    style: StylePreset::CENTER
                ) [
                    PointerFocus::Preserve,
                ] {
                    Text (
                        "Redo",
                        grow: 1,
                        height: Dimension::FULL,
                        font_size: 11,
                        text_color: ${
                            if redo_color_doc.as_ref().is_some_and(|d| d.history_summary().can_redo) {
                                ColorToken::Primary
                            } else {
                                ColorToken::OnSurfaceVariant
                            }
                        },
                        paragraph: ParagraphStyle::label()
                    ) [
                        IgnoreHitTest,
                    ]
                } on Tap {
                    if let Some(d) = &redo_doc {
                        let _ = d.redo();
                    }
                }
            }
            TextInput (
                id: "text_input_single",
                capacity: 256,
                bg_color: ColorToken::SurfaceVariant,
                border: (ColorToken::Outline, 1),
                border_radius: 18,
                font_size: 14,
                frame: (Dimension::FULL, 36),
                max_width: 420
            ) [
                TextInputCaret::new(),
                Placeholder::new("Name (single-line field)"),
            ]
            TextInput (
                id: "text_input_composer",
                lines: 1,
                max_rows: 4,
                bg_color: ColorToken::SurfaceVariant,
                border: (ColorToken::Outline, 1),
                border_radius: 14,
                font_size: 14,
                padding: 10,
                width: Dimension::FULL,
                max_width: 420
            ) [
                ComposerField,
                composer_editing,
                TextInputCaret::new(),
                Placeholder::new("Notes (auto-grows 1..4 rows)"),
            ]
        }
    };
    //~focus-end
}

#[compose]
pub fn build_widgets() {
    ui! {
        build_widgets_with_doc (None)
    };
}

#[cfg(feature = "std")]
pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    app.add_plugin(FpsSummaryPlugin::default());
    app.add_plugin(KeyboardFocusPlugin::new().with_arrows(ArrowFocus::Fallback));
    crate::gallery::showcase_theme::install_sample(app);
    let mut initial_doc = TextDocument::indexed_from(INITIAL_COMPOSER_TEXT);
    initial_doc.enable_history(HistoryLimits::EDITOR_DEFAULT);
    let doc = app.add_model(initial_doc).finish();
    app.compose(parent, build_widgets_with_doc(Some(doc)));
}

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::at_most(480, 340);

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/text_input.rs"]
mod tests;
