use mirui::ecs::Entity;
use mirui::prelude::*;

#[model(export)]
pub struct Panel {
    #[observe]
    pub open: bool,
    #[observe]
    pub flips: i32,
}

#[model]
impl Panel {
    pub fn new() -> Self {
        Self {
            open: false,
            flips: 0,
        }
    }

    pub fn active(&self) -> bool {
        self.open
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.flips += 1;
    }
}

#[model(export)]
pub struct Board {
    #[observe]
    pub taps: i32,
    pub panel: model!(owned Panel),
}

#[model]
impl Board {
    pub fn new() -> Self {
        Self {
            taps: 0,
            panel: Panel::new().into(),
        }
    }

    pub fn tap(&mut self, k: i32) {
        self.taps += k;
    }
}

#[component]
pub struct Surface {
    pub board: model!(Board),
    pub step: i32,
}

fn surface_tap(surface: &Surface) {
    surface.board.tap(surface.step);
}

fn board_of(surface: &Surface) -> &BoardHandle {
    &surface.board
}

/// A handle passed by reference, an owned child's handle bound to a
/// local, and mutating methods called through both.
fn confirm(state: &BoardHandle) {
    let panel = state.panel();
    if panel.active() && state.taps() > 8 {
        return;
    }
    panel.toggle();
}

#[system(export)]
pub fn taps(board: model!(Board), rows: query!(Surface)) {
    for surface in rows {
        surface_tap(surface);
        if board_of(surface).taps() > 20 {
            board_of(surface).panel().toggle();
        }
    }
    confirm(board);
}

#[compose(export)]
pub fn panel(board: model!(Board), k: i32) -> Entity {
    ui! {
        Column {
            View (height: 4) [Surface { board: board.clone(), step: k + 1 }]
            View (height: 4, width: $ board.taps() * 2 + board.panel().flips())
            View (height: 4, width: $ if board.panel().open() { 7 } else { 3 })
        }
    }
}
