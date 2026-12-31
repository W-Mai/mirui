use mirui::types::Fixed;
use mirui::ui;

fn main() {
    let mut app = mirui::app::App::headless(32, 32);
    let root = app.spawn_root().id();

    app.compose(root, |cx| {
        ui! {
            Column {
                Row (
                    visible: @parent.width { parent.width >= Fixed::from_int(256) },
                    padding: @width { width / 16 },
                )
                Text(
                    "Title",
                    font_size: @(parent.width, id(stage).height) {
                        if parent.width < stage.height { 18_u16 } else { 30_u16 }
                    },
                    height: @id(stage).width { stage.width },
                    min_height: @(parent.height as available_height) { available_height / 2 },
                    max_height: @id("stage").height as named_height { named_height },
                    max_width: @parent.width as available_width { available_width },
                )
                View (id: "stage", width: Fixed::from_int(320), height: Fixed::from_int(240))
            }
        }
    });
}
