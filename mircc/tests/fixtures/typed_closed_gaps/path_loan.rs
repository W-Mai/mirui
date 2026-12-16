// expect-errors: 1
use mirui::prelude::*;

fn probe() -> i32 {
    let mut path = Path::new();
    let cmds = path.commands();
    let _ = path.try_reserve_commands(3);
    cmds.len() as i32
}
