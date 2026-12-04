use mirui::app::Setup;
use mirui::ecs::Entity;
use mirui::input::event::scroll::ScrollConfig;
use mirui::prelude::*;
use mirui::ui::IgnoreHitTest;
use mirui::ui::layout::{FlexDirection, Position};
use mirui::ui::widgets::{Button, Checkbox, ProgressBar, Slider, Switch, TabBar, Text, TextInput};

const THICK: StylePreset = style!(border_width: 4);

#[install(export)]
pub fn setup(app: &mut Setup<'_>) {
    app.with_style_sheet(
        StyleSheet::new()
            .class("relative", style!(position: Position::Flex))
            .class("thick", style!(border_width: 5)),
    );
}

const ROWS: u8 = 5;
const TINT: Color = Color::rgb(14, 0, 0);

#[compose]
fn input_from(rows: u8, tint: Color) -> Entity {
    ui! {
        TextInput (id: "input_params", lines: rows, cursor_color: tint, focus_border_color: tint)
    }
}

#[compose(export)]
pub fn panel() -> Entity {
    let offset = Signal::new(7);
    let label = Signal::new(3);
    ui! {
        Column (id: "root") {
            View (id: "view") {}
            Row (id: "row") {}
            Stack (id: "stack") {}
            Column (id: "column_as_row", direction: FlexDirection::Row) {}
            Scroll (id: "scroll") {}
            Scroll (
                id: "scroll_authored",
                grow: 2,
                min_width: 3,
                min_height: 4,
                clip_children: false,
            ) [ ScrollConfig { elastic: true, ..Default::default() } ] {}
            Spacer (id: "spacer")
            Spacer (id: "spacer_tapped") on Tap {}
            Spacer (id: "spacer_key") on Key {}
            View (id: "explicit_ignore") [IgnoreHitTest] on Tap {}
            View (id: "left", left: 5) {}
            View (id: "top_with_class", top: 6, class: "relative") {}
            View (id: "bound_left_with_class", left: ${ offset.get() }, class: "relative") {}
            View (id: "relative", left: 5, position: Position::Flex) {}
            View (id: "bordered", border_color: Color::rgb(1, 2, 3)) {}
            View (id: "bordered_width", border_color: Color::rgb(1, 2, 3), border_width: 3) {}
            View (id: "bordered_pair", border: (Color::rgb(1, 2, 3), 2)) {}
            View (id: "bordered_class", border_color: Color::rgb(1, 2, 3), class: "thick") {}
            View (id: "bordered_preset", border_color: Color::rgb(1, 2, 3), style: THICK) {}
            View (id: "moved", translate: (3, 4), scale: 2, rotate: 5) {}
            View (id: "shorthands", frame: 9, gap: 6, opacity: 128) {}
            TextInput (id: "input_default")
            TextInput (
                id: "input_styled",
                lines: 3,
                placeholder_color: ColorToken::Primary,
                cursor_color: Color::rgb(12, 0, 0),
                focus_border_color: Color::rgb(13, 0, 0),
            )
            TextInput (id: "input_zero_lines", lines: 0)
            TextInput (id: "input_const_lines", lines: ROWS)
            input_from(4, TINT)
            Text (id: "caption", "caption", max_lines: 2, line_height: 14, capacity: 12)
            Button (
                id: "key",
                "go",
                max_lines: 3,
                normal_color: Color::rgb(9, 0, 0),
                pressed_color: Color::rgb(10, 0, 0),
                pressed_text_color: Color::rgb(11, 0, 0),
            )
            Button (id: "bound_key", text: ${ format_args!("{}", label.get()) })
            Slider (
                id: "slider",
                value: Fixed::from_int(150),
                min: Fixed::from_int(100),
                max: Fixed::from_int(200),
                track_color: Color::rgb(1, 0, 0),
                fill_color: Color::rgb(2, 0, 0),
                thumb_color: Color::rgb(3, 0, 0),
            )
            Switch (
                id: "switch",
                on: true,
                on_color: Color::rgb(4, 0, 0),
                off_color: Color::rgb(5, 0, 0),
            )
            Checkbox (
                id: "checkbox",
                checked: true,
                checked_color: Color::rgb(6, 0, 0),
                unchecked_color: Color::rgb(7, 0, 0),
            )
            ProgressBar (id: "progress", value: Fixed::from_ratio(1, 2))
            TabBar (
                id: "tabs",
                selected: 2,
                count: 4,
                indicator_color: Color::rgb(8, 0, 0),
                indicator_height: Fixed::from_int(3),
            )
        }
    }
}
