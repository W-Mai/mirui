use super::{PlaneError, PlaneLayout, PlaneRequirements};
use crate::render::texture::ColorFormat;

fn any_format() -> ColorFormat {
    match kani::any::<u8>() % 5 {
        0 => ColorFormat::RGB565,
        1 => ColorFormat::RGB565Swapped,
        2 => ColorFormat::RGB888,
        3 => ColorFormat::RGBA8888,
        _ => ColorFormat::BGRA8888,
    }
}

#[kani::proof]
fn proof_plane_requirements_power_of_two_contract() {
    let addr: usize = kani::any();
    let stride: usize = kani::any();
    match PlaneRequirements::new(addr, stride) {
        Ok(req) => {
            assert!(addr.is_power_of_two() && stride.is_power_of_two());
            assert_eq!(req.address_alignment(), addr);
            assert_eq!(req.stride_alignment(), stride);
        }
        Err(PlaneError::InvalidAlignment) => {
            assert!(!addr.is_power_of_two() || !stride.is_power_of_two());
        }
        Err(_) => unreachable!("unexpected error variant"),
    }
}

#[kani::proof]
fn proof_plane_layout_aligned_invariants_and_pixel_bounds() {
    let width: u8 = kani::any();
    let height: u8 = kani::any();
    kani::assume(width <= 16 && height <= 16);
    let format = any_format();
    let stride_align = match kani::any::<u8>() % 5 {
        0 => 1usize,
        1 => 2,
        2 => 4,
        3 => 8,
        _ => 16,
    };
    let req = PlaneRequirements::new(1, stride_align).expect("power-of-two alignment");

    match PlaneLayout::aligned(u16::from(width), u16::from(height), format, req) {
        Ok(layout) => {
            assert!(width >= 1 && height >= 1);
            let bpp = format.bytes_per_pixel();
            let row_bytes = usize::from(width) * bpp;
            assert!(layout.stride_bytes() >= row_bytes);
            assert_eq!(layout.stride_bytes() & (stride_align - 1), 0);
            assert_eq!(
                layout.required_bytes(),
                layout.stride_bytes() * usize::from(height)
            );
            let min_b = layout.minimum_bytes();
            assert!(min_b <= layout.required_bytes());
            assert_eq!(
                min_b,
                (usize::from(height) - 1) * layout.stride_bytes() + row_bytes
            );

            // Any in-bounds pixel (x, y) fits completely inside `minimum_bytes`.
            let x: u8 = kani::any();
            let y: u8 = kani::any();
            kani::assume(x < width && y < height);
            let off = usize::from(y) * layout.stride_bytes() + usize::from(x) * bpp;
            assert!(off + bpp <= min_b);
        }
        Err(PlaneError::EmptyDimensions) => {
            assert!(width == 0 || height == 0);
        }
        Err(_) => unreachable!("bounded aligned layout cannot fail with other errors"),
    }
}

#[kani::proof]
fn proof_plane_layout_bind_enforces_capacity_and_alignment() {
    let width: u8 = kani::any();
    let height: u8 = kani::any();
    kani::assume(width >= 1 && width <= 4 && height >= 1 && height <= 4);
    let format = any_format();
    let stride_align = if kani::any() { 1usize } else { 4usize };
    let req = PlaneRequirements::new(1, stride_align).unwrap();
    let layout = PlaneLayout::aligned(u16::from(width), u16::from(height), format, req).unwrap();

    let mut storage = [0u8; 64];
    let len: usize = kani::any();
    kani::assume(len <= storage.len());

    match layout.bind(&mut storage[..len]) {
        Ok(mut plane) => {
            assert!(len >= layout.required_bytes());
            assert_eq!(plane.layout(), layout);
            assert_eq!(plane.bytes_mut().len(), layout.required_bytes());
        }
        Err(PlaneError::InsufficientCapacity {
            required,
            available,
        }) => {
            assert_eq!(required, layout.required_bytes());
            assert_eq!(available, len);
            assert!(len < layout.required_bytes());
        }
        Err(_) => unreachable!("address_alignment == 1 cannot fail alignment"),
    }
}
