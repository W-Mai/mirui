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
}

impl<'a, 'f> BoardPainter<'a, 'f> {
    pub fn new(paint: &'a mut PaintCtx<'f>, mut transform: Transform) -> Self {
        let mut scale = Fixed::ONE;
        if transform.m00 > Fixed::ZERO
            && transform.m00 == transform.m11
            && transform.m01 == Fixed::ZERO
            && transform.m10 == Fixed::ZERO
        {
            scale = transform.m00;
            transform.m00 = Fixed::ONE;
            transform.m11 = Fixed::ONE;
        }
        Self {
            inner: PlayPainter::new(paint, transform),
            scale,
        }
    }

    pub fn visible_rows(&self) -> Option<(Fixed, Fixed)> {
        let (a, b) = self.inner.visible_rows()?;
        Some((a / self.scale, b / self.scale))
    }

    fn rect(&self, r: Rect) -> Rect {
        let s = self.scale;
        Rect::new(r.x * s, r.y * s, r.w * s, r.h * s)
    }

    pub fn fill(&mut self, r: Rect, color: Color, radius: Fixed) {
        self.inner.fill(self.rect(r), color, radius * self.scale);
    }

    pub fn border(&mut self, r: Rect, color: Color, width: Fixed, radius: Fixed) {
        self.inner
            .border(self.rect(r), color, width * self.scale, radius * self.scale);
    }

    pub fn circle(&mut self, at: Point, radius: Fixed, color: Color) {
        let center = Point {
            x: at.x * self.scale,
            y: at.y * self.scale,
        };
        self.inner.circle(center, radius * self.scale, color);
    }

    pub fn blit(&mut self, texture: &Texture<'_>, area: Rect) {
        self.inner.blit(texture, self.rect(area));
    }
}
