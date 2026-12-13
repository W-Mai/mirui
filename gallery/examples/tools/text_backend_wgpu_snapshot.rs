mod backend_snapshot_support;

use std::env;
use std::path::PathBuf;
use std::time::Duration;

use mirui::prelude::*;
use mirui::render::{RenderError, wgpu::WgpuRendererFactory};
use mirui::surface::wgpu_surface::WgpuSurface;

use backend_snapshot_support::write_png;
use gallery::backend_parity::{HEIGHT, WIDTH, build};

fn main() {
    let path = env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/screenshots/text-parity-wgpu.png"));
    let backend =
        WgpuSurface::new("mirui text parity", WIDTH, HEIGHT).expect("WGPU surface initialization");
    let mut app = App::builder(backend)
        .with_factory(WgpuRendererFactory::new())
        .build();
    build(&mut app);
    let mut texture = None;
    for _ in 0..16 {
        while app.backend.poll_event().is_some() {}
        match app.snapshot() {
            Ok(Some(frame)) => {
                texture = Some(frame);
                break;
            }
            Err(RenderError::SurfaceUnavailable) => {
                app.backend.frame_end().expect("maintain surface");
                std::thread::sleep(Duration::from_millis(16));
            }
            Ok(None) => panic!("WGPU framebuffer readback was empty"),
            Err(error) => panic!("WGPU snapshot failed: {error:?}"),
        }
    }
    let texture = texture.expect("WGPU swapchain remained unavailable");
    write_png(&path, &texture);
    eprintln!("saved {}", path.display());
}
