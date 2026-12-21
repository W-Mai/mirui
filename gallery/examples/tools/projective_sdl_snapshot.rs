mod backend_snapshot_support;
mod projective_demo_fixture;

use std::env;
use std::path::PathBuf;

use mirui::prelude::*;
use mirui::render::ProjectiveFallback;
use mirui::surface::sdl_gpu::SdlGpuSurface;

use backend_snapshot_support::write_png;
use gallery::backend_parity::{HEIGHT, WIDTH};
use projective_demo_fixture::{Demo, build};

fn main() {
    let path = env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/screenshots/projective-sdl.png"));
    let frames = env::args()
        .nth(2)
        .map_or(45, |s| s.parse().expect("frame count"));
    let demo = Demo::parse(&env::args().nth(3).unwrap_or_else(|| "flip_card".into()));
    let backend =
        SdlGpuSurface::new("mirui projective parity", WIDTH, HEIGHT).expect("SDL GPU surface");
    let mut app = App::builder(backend)
        .projective_fallback(ProjectiveFallback::new(vec![0; 2 * 1024 * 1024]))
        .build();
    build(&mut app, demo, frames);

    let texture = app
        .snapshot()
        .expect("SDL GPU draw")
        .expect("SDL GPU framebuffer readback");
    write_png(&path, &texture);
    eprintln!("saved {}", path.display());
}
