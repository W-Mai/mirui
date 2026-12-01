use super::model::{TodoItemModel, TodoModel};
use crate::core::model::ModelHandle;
use crate::prelude::*;
use crate::ui::icons::ICON_CHECK;
use crate::ui::widgets::{Button, Icon, ParagraphStyle, Text};

const ACTION: StylePreset = style!(grow: 1, border_radius: 17);
const LIST_WIDTH: StylePreset = style!(width: Dimension::FULL, max_width: 280);

#[compose]
fn todo_row(item: model!(TodoItemModel)) -> Entity {
    let title = item.read(|item| item.title.clone());
    ui! {
        Button (
            style: LIST_WIDTH,
            height: 40,
            border_radius: 14,
            normal_color: ColorToken::SurfaceVariant,
            pressed_color: ColorToken::Primary,
            text_color: ColorToken::OnSurface
        ) {
            Text (
                text: title,
                grow: 1,
                paragraph: ParagraphStyle::label()
            )
            Icon (
                path: ICON_CHECK,
                color: ThemedColor::Token(ColorToken::Success),
                left: 12,
                top: 10,
                frame: 20,
                visible: ${ item.completed() }
            )
        } on Tap { item.toggle(); }
    }
}

#[compose]
pub fn build_widgets(todo: model!(TodoModel)) {
    ui! {
        Column (
            align: AlignItems::Center,
            padding: 16,
            gap: 8
        ) {
            Text (
                text: ${ format_args!("{} remaining", todo.remaining()) },
                capacity: usize::MAX.ilog10() as usize + 1 + " remaining".len(),
                style: LIST_WIDTH,
                height: 30,
                font_size: 18,
                text_color: ColorToken::OnSurface,
                paragraph: ParagraphStyle::label()
            )
            Row (
                style: LIST_WIDTH,
                height: 42,
                padding: 4,
                gap: 4,
                bg_color: ColorToken::SurfaceVariant,
                border_radius: 21,
                font_size: 13
            ) {
                Button (
                    "Add",
                    style: ACTION,
                    text_color: ColorToken::OnPrimary,
                    normal_color: ColorToken::Primary
                ) on Tap {
                    if let Err(error) = todo.add() {
                        crate::warn!("cannot add task: {:?}", error);
                    }
                }
                Button (
                    "Rotate",
                    style: ACTION,
                    normal_color: ColorToken::Outline,
                    text_color: ColorToken::OnSurface
                ) on Tap { todo.rotate(); }
                Button (
                    "Clear",
                    style: ACTION,
                    normal_color: ColorToken::Outline,
                    text_color: ColorToken::OnSurface
                ) on Tap { todo.clear_completed(); }
            }
            Scroll (style: LIST_WIDTH, gap: 8) {
                walk ${ todo.items().entries() } with row by row.0 {
                    todo_row (row.1)
                }
            }
        }
    };
}
