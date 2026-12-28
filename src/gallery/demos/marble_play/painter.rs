//! The basic rasterizer accepts pixel geometry, translations and blit
//! destinations. Resolve a uniform fit here, before submitting each shape.
//! The same transform is inverted for input and reused for local damage.
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::*;
use crate::render::texture::Texture;
use crate::types::Transform;
use crate::ui::view::PaintCtx;

pub(super) struct BoardPainter<'a, 'f> {
    inner: PlayPainter<'a, 'f>,
    scale: Fixed,
    visible: Option<Rect>,
}

impl<'a, 'f> BoardPainter<'a, 'f> {
    pub fn new(paint: &'a mut PaintCtx<'f>, mut transform: Transform) -> Self {
        let mut scale = Fixed::ONE;
        let mut visible = None;
        if transform.m00 > Fixed::ZERO
            && transform.m00 == transform.m11
            && transform.m01 == Fixed::ZERO
            && transform.m10 == Fixed::ZERO
        {
            scale = transform.m00;
            transform.m00 = Fixed::ONE;
            transform.m11 = Fixed::ONE;
            // Reject work outside this dirty strip before preparing blits.
            // Allow a pixel for rounding. Quads keep the full draw list.
            if paint.quad().is_none() {
                let clip = paint.clip();
                visible = Some(Rect::new(
                    (clip.x - transform.tx - Fixed::ONE) / scale,
                    (clip.y - transform.ty - Fixed::ONE) / scale,
                    (clip.w + Fixed::from_int(2)) / scale,
                    (clip.h + Fixed::from_int(2)) / scale,
                ));
            }
        }
        Self {
            inner: PlayPainter::new(paint, transform),
            scale,
            visible,
        }
    }

    pub fn visible_rows(&self) -> Option<(Fixed, Fixed)> {
        self.visible.map(|clip| (clip.y, clip.y + clip.h))
    }

    fn intersects(&self, rect: Rect) -> bool {
        self.visible.is_none_or(|clip| {
            rect.x + rect.w >= clip.x
                && rect.y + rect.h >= clip.y
                && rect.x <= clip.x + clip.w
                && rect.y <= clip.y + clip.h
        })
    }

    fn rect(&self, r: Rect) -> Rect {
        let s = self.scale;
        Rect::new(r.x * s, r.y * s, r.w * s, r.h * s)
    }

    pub fn fill(&mut self, r: Rect, color: Color, radius: Fixed) {
        if self.intersects(r) {
            self.inner.fill(self.rect(r), color, radius * self.scale);
        }
    }

    pub fn border(&mut self, r: Rect, color: Color, width: Fixed, radius: Fixed) {
        self.inner
            .border(self.rect(r), color, width * self.scale, radius * self.scale);
    }

    pub fn circle(&mut self, at: Point, radius: Fixed, color: Color) {
        if !self.intersects(Rect::new(
            at.x - radius,
            at.y - radius,
            radius * 2,
            radius * 2,
        )) {
            return;
        }
        let center = Point {
            x: at.x * self.scale,
            y: at.y * self.scale,
        };
        self.inner.circle(center, radius * self.scale, color);
    }

    // Keep the identifying glyph at whole-pixel scale on the compact field.
    pub fn label(&mut self, texture: &Texture<'_>, at: Point) {
        let x = (at.x * self.scale).round() - Fixed::from_int(3);
        let y = (at.y * self.scale).round() - Fixed::from_int(4);
        self.inner
            .sprite(texture, Rect::new(0, 0, 7, 9), Rect::new(x, y, 7, 9), 255);
    }

    pub fn sprite(&mut self, texture: &Texture<'_>, src: Rect, area: Rect) {
        self.overlay(texture, src, area, 255);
    }

    pub fn overlay(&mut self, texture: &Texture<'_>, src: Rect, area: Rect, opacity: u8) {
        if opacity > 0 && self.intersects(area) {
            self.inner.sprite(texture, src, self.rect(area), opacity);
        }
    }

    pub fn pixels(&self, size: Fixed) -> i32 {
        (size * self.scale).round().to_int()
    }
}
