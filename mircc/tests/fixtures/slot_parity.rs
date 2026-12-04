use mirui::app::Setup;
use mirui::prelude::*;
use mirui::ui::widgets::{Button, Text};

const CARD_GAP: i32 = 2;

#[model(export)]
pub struct Shelf {
    #[observe]
    pub online: bool,
}

#[model]
impl Shelf {
    pub fn new() -> Self {
        Self { online: false }
    }

    pub fn toggle(&mut self) {
        self.online = !self.online;
    }
}

ui!(compose PlainCard {
    @@header @@body @@footer
});

ui!(compose NestedCard {
    Column (grow: 1) {
        View (height: 20) {
            @@header
        }
        View (grow: 1) {
            @@body {
                Text ("Default body")
            }
        }
    }
});

ui!(compose SizedCard(pad: Fixed, radius: Fixed, caption: &'static str) {
    View (border_radius: radius, padding: Padding::all(pad), row_gap: CARD_GAP) {
        Text (caption, height: 12)
        @@body
    }
});

ui!(compose StatusCard(title: prop!(String), rows: prop!(i32)) {
    Column (height: 92) {
        Text (text: ${ title }, height: 22)
        View (width: 8, height: ${ rows.get() })
        PlainCard () {
            @body {
                Text (text: ${ title.get() })
                @@body
            }
        }
        SizedCard (pad: 1, radius: 2, caption: "nested") {
            @body {
                Text (text: ${ format!("{} / {}", title.get(), rows.get()) })
            }
        }
    }
});

#[install(export)]
pub fn setup(app: &mut Setup<'_>) {
    app.with_widget(ui!(compose PlainCard));
    app.with_widget(ui!(compose NestedCard));
    app.with_widget(ui!(compose SizedCard));
    app.with_widget(ui!(compose StatusCard));
    app.with_widget(ui!(compose Forward));
}

ui!(compose Forward(title: prop!(String)) {
    StatusCard (title: title, rows: 1)
});

#[compose]
fn sized(pad: i32) -> Entity {
    ui! {
        Column () {
            StatusCard (title: "param", rows: pad)
            Forward (title: "forwarded")
        }
    }
}

#[compose(export)]
pub fn panel(shelf: model!(Shelf)) -> Entity {
    ui! {
        Column (gap: 2) {
            PlainCard () {
                @body {
                    Text ("body content")
                }
                @footer {
                    Text ("footer text")
                }
            }
            NestedCard (height: 60) {
                @header {
                    Text ("title")
                }
            }
            SizedCard (pad: 8, radius: 12) {
                @body {
                    Text ("bordered")
                }
                Text ("appended")
            }
            StatusCard (
                title: ${ if shelf.online() { "Online" } else { "Standby" } },
                rows: ${ if shelf.online() { 12 } else { 4 } },
                id: "status",
            ) {
                @body {
                    Button (id: "toggle", text: "Toggle", frame: (72, 28)) on Tap { shelf.toggle(); }
                }
            }
            StatusCard (title: "Fixed", rows: 3)
            sized (3)
            walk $ 0..2 with index {
                SizedCard (pad: 1, caption: "walked") {
                    @body {
                        View (width: index + 1, height: 2)
                    }
                }
            }
        }
    }
}
