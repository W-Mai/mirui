use mirui::prelude::*;
use mirui::render::texture::ColorFormat;
use mirui::surface::{DisplayContour, SafeAreaInsets};

#[preview(
    name = "Curved HiDPI",
    size = (240, 240),
    theme = "dark",
    dpr = 2.0,
    radius = 34,
    screen_insets = 1,
    format = "rgb565"
)]
#[preview(
    name = "Explicit Safe Area",
    size = (320, 240),
    dpr = 1.5,
    radius = 18,
    screen_insets = (2, 4, 2, 4),
    safe_insets = (16, 12, 16, 12),
    format = "bgra8888"
)]
fn physical_panel() -> Entity {
    ui! {
        Column (
            id: "root_col",
            width: Dimension::FULL,
            height: Dimension::FULL,
            bg_color: ColorToken::Surface
        ) {
            Text (id: "label", "Physical Preview", text_color: ColorToken::OnSurface)
        }
    }
}

#[test]
fn preview_attr_applies_physical_display_metadata_to_preview_app() {
    let mut curved = physical_panel::preview_at(0);
    assert_eq!(curved.spec().scale_q8, 512);
    assert_eq!(curved.spec().screen_radius, 34);
    assert_eq!(curved.spec().screen_insets, [1, 1, 1, 1]);
    assert_eq!(curved.spec().safe_insets, None);
    assert_eq!(curved.spec().format, Some(ColorFormat::RGB565));

    assert_eq!(curved.viewport().logical_size(), (240, 240));
    assert_eq!(curved.viewport().physical_size(), (480, 480));
    assert_eq!(curved.viewport().scale(), Fixed::from_int(2));
    {
        let tex = curved
            .snapshot()
            .expect("render curved snapshot")
            .expect("curved snapshot texture");
        assert_eq!((tex.width(), tex.height()), (480, 480));
        assert_eq!(tex.format(), ColorFormat::RGB565);
    }

    let bezel = SafeAreaInsets::uniform(Fixed::from_int(1));
    let corner = DisplayContour::new(
        Fixed::from_int(238),
        Fixed::from_int(238),
        Fixed::from_int(34),
    )
    .inscribed_safe_area();
    let expected_safe = SafeAreaInsets {
        top: bezel.top + corner.top,
        right: bezel.right + corner.right,
        bottom: bezel.bottom + corner.bottom,
        left: bezel.left + corner.left,
    };
    let root_col = curved.find_by_id("root_col").expect("root_col entity");
    let rect = curved.rect_of(root_col).expect("root_col rect");
    assert_eq!(rect.x, expected_safe.left);
    assert_eq!(rect.y, expected_safe.top);
    assert_eq!(
        rect.w,
        Fixed::from_int(240) - expected_safe.left - expected_safe.right
    );

    let mut explicit = physical_panel::preview_at(1);
    assert_eq!(explicit.spec().scale_q8, 384);
    assert_eq!(explicit.spec().screen_radius, 18);
    assert_eq!(explicit.spec().screen_insets, [2, 4, 2, 4]);
    assert_eq!(explicit.spec().safe_insets, Some([16, 12, 16, 12]));
    assert_eq!(explicit.spec().format, Some(ColorFormat::BGRA8888));

    assert_eq!(explicit.viewport().logical_size(), (320, 240));
    assert_eq!(explicit.viewport().physical_size(), (480, 360));
    assert_eq!(explicit.viewport().scale(), Fixed::from_bits(384));
    {
        let tex = explicit
            .snapshot()
            .expect("render explicit snapshot")
            .expect("explicit snapshot texture");
        assert_eq!((tex.width(), tex.height()), (480, 360));
        assert_eq!(tex.format(), ColorFormat::BGRA8888);
    }
    let eroot = explicit.find_by_id("root_col").expect("explicit root_col");
    let erect = explicit.rect_of(eroot).expect("explicit root_col rect");
    assert_eq!(erect.x, Fixed::from_int(12));
    assert_eq!(erect.y, Fixed::from_int(16));
    assert_eq!(erect.w, Fixed::from_int(320 - 12 - 12));
    assert_eq!(erect.h, Fixed::from_int(240 - 16 - 16));
}
