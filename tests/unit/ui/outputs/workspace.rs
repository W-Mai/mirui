use super::*;
use crate::render::PlaneRequirements;
use crate::render::texture::ColorFormat;
use crate::test_support::tracked_allocations;
use crate::types::Color;

#[test]
fn borrowed_planes_preserve_stride_and_reject_missing_capacity_and_reentry() {
    let mut workspace = PaintWorkspace::default();
    let layout = PlaneLayout::new(2, 2, ColorFormat::RGBA8888, 16, PlaneRequirements::CPU).unwrap();
    assert!(!workspace.with_texture(layout, |_| panic!("unreserved plane")));
    let budget = MemoryBudget::new(layout.required_bytes());
    assert!(workspace.allocate(layout.required_bytes(), &budget));
    let expected = Color::rgba(11, 29, 47, 61);
    assert!(workspace.with_texture(layout, |texture| {
        assert_eq!(texture.stride, 16);
        assert_eq!(texture.alpha_mode, AlphaMode::Blend);
        assert!(texture.transient);
        assert_eq!(workspace.capacity(), layout.required_bytes());
        texture.pixels_mut().unwrap().set_pixel(1, 1, &expected);
        assert!(!workspace.with_texture(layout, |_| panic!("nested plane lease")));
    }));
    let allocations = tracked_allocations(|| {
        assert!(workspace.with_texture(layout, |texture| {
            assert_eq!(texture.read_pixels().unwrap().get_pixel(1, 1), expected);
        }));
    });
    assert_eq!(allocations, 0);
    assert_eq!(workspace.release(), layout.required_bytes());
    assert!(!workspace.with_texture(layout, |_| panic!("released plane")));
}

#[test]
fn unwinding_a_plane_callback_restores_the_borrow() {
    let mut workspace = PaintWorkspace::default();
    let layout = PlaneLayout::packed(1, 1, ColorFormat::RGBA8888).unwrap();
    let budget = MemoryBudget::new(layout.required_bytes());
    assert!(workspace.allocate(layout.required_bytes(), &budget));
    let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        workspace.with_texture(layout, |_| panic!("paint callback failed"));
    }));
    assert!(failure.is_err());
    assert!(workspace.with_texture(layout, |_| {}));
}

#[test]
fn target_bytes_and_paint_planes_share_budget_without_sharing_borrows() {
    let mut target = PaintWorkspace::default();
    let mut paint = PaintWorkspace::default();
    let layout = PlaneLayout::packed(4, 4, ColorFormat::RGBA8888).unwrap();
    let budget = MemoryBudget::new(96);
    assert!(target.allocate(32, &budget));
    assert!(!paint.allocate(65, &budget));
    assert!(paint.allocate(64, &budget));
    assert_eq!(budget.available(), 0);
    assert_eq!(
        target.with_bytes(33, |_| panic!("insufficient workspace")),
        Err::<(), _>(RenderError::MissingWorkspace)
    );
    assert_eq!(
        tracked_allocations(|| {
            for _ in 0..8 {
                target
                    .with_bytes(32, |bytes| {
                        bytes.fill(0x5a);
                        assert!(paint.with_texture(layout, |texture| {
                            texture.pixels_mut().unwrap().bytes_mut().fill(0xa5);
                        }));
                        assert!(bytes.iter().all(|byte| *byte == 0x5a));
                        assert_eq!(
                            target.with_bytes(1, |_| Ok(())),
                            Err(RenderError::InvalidScope)
                        );
                        Ok(())
                    })
                    .unwrap();
            }
        }),
        0
    );
    let failure = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = target.with_bytes(32, |_| -> Result<(), RenderError> {
            panic!("binding failed")
        });
    }));
    assert!(failure.is_err());
    target.with_bytes(32, |_| Ok(())).unwrap();
    target.release();
    paint.release();
    assert_eq!(budget.available(), 96);
    assert_eq!(target.with_bytes(0, |_| Ok(())), Ok(()));
    assert_eq!(budget.allocated(), 0);
}
