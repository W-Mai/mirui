use super::*;

#[test]
fn padded_rgb565_samples_match_rgba_reference() {
    let [reference, normal, swapped] = sample_textures();
    let reference = reference.read_pixels().unwrap();
    let normal = normal.read_pixels().unwrap();
    let swapped = swapped.read_pixels().unwrap();
    for y in 0..2 {
        for x in 0..3 {
            let expected = reference.get_pixel(x, y);
            assert_eq!(normal.get_pixel(x, y), expected);
            assert_eq!(swapped.get_pixel(x, y), expected);
        }
    }
}
