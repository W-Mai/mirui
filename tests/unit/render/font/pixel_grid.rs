use alloc::rc::Rc;
use core::cell::Cell;

use super::{
    Font, FontFaceId, FontMetrics, FontProvider, GlyphId, RasterGlyph, snap, snapped_ppems,
};
use crate::types::Fixed;

#[test]
fn sizes_snap_to_the_nearest_step_with_ties_down_and_a_floor() {
    for (asked, drawn) in [
        (1, 10),
        (6, 10),
        (10, 10),
        (14, 10),
        (15, 10),
        (16, 20),
        (24, 20),
        (25, 20),
        (26, 30),
        (35, 30),
    ] {
        assert_eq!(snap(10, asked), drawn, "{asked}");
    }
    assert_eq!(snap(1, 13), 13);
}

#[test]
fn raster_with_raster_and_visit_rasters_snap_output_ppem_identically() {
    struct RecordingProvider {
        base: Font,
        last_raster: Cell<Option<(u16, u16)>>,
        last_with_raster: Cell<Option<(u16, u16)>>,
        last_visit_rasters: Cell<Option<(u16, u16)>>,
    }

    impl FontProvider for RecordingProvider {
        fn face_id(&self) -> FontFaceId {
            self.base.face_id()
        }

        fn map_char(&self, ch: char) -> Option<GlyphId> {
            self.base.map_char(ch)
        }

        fn glyph_advance(&self, glyph: GlyphId, ppem: u16) -> Option<Fixed> {
            self.base.glyph_advance(glyph, ppem)
        }

        fn raster(
            &self,
            glyph: GlyphId,
            layout_ppem: u16,
            output_ppem: u16,
        ) -> Option<RasterGlyph<'_>> {
            self.last_raster.set(Some((layout_ppem, output_ppem)));
            self.base.provider().raster(glyph, layout_ppem, output_ppem)
        }

        fn with_raster(
            &self,
            glyph: GlyphId,
            layout_ppem: u16,
            output_ppem: u16,
            visit: &mut dyn FnMut(RasterGlyph<'_>),
        ) -> bool {
            self.last_with_raster.set(Some((layout_ppem, output_ppem)));
            self.base
                .provider()
                .with_raster(glyph, layout_ppem, output_ppem, visit)
        }

        fn visit_rasters(
            &self,
            glyphs: &[textflow::shaping::PositionedGlyph],
            layout_ppem: u16,
            output_ppem: u16,
            visit: &mut dyn FnMut(usize, RasterGlyph<'_>) -> bool,
        ) {
            self.last_visit_rasters
                .set(Some((layout_ppem, output_ppem)));
            self.base
                .provider()
                .visit_rasters(glyphs, layout_ppem, output_ppem, visit);
        }

        fn metrics(&self, ppem: u16) -> FontMetrics {
            self.base.metrics(ppem)
        }
    }

    let inner = Rc::new(RecordingProvider {
        base: Font::default(),
        last_raster: Cell::new(None),
        last_with_raster: Cell::new(None),
        last_visit_rasters: Cell::new(None),
    });
    let font = Font::from_provider("test-grid", 8, inner.clone()).with_pixel_grid(8);
    let gid = font.map_char('A').expect("fallback font covers A");
    let glyphs = [textflow::shaping::PositionedGlyph::new(
        gid,
        textflow::shaping::FlowPoint { x: 0, y: 0 },
    )];

    for (layout_ppem, output_ppem) in [
        (11, 17),
        (12, 24),
        (9, 19),
        (1, 1),
        (0, 20),
        (u16::MAX, u16::MAX),
    ] {
        let expected = snapped_ppems(8, layout_ppem, output_ppem);
        let _ = font.provider().raster(gid, layout_ppem, output_ppem);
        let _ = font
            .provider()
            .with_raster(gid, layout_ppem, output_ppem, &mut |_| {});
        font.provider()
            .visit_rasters(&glyphs, layout_ppem, output_ppem, &mut |_, _| true);

        assert_eq!(inner.last_raster.get(), Some(expected));
        assert_eq!(inner.last_with_raster.get(), Some(expected));
        assert_eq!(inner.last_visit_rasters.get(), Some(expected));
    }
    assert_eq!(snapped_ppems(8, 11, 17), (8, 16));
}
