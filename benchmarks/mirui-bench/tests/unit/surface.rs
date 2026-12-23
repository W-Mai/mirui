use super::*;
use mirui::types::PhysicalRect;

#[test]
fn surface_tracks_dirty_rects_and_hashes_deterministically() {
    let mut surface = BenchSurface::for_profile(BenchProfile::Compact);
    assert_eq!(surface.physical_size(), (128, 128));
    assert_eq!(surface.pixels().len(), 128 * 128 * 2);

    let hash_zero = surface.hash_framebuffer();
    surface.begin_flush().unwrap();
    surface
        .flush(PhysicalRect::new(8, 12, 24, 16).unwrap())
        .unwrap();
    surface
        .flush(PhysicalRect::new(40, 4, 10, 20).unwrap())
        .unwrap();
    surface.end_flush().unwrap();

    assert_eq!(surface.last_frame().rect_count, 2);
    assert_eq!(surface.last_frame().dirty_pixels, 24 * 16 + 10 * 20);
    assert_eq!(surface.total_dirty_pixels(), 24 * 16 + 10 * 20);
    assert_eq!(surface.total_flushed_frames(), 1);

    // Mutate one pixel and verify FNV-64 hash changes and RGBA8888 export has right length.
    {
        let mut fb = surface.framebuffer();
        fb.pixels_mut()
            .unwrap()
            .set_pixel(0, 0, &mirui::types::Color::rgb(255, 128, 64));
    }
    assert_ne!(surface.hash_framebuffer(), hash_zero);
    assert_eq!(surface.copy_rgba8888().len(), 128 * 128 * 4);
}
