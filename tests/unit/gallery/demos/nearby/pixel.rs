use super::*;

#[test]
fn all_scenery_scales_preserve_local_geometry_and_palette_roles() {
    for index in 0..3 {
        let theme = super::super::palette::theme(index);
        for kind in [
            Scenery::Logo,
            Scenery::Header,
            Scenery::Map,
            Scenery::Margins,
            Scenery::Landscape,
            Scenery::Ridge,
        ] {
            for (width, height) in [(16, 16), (48, 48), (320, 240), (640, 480)] {
                draw_scenery(kind, width, height, &theme, |command| match command {
                    DrawCommand::Fill { area, color, .. } => {
                        assert!(area.w > Fixed::ZERO && area.h > Fixed::ZERO);
                        assert_ne!(color, Color::rgb(255, 0, 255));
                    }
                    DrawCommand::FillPath { .. } => {}
                    _ => panic!("Scenery must emit fills and static contours"),
                });
            }
        }
    }
}
