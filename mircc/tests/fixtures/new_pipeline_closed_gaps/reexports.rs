// `pub(super) use` and type-alias re-exports, and consts reached through
// a module re-export. Native: 3 + 40 + 7 = 50.
// expect: 50
mod model {
    pub struct Game {
        pub hp: i32,
    }
    pub type GameHandle = Game;
}

mod player {
    mod stats {
        pub const WARRIOR: i32 = 40;
        pub fn bonus() -> i32 {
            7
        }
    }
    pub use stats::WARRIOR;
    pub(super) use stats::bonus;
}

use model::GameHandle;

fn probe() -> i32 {
    let g: GameHandle = crate::model::Game { hp: 3 };
    g.hp + player::WARRIOR + player::bonus()
}
