mod backend_snapshot_support;

use std::env;
use std::path::PathBuf;

use mirui::prelude::*;
use mirui::surface::sdl_gpu::SdlGpuSurface;
use mirui::surface::{VsyncSurfaceBuilder, WindowSurfaceBuilder};

use backend_snapshot_support::write_png;
use gallery::backend_parity::{HEIGHT, WIDTH, build};

fn main() {
    let path = env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/screenshots/text-parity-sdl.png"));
    let backend = SdlGpuSurface::builder()
        .title("mirui text parity")
        .size(WIDTH, HEIGHT)
        .vsync(false)
        .build()
        .expect("SDL GPU surface");
    let mut app = App::new(backend);
    build(&mut app);
    let texture = app
        .snapshot()
        .expect("SDL draw")
        .expect("SDL framebuffer readback");
    write_png(&path, &texture);
    eprintln!("saved {}", path.display());
}
