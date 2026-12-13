use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

use mirui::prelude::*;
use mirui::render::texture::ColorFormat;
use mirui::surface::FramebufferAccess;
use mirui::surface::framebuf::FramebufSurface;

type SnapshotSurface = FramebufSurface<fn(&[u8], PhysicalRect)>;
pub type SnapshotApp = App<SnapshotSurface>;

fn write_png(path: &Path, width: u16, height: u16, pixels: &[u8]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create snapshot directory");
    }
    let file = BufWriter::new(File::create(path).expect("create snapshot"));
    let mut encoder = png::Encoder::new(file, width.into(), height.into());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("write PNG header");
    writer.write_image_data(pixels).expect("write PNG pixels");
}

pub fn render(
    output: &Path,
    viewport: (u16, u16),
    allow_partial: bool,
    make: impl FnOnce(SnapshotSurface) -> AppBuilder<SnapshotSurface>,
    setup: impl FnOnce(&mut SnapshotApp) -> Entity,
) {
    let pixels = capture(
        viewport,
        allow_partial,
        make,
        setup,
        &output.display().to_string(),
    );
    write_png(output, viewport.0, viewport.1, &pixels);
    println!("wrote {}", output.display());
}

/// Renders one frame and returns its RGBA8888 rows.
pub fn capture(
    viewport: (u16, u16),
    allow_partial: bool,
    make: impl FnOnce(SnapshotSurface) -> AppBuilder<SnapshotSurface>,
    setup: impl FnOnce(&mut SnapshotApp) -> Entity,
    label: &str,
) -> Vec<u8> {
    let (width, height) = viewport;
    let flush: fn(&[u8], PhysicalRect) = |_, _| {};
    let backend = FramebufSurface::with_format(width, height, ColorFormat::RGBA8888, flush);
    let mut app = make(backend).build();
    app.with_default_systems();

    let root = setup(&mut app);
    app.set_root(root);
    app.prepare_text_layout()
        .expect("prepare Gallery snapshot text layout capacity");
    app.systems.run_all(&mut app.world).unwrap();
    if let Err(error) = app.render() {
        if !allow_partial {
            panic!("snapshot render failed: {error:?}");
        }
        eprintln!("partial snapshot {label}: {error:?}");
    }

    let texture = app.backend.framebuffer();
    let pixels = texture.read_pixels().expect("read snapshot pixels");
    assert_eq!(pixels.stride(), usize::from(width) * 4);
    assert_eq!(pixels.bytes().len(), pixels.stride() * usize::from(height));
    pixels.bytes().to_vec()
}
