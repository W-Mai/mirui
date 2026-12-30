use mirui::app::App;
use mirui::input::event::scroll::{ScrollAxis, ScrollConfig, ScrollOffset};
use mirui::prelude::*;
use mirui::surface::framebuf::FramebufSurface;
use mirui::ui::{ConcentricRadius, FollowContour, IgnoreSafeArea};
use mirui_test_support::alloc_track::tracked_allocations;

#[test]
fn follow_contour_scroll_steady_state_is_zero_alloc() {
    let surface = FramebufSurface::builder(240, 240, |_, _| {})
        .screen_radius(Fixed::from_int(120))
        .build();
    let mut app = App::builder(surface).manual_clock().build();
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        ui! {
            Scroll (
                id: "scroller",
                width: Dimension::FULL,
                height: Dimension::FULL,
                row_gap: 6,
            ) [
                IgnoreSafeArea::all(),
                ScrollConfig {
                    direction: ScrollAxis::Vertical,
                    ..Default::default()
                },
            ] {
                Column (
                    width: Dimension::FULL,
                    height: Dimension::Auto,
                    row_gap: 6,
                    align: AlignItems::Center,
                ) [FollowContour::with_margin(Fixed::from_int(6))] {
                    walk 0..6 with _i {
                        View (
                            width: Dimension::FULL,
                            height: 40,
                            shrink: 0.0,
                            bg_color: ColorToken::SurfaceVariant,
                        ) [ConcentricRadius::minimum(Fixed::from_int(8))]
                    }
                }
            }
        }
    });

    // Warm up layout, safe-area table, concentric frames, and scroll buffers across two offsets.
    app.step();
    let scroller = app.find_by_id("scroller").unwrap();
    app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(48);
    app.step();
    app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(16);
    app.step();

    let allocs = tracked_allocations(|| {
        for step in 0..8 {
            app.world.get_mut::<ScrollOffset>(scroller).unwrap().y = Fixed::from_int(step * 12);
            app.step();
        }
    });
    assert_eq!(
        allocs, 0,
        "steady-state FollowContour scrolling must perform zero heap allocations"
    );
}
