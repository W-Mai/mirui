// A framework model constructor makes a prepared local; its `&mut self`
// methods update the local in place and its `&self` methods read it.
// Native: 5 + 6400 + 1000 = 7405.
// expect: 7405
use mirui::ui::widgets::TextDocument;

fn prepare(text: &str) -> TextDocument {
    let mut d = TextDocument::new();
    d.set_capacity(64).unwrap();
    if d.set_text(text).is_err() {
        d.set_capacity(0).unwrap();
    }
    d
}

fn probe() -> i32 {
    let d = prepare("Draft");
    d.len() as i32 + d.capacity().unwrap_or(0) as i32 * 100 + d.revision() as i32 * 1000
}
