//! A scene and its movable parts are separate indexed images. Each game
//! mounts its own sheets, so a standalone build links only its own pixels.
use super::paint::PlayPainter;
use crate::prelude::*;
use crate::render::NineSlice;
use crate::render::texture::Texture;
use crate::ui::theme::WidgetState;
use crate::ui::view::PaintCtx;

use crate::types::Transform;

pub(crate) const CLEAR: Color = Color::rgba(0, 0, 0, 0);

/// Snap the *inner* cuts in physical pixels. Rounding just the outer
/// rectangle leaves hairlines between adjacent pieces at fractional DPI.
pub(crate) fn snap_cuts(mut area: Rect, transform: Transform, dpi: Fixed, cuts: NineSlice) -> Rect {
    if !transform.m01.is_zero() || !transform.m10.is_zero() || dpi <= Fixed::ZERO {
        return area;
    }
    let adjust = |start: &mut Fixed,
                  size: &mut Fixed,
                  scale: Fixed,
                  shift: Fixed,
                  before: Fixed,
                  after: Fixed| {
        let factor = dpi * scale;
        if factor <= Fixed::ZERO || *size <= before + after {
            return;
        }
        // The button invalidates its own bounds. If rounding a seam to
        // the nearest pixel would add a row or column outside those
        // bounds, use the adjacent integer seam on the inside instead.
        let delta = |cut: Fixed, edge: Fixed, leading: bool| {
            let pixel = (cut * scale + shift) * dpi;
            let mut movement = pixel.round() - pixel;
            if movement.is_zero() {
                return Fixed::ZERO;
            }
            let outer = (edge * scale + shift) * dpi;
            if leading && outer + movement < outer.floor() {
                movement += Fixed::ONE;
            } else if !leading && outer + movement > outer.ceil() {
                movement -= Fixed::ONE;
            }
            movement / factor
        };
        let end = *start + *size;
        let head = delta(*start + before, *start, true);
        let tail = delta(end - after, end, false);
        *start += head;
        *size += tail - head;
    };
    adjust(
        &mut area.x,
        &mut area.w,
        transform.m00,
        transform.tx,
        cuts.left,
        cuts.right,
    );
    adjust(
        &mut area.y,
        &mut area.h,
        transform.m11,
        transform.ty,
        cuts.top,
        cuts.bottom,
    );
    area
}

pub(crate) fn centered(at: Point, w: i32, h: i32) -> Rect {
    Rect::new(
        at.x - Fixed::from_ratio(w, 2),
        at.y - Fixed::from_ratio(h, 2),
        w,
        h,
    )
}

pub(crate) fn inset(area: Rect, by: i32) -> Rect {
    let by = Fixed::from_int(by);
    Rect::new(area.x + by, area.y + by, area.w - by * 2, area.h - by * 2)
}

/// A flat MIRX texture borrows both the index plane and the palette.
pub(crate) struct Backdrop(Texture<'static>);

impl Backdrop {
    pub(crate) fn open(file: &'static [u8]) -> Self {
        Self(Texture::from_mirx(file).expect("bundled play background"))
    }

    pub(crate) fn region(&self, painter: &mut PlayPainter<'_, '_>, src: Rect, dst: Rect) {
        painter.sprite(&self.0, src, dst, 255);
    }

    pub(crate) fn draw(&self, painter: &mut PlayPainter<'_, '_>, area: Rect) {
        let source = Rect::new(0, 0, i32::from(self.0.width), i32::from(self.0.height));
        self.region(painter, source, area);
    }
}

/// The modal frame is separate from the board and shared by all the
/// pages in one game. Only the centre and the straight edges stretch.
pub(crate) struct PanelArt(Texture<'static>);

impl PanelArt {
    pub(crate) fn open(file: &'static [u8]) -> Self {
        Self(Texture::from_mirx(file).expect("bundled play panel"))
    }

    pub(crate) fn draw_at(&self, paint: &mut PaintCtx<'_>, area: Rect, transform: Transform) {
        let cuts = NineSlice::hv_px(56, 44);
        let area = snap_cuts(area, transform, paint.output_scale(), cuts);
        paint.blit_nine_slice_with(
            &self.0,
            area,
            cuts,
            crate::ui::view::BlitOptions::new().with_transform(transform),
        );
    }

    pub(crate) fn draw(&self, paint: &mut PaintCtx<'_>, area: Rect) {
        self.draw_at(paint, area, paint.transform());
    }
}

#[component]
pub(crate) struct PanelPage;

#[view(component = PanelPage, name = "PlayPanelPage", priority = 60)]
pub(crate) fn panel_render(art: res!(PanelArt), paint: paint!()) {
    art.draw(paint, paint.rect());
}

/// Sprites are laid out in equal cells, in reading order.
pub(crate) struct Tiles {
    image: Texture<'static>,
    side: i32,
    columns: i32,
}

impl Tiles {
    pub(crate) fn open(file: &'static [u8], side: i32) -> Self {
        let image = Texture::from_mirx(file).expect("bundled play sprites");
        let columns = i32::from(image.width) / side;
        Self {
            image,
            side,
            columns,
        }
    }

    fn source(&self, slot: u8) -> Rect {
        let i = i32::from(slot);
        let x = i % self.columns * self.side;
        let y = i / self.columns * self.side;
        debug_assert!(y + self.side <= i32::from(self.image.height));
        // A scaled edge can land exactly on the next texel in a browser.
        // Center both endpoints inside this tile. Integer pixel bounds (and
        // therefore software blits and nine-slice cuts) stay unchanged.
        Rect::new(x, y, self.side, self.side).inset_uniform(Fixed::HALF)
    }

    pub(crate) fn draw(&self, p: &mut PlayPainter<'_, '_>, slot: u8, area: Rect) {
        self.overlay(p, slot, area, 255);
    }

    pub(crate) fn overlay(&self, p: &mut PlayPainter<'_, '_>, slot: u8, area: Rect, opacity: u8) {
        if opacity != 0 && p.visible(area) {
            p.sprite(&self.image, self.source(slot), area, opacity);
        }
    }

    /// Keep the texel scale fixed across a horizontal cut. Cropping the
    /// source twice would round differently on the two sides of the cut.
    pub(crate) fn split(
        &self,
        p: &mut PlayPainter<'_, '_>,
        slot: u8,
        area: Rect,
        line: Fixed,
        opacity: [u8; 2],
    ) {
        use crate::render::command::{CompositeMode, DrawCommand};
        if line >= area.y + area.h || line <= area.y || opacity[0] == opacity[1] {
            self.overlay(p, slot, area, opacity[usize::from(line <= area.y)]);
            return;
        }
        if !p.visible(area) {
            return;
        }
        let (paint, transform) = p.surface();
        let regions = [
            Rect::new(area.x, area.y, area.w, line - area.y),
            Rect::new(area.x, line, area.w, area.y + area.h - line),
        ];
        for (rect, opa) in regions.into_iter().zip(opacity) {
            if opa == 0 {
                continue;
            }
            let clip = transform.apply_rect_bbox(rect);
            paint.draw_clipped(
                &DrawCommand::Blit {
                    pos: Point::new(area.x, area.y),
                    size: Point::new(area.w, area.h),
                    transform,
                    quad: None,
                    texture: &self.image,
                    src_rect: Some(self.source(slot)),
                    opa,
                    radius: Fixed::ZERO,
                    composite: CompositeMode::SourceOver,
                },
                clip,
            );
        }
    }

    /// Draw an indexed pose with a borrowed color ramp, sharing every sample.
    pub(crate) fn recolored(
        &self,
        p: &mut PlayPainter<'_, '_>,
        slot: u8,
        area: Rect,
        palette: crate::render::texture::IndexedPalette<'_>,
        opacity: u8,
    ) {
        if opacity != 0 && p.visible(area) {
            let image = self
                .image
                .repaletted(palette)
                .expect("play palette matches the sheet");
            p.sprite(&image, self.source(slot), area, opacity);
        }
    }

    // Nine-slice cuts round the half-texel guards in source() to integers.
    // Only a trailing edge on a pixel centre risks sampling the next tile.
    // Allow one 24.8 layout step at up to 4x scale for the inverse transform
    // in snap_cuts. Cropping every fractional edge erases thin borders.
    fn cap_source(&self, slot: u8, output: Rect) -> Rect {
        let on_center = |edge: Fixed| (edge.fract() - Fixed::HALF).abs() <= Fixed::from_bits(4);
        let mut source = self.source(slot);
        if on_center(output.x + output.w) {
            source.w -= Fixed::HALF;
        }
        if on_center(output.y + output.h) {
            source.h -= Fixed::HALF;
        }
        source
    }

    pub(crate) fn cap(&self, paint: &mut PaintCtx<'_>, slot: u8, area: Rect, opacity: u8) {
        self.cap_at(paint, slot, area, opacity, paint.transform());
    }

    /// Keep screw heads round on cases with different aspect ratios.
    pub(crate) fn case(&self, p: &mut PlayPainter<'_, '_>, slot: u8, area: Rect) {
        if p.visible(area) {
            let (paint, transform) = p.surface();
            self.cap_at(paint, slot, area, 255, transform);
        }
    }

    /// Show only a round insert from a tile, without its surrounding plate.
    pub(crate) fn lens(&self, p: &mut PlayPainter<'_, '_>, slot: u8, inset: i32, area: Rect) {
        if !p.visible(area) {
            return;
        }
        let src = self.source(slot).inset_uniform(Fixed::from_int(inset));
        let (paint, transform) = p.surface();
        paint.blit_with(
            &self.image,
            area,
            crate::ui::view::BlitOptions::new()
                .with_src_rect(src)
                .with_radius(area.w.min(area.h) / 2)
                .with_transform(transform),
        );
    }

    fn cap_at(
        &self,
        paint: &mut PaintCtx<'_>,
        slot: u8,
        area: Rect,
        opacity: u8,
        transform: Transform,
    ) {
        let cuts = NineSlice::px(self.side / 4);
        let viewport = paint.output_scale();
        let area = snap_cuts(area, transform, viewport, cuts);
        let output = Transform::scale(viewport, viewport).compose(&transform);
        paint.blit_nine_slice_with(
            &self.image,
            area,
            cuts,
            crate::ui::view::BlitOptions::new()
                .with_src_rect(self.cap_source(slot, output.apply_rect_bbox(area)))
                .with_transform(transform)
                .with_opa(opacity),
        );
    }

    pub(crate) fn key(&self, paint: &mut PaintCtx<'_>, slot: u8) {
        let mut area = paint.rect();
        let pressed = paint.state() == WidgetState::Pressed;
        if pressed {
            let travel = Fixed::from_int(2);
            area.y += travel;
            area.h -= travel;
        }
        self.cap(paint, slot, area, if pressed { 196 } else { 255 });
    }
}

/// Decorate an existing widget. Its label, keyboard focus, pressed state
/// and the full touch target stay with the widget.
#[component]
pub(crate) struct Keycap(pub(crate) u8);

#[view(component = Keycap, name = "PlayKeycap", priority = 61)]
pub(crate) fn cap_render(component: component!(), tiles: res!(Tiles), paint: paint!()) {
    tiles.key(paint, component.0);
}

/// Small, unscaled-margin glyph on a textured control.
#[component]
pub(crate) struct Emblem(pub(crate) u8, pub(crate) i32);

#[view(component=Emblem, name="PlayEmblem",priority=62)]
pub(crate) fn emblem_render(component: component!(), tiles: res!(Tiles), paint: paint!()) {
    let mut area = inset(paint.rect(), component.1);
    if paint.state() == WidgetState::Pressed {
        area.y += Fixed::from_int(2);
    }
    paint.blit_with(
        &tiles.image,
        area,
        crate::ui::view::BlitOptions::new()
            .with_src_rect(tiles.source(component.0))
            .with_transform(paint.transform()),
    );
}

#[cfg(test)]
#[path = "../../../tests/unit/gallery/play/art.rs"]
mod tests;
