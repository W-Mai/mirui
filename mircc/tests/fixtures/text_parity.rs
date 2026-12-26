use mirui::prelude::*;
use mirui::ui::widgets::{Text, TextDocument, TextEditing, TextInput};

const TITLE_CAPACITY: usize = 12;

#[model(export)]
pub struct Notes {
    pub search: model!(owned TextDocument),
    pub title: model!(owned TextDocument),
    #[observe]
    pub failures: i32,
    #[observe]
    pub probed: u32,
}

#[model]
impl Notes {
    pub fn new() -> Self {
        let mut title = TextDocument::new();
        title.set_capacity(TITLE_CAPACITY).expect("title storage");
        title.set_text("Draft").unwrap();
        Self {
            search: TextDocument::new().into(),
            title: title.into(),
            failures: 0,
            probed: 0,
        }
    }

    pub fn append(&mut self) {
        let end = self.title.len();
        if self.title.replace(end..end, "!").is_err() {
            self.failures += 1;
        }
    }

    pub fn publish(&mut self) {
        if !self.search.is_empty()
            && self
                .search
                .read_str(|text| self.title.set_text(text))
                .is_err()
        {
            self.failures += 10;
        }
        if self.search.set_text("").is_err() {
            self.failures += 100;
        }
    }

    pub fn fill(&mut self) {
        if self.search.set_text("Published").is_err() {
            self.failures += 1000;
        }
    }

    pub fn record(&mut self, length: u32) {
        self.probed = length;
    }
}

#[component]
pub struct Probed;

#[event]
fn probe(rows: query!(mut TextEditing; with Probed;), state: model!(Notes)) {
    for mut editor in rows {
        state.record(editor.read_str(|text| text.len()) as u32);
        if editor.set_text("Probed").is_err() {
            state.record(0);
        }
    }
}

#[compose(export)]
pub fn panel(state: model!(Notes)) -> Entity {
    let search = state.search();
    let title = state.title();
    let second = state.title();
    ui! {
        Column (gap: 2) {
            TextInput (id: "search", height: 24) [
                TextEditing::new(search),
            ] on TextEditing::Changed { state.record(event.len); }
                on TextEditing::Submitted { state.publish(); }
            Row (id: "title", height: 24) [
                TextEditing::new(title),
                Probed,
            ] {}
            TextInput (id: "mirror", height: 24) [
                TextEditing::new(second),
            ]
            TextInput (id: "private", height: 24, capacity: 16) [
                TextEditing::default(),
            ]
            Text (
                text: ${
                    let revision = state.title().revision();
                    let length = state.title().len();
                    format!("{} {}", length, revision)
                },
                capacity: 32,
                height: 16
            )
            View (width: ${ state.failures() + 1 }, height: 2)
            View (width: ${ state.probed() as i32 + 1 }, height: 2)
            View (id: "probe", width: 8, height: 8) on Tap(probe::callback(state.clone()))
            View (id: "append", width: 8, height: 8) on Tap { state.append(); }
            View (id: "fill", width: 8, height: 8) on Tap { state.fill(); }
        }
    }
}
