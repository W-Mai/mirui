use super::save_png;
use crate::render::texture::{ColorFormat, Texture};

#[test]
fn save_png_supports_rgb565_and_rgba8888() {
    let dir = std::env::temp_dir().join(format!("mirui-save-png-test-{}", std::process::id()));
    let path_565 = dir.join("rgb565.png");
    let path_rgba = dir.join("rgba.png");

    let mut buf_565 = alloc::vec![0u8; 4 * 2 * 2];
    buf_565[0..2].copy_from_slice(&0xF800u16.to_le_bytes()); // red
    buf_565[2..4].copy_from_slice(&0x07E0u16.to_le_bytes()); // green
    buf_565[4..6].copy_from_slice(&0x001Fu16.to_le_bytes()); // blue
    let tex_565 = Texture::new(&mut buf_565, 4, 2, ColorFormat::RGB565).unwrap();
    save_png(&path_565, &tex_565).expect("save_png rgb565");
    let bytes = std::fs::read(&path_565).unwrap();
    assert_eq!(&bytes[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);

    let mut buf_rgba = alloc::vec![0xFFu8; 4 * 2 * 4];
    let tex_rgba = Texture::new(&mut buf_rgba, 4, 2, ColorFormat::RGBA8888).unwrap();
    save_png(&path_rgba, &tex_rgba).expect("save_png rgba8888");
    let bytes_rgba = std::fs::read(&path_rgba).unwrap();
    assert_eq!(&bytes_rgba[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);

    let _ = std::fs::remove_dir_all(&dir);
}
