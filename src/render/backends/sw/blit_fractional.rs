use super::rect_fill::{pixel_axis_coverage, rounded_rect_coverage};
use crate::render::command::CompositeMode;
use crate::render::sampling::SampleAxis;
use crate::render::texture::{ColorFormat, TexturePixels, TexturePixelsMut};
use crate::types::{Color, Fixed, Rect};

#[allow(clippy::too_many_arguments)]
pub(super) fn blit_fractional(
    target: &mut TexturePixelsMut<'_>,
    source: &TexturePixels<'_>,
    source_rect: (i32, i32, i32, i32),
    area: Rect,
    clip: Rect,
    opacity: u8,
    radius: Fixed,
    composite: CompositeMode,
    mask: Option<&[u8]>,
) {
    let (source_x, source_y, width, height) = source_rect;
    let simple = radius == Fixed::ZERO && composite == CompositeMode::SourceOver && mask.is_none();
    let translated = simple
        && opacity == 255
        && area.w == Fixed::from_int(width)
        && area.h == Fixed::from_int(height);
    if simple
        && !translated
        && super::blit_rgba::try_fractional(target, source, source_rect, area, clip, opacity)
    {
        return;
    }
    let Some(draw) = area
        .intersect(&clip)
        .and_then(|draw| draw.intersect(&Rect::new(0, 0, target.width(), target.height())))
    else {
        return;
    };
    let (x0, y0, x1, y1) = draw.pixel_bounds();
    if translated
        && source_x >= 0
        && source_y >= 0
        && source_x <= i32::from(source.width()) - width
        && source_y <= i32::from(source.height()) - height
    {
        blit_translated(target, source, source_rect, area, (x0, y0, x1, y1));
        return;
    }
    let x_axis = SampleAxis::new(x0, area.x, area.w, width);
    let mut y_axis = SampleAxis::new(y0, area.y, area.h, height);
    let radius = radius.max(Fixed::ZERO).min(area.w / 2).min(area.h / 2);
    let right = area.x + area.w;
    let bottom = area.y + area.h;
    for y in y0..y1 {
        let sy = source_y + y_axis.next(height);
        let coverage_y = pixel_axis_coverage(area.y, bottom, y);
        let mut axis = x_axis;
        for x in x0..x1 {
            let sx = source_x + axis.next(width);
            let mut coverage = pixel_axis_coverage(area.x, right, x) * coverage_y;
            if radius != Fixed::ZERO {
                coverage = coverage
                    * rounded_rect_coverage(
                        Fixed::from_int(x) - area.x,
                        Fixed::from_int(y) - area.y,
                        area.w,
                        area.h,
                        radius,
                    );
            }
            let color = source.get_pixel(sx, sy);
            let alpha = ((u16::from(color.a) * u16::from(opacity) + 127) / 255) as u8;
            let mut alpha = (Fixed::from_int(i32::from(alpha)) * coverage).to_int() as u8;
            if let Some(mask) = mask {
                alpha = ((u16::from(alpha)
                    * u16::from(mask[y as usize * target.width() as usize + x as usize])
                    + 127)
                    / 255) as u8;
            }
            if alpha != 0 {
                target.composite_pixel_int(x, y, &color, alpha, composite);
            }
        }
    }
}

/// At unit scale the nearest sample is an integer translation. Only the
/// outermost rows and columns can require coverage and source clamping.
fn blit_translated(
    target: &mut TexturePixelsMut<'_>,
    source: &TexturePixels<'_>,
    source_rect: (i32, i32, i32, i32),
    area: Rect,
    bounds: (i32, i32, i32, i32),
) {
    let (source_x, source_y, width, height) = source_rect;
    let (x0, y0, x1, y1) = bounds;
    let dx = (area.x - Fixed::HALF).ceil().to_int();
    let dy = (area.y - Fixed::HALF).ceil().to_int();
    let end_x = area.x + area.w;
    let end_y = area.y + area.h;
    let left = area.x.ceil().to_int().clamp(x0, x1);
    let top = area.y.ceil().to_int().clamp(y0, y1);
    let right = end_x.floor().to_int().clamp(x0, x1);
    let bottom = end_y.floor().to_int().clamp(y0, y1);
    if left < right && top < bottom {
        super::blit_fast::blit_1to1_fast(
            target,
            source,
            source_x,
            source_y,
            width as u16,
            height as u16,
            dx,
            dy,
            left,
            top,
            right,
            bottom,
        );
    }
    let format = target.format();
    let stride = target.stride();
    let bpp = format.bytes_per_pixel();
    let mode = target.alpha_mode();
    let pixels = target.bytes_mut();
    let rgba = source.direct_format() == Some(ColorFormat::RGBA8888);
    for y in y0..y1 {
        let sy = source_y + (y - dy).clamp(0, height - 1);
        let coverage_y = pixel_axis_coverage(area.y, end_y, y);
        let (first_end, last_start) = if y >= top && y < bottom {
            (left, right)
        } else {
            (x1, x1)
        };
        for x in (x0..first_end).chain(last_start..x1) {
            let sx = source_x + (x - dx).clamp(0, width - 1);
            let color = if rgba {
                let i = sy as usize * source.stride() + sx as usize * 4;
                let p = &source.bytes()[i..i + 4];
                Color::rgba(p[0], p[1], p[2], p[3])
            } else {
                source.get_pixel(sx, sy)
            };
            if color.a == 0 {
                continue;
            }
            let coverage = pixel_axis_coverage(area.x, end_x, x) * coverage_y;
            let alpha = (Fixed::from_int(i32::from(color.a)) * coverage).to_int() as u8;
            format.blend_pixel(
                pixels,
                y as usize * stride + x as usize * bpp,
                &color,
                alpha,
                mode,
            );
        }
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/render/backends/sw/blit_fractional.rs"]
mod tests;
