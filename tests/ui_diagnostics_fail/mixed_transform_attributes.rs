use mirui::prelude::*;

fn main() {
    let mut app = App::headless(16, 16);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            View (transform: mirui::types::Transform::IDENTITY, scale: 0.95)
        }
    });
}

