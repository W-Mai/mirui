use mirui::app::Setup;
use mirui::ecs::Entity;
use mirui::prelude::*;
use mirui::ui::widgets::Button;

const ACCENT: StylePreset = style!(
    width: 20,
    height: 10,
    bg_color: Color::rgb(20, 140, 180),
    text_color: Color::rgb(250, 100, 30),
    padding: 2,
);
const PILL: StylePreset<Button> = style!(
    width: 24,
    height: 12,
    border_radius: 4,
    normal_color: Color::rgb(40, 180, 70),
    pressed_color: Color::rgb(25, 75, 125),
    pressed_text_color: Color::rgb(255, 255, 0),
);

#[install(export)]
pub fn setup(app: &mut Setup<'_>) {
    app.with_style_sheet(
        StyleSheet::new()
            .class("accent", ACCENT)
            .class("pill", PILL),
    );
}

#[install(export)]
pub fn set_rules(app: &mut Setup<'_>) {
    let mut sheet = StyleSheet::default();
    sheet.set("accent", ACCENT);
    sheet.set("pill", PILL);
    sheet.set("extra", style!(height: 4));
    app.with_style_sheet(sheet);
}

#[install(export)]
pub fn trap(app: &mut Setup<'_>, divisor: i32) {
    app.with_style_sheet(
        StyleSheet::new().class("accent", style!(bg_color: Color::rgb(255, 0, 0))),
    );
    app.with_style_sheet(StyleSheet::new().class("new", style!(width: 31)));
    let _ = 5 / divisor;
}

#[compose(export)]
pub fn panel() -> Entity {
    ui! {
        Row () {
            View (id: "accent", class: "accent")
            Button (id: "pill", class: "pill")
            View (id: "new", class: "new", height: 4)
        }
    }
}
