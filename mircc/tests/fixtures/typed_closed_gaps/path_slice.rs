// expect: 17
use mirui::prelude::*;
use mirui::render::path::PathCmd;

fn borrow(path: &Path) -> &[PathCmd] {
    path.commands()
}

fn probe() -> i32 {
    let mut rect = Path::rect(
        Fixed::ZERO,
        Fixed::ZERO,
        Fixed::from_int(12),
        Fixed::from_int(7),
    );
    let cmds = borrow(&rect);
    let part = &cmds[1..];
    let result = match &part[0] {
        PathCmd::LineTo(p) => p.x.to_int() + cmds.len() as i32,
        _ => 0,
    };
    let _ = rect.try_reserve_commands(2);
    if Path::new().commands().is_empty() {
        return result;
    }
    0
}
