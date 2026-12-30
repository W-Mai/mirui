use crate::render::RenderError;
use crate::render::texture::Texture;
use crate::types::PhysicalRect;

/// Same-position physical-pixel copy between two framebuffer slots.
pub(crate) fn blit_region(
    dst: &mut Texture,
    src: &Texture,
    area: PhysicalRect,
) -> Result<(), RenderError> {
    let src = src.read_pixels()?;
    if src.direct_format() != Some(dst.format())
        || src.width() != dst.width()
        || src.height() != dst.height()
    {
        return Err(RenderError::InvalidTexture);
    }
    if area.right() > src.width() || area.bottom() > src.height() {
        return Err(RenderError::InvalidGeometry);
    }
    let mut dst = dst.pixels_mut()?;
    let x0 = usize::from(area.x());
    let y0 = usize::from(area.y());
    let x1 = usize::from(area.right());
    let y1 = usize::from(area.bottom());
    let bpp = dst.format().bytes_per_pixel();
    let row = (x1 - x0) * bpp;
    let src_stride = src.stride();
    let dst_stride = dst.stride();
    let s = src.bytes();
    let d = dst.bytes_mut();
    for y in y0..y1 {
        let so = y * src_stride + x0 * bpp;
        let dofs = y * dst_stride + x0 * bpp;
        d[dofs..dofs + row].copy_from_slice(&s[so..so + row]);
    }
    Ok(())
}

/// In-place memmove of `[x0,x1) × [y0,y1)` by `(dx_phys, dy_phys)`.
/// Row order picked so source rows are never clobbered before read.
pub(crate) fn texture_scroll_in_place(
    tex: &mut Texture,
    area: PhysicalRect,
    dx_phys: i32,
    dy_phys: i32,
) -> Result<(), RenderError> {
    if dx_phys == 0 && dy_phys == 0 {
        return Ok(());
    }
    if area.right() > tex.width() || area.bottom() > tex.height() {
        return Err(RenderError::InvalidGeometry);
    }
    let sx0 = i32::from(area.x());
    let sy0 = i32::from(area.y());
    let sx1 = i32::from(area.right());
    let sy1 = i32::from(area.bottom());
    let mut pixels = tex.pixels_mut()?;
    let bpp = pixels.format().bytes_per_pixel();
    let tex_w = i32::from(pixels.width());
    let stride = pixels.stride();
    let buf = pixels.bytes_mut();

    // Contiguous full-width vertical shift: one `memmove` instead of per-row copies.
    if dx_phys == 0 && sx0 == 0 && sx1 == tex_w && stride == (sx1 as usize) * bpp {
        let h = sy1 - sy0;
        let abs_dy = dy_phys.abs();
        if abs_dy < h {
            let copy_rows = (h - abs_dy) as usize;
            let bytes = copy_rows * stride;
            let (src_y, dst_y) = if dy_phys > 0 {
                (sy0 as usize, (sy0 + dy_phys) as usize)
            } else {
                ((sy0 - dy_phys) as usize, sy0 as usize)
            };
            let src_off = src_y * stride;
            let dst_off = dst_y * stride;
            buf.copy_within(src_off..src_off + bytes, dst_off);
        }
        return Ok(());
    }

    let mut copy_row = |src_y: i32| {
        let dst_y = src_y + dy_phys;
        if dst_y < sy0 || dst_y >= sy1 {
            return;
        }
        if dx_phys == 0 {
            let src_off = src_y as usize * stride + sx0 as usize * bpp;
            let dst_off = dst_y as usize * stride + sx0 as usize * bpp;
            let row_bytes = (sx1 - sx0) as usize * bpp;
            buf.copy_within(src_off..src_off + row_bytes, dst_off);
            return;
        }
        let dst_x0 = (sx0 + dx_phys).max(sx0);
        let dst_x1 = (sx1 + dx_phys).min(sx1);
        if dst_x1 <= dst_x0 {
            return;
        }
        let src_x0 = dst_x0 - dx_phys;
        let copy_w = (dst_x1 - dst_x0) as usize * bpp;
        let src_off = src_y as usize * stride + src_x0 as usize * bpp;
        let dst_off = dst_y as usize * stride + dst_x0 as usize * bpp;
        buf.copy_within(src_off..src_off + copy_w, dst_off);
    };

    if dy_phys >= 0 {
        for src_y in (sy0..sy1).rev() {
            copy_row(src_y);
        }
    } else {
        for src_y in sy0..sy1 {
            copy_row(src_y);
        }
    }
    Ok(())
}

/// Non-overlapping scroll copy from a previous-frame framebuffer `src` into
/// `dst`, shifting `[area]` by `(dx_phys, dy_phys)`. Attempts the attached
/// hardware/SIMD [`PixelBlitter::copy_rect`] first and falls back to contiguous
/// or per-row `copy_from_slice`. Returns `Ok(true)` if the blitter performed
/// the transfer (requiring a subsequent `blitter.sync()`).
pub(crate) fn texture_scroll_from_prev<B: crate::render::backends::sw::PixelBlitter>(
    dst: &mut Texture,
    src: &Texture,
    area: PhysicalRect,
    dx_phys: i32,
    dy_phys: i32,
    blitter: &mut B,
) -> Result<bool, RenderError> {
    let src_px = src.read_pixels()?;
    if src_px.direct_format() != Some(dst.format())
        || src_px.width() != dst.width()
        || src_px.height() != dst.height()
    {
        return Err(RenderError::InvalidTexture);
    }
    if area.right() > src_px.width() || area.bottom() > src_px.height() {
        return Err(RenderError::InvalidGeometry);
    }
    let sx0 = i32::from(area.x());
    let sy0 = i32::from(area.y());
    let sx1 = i32::from(area.right());
    let sy1 = i32::from(area.bottom());
    let dst_x0 = (sx0 + dx_phys).max(sx0);
    let dst_x1 = (sx1 + dx_phys).min(sx1);
    let dst_y0 = (sy0 + dy_phys).max(sy0);
    let dst_y1 = (sy1 + dy_phys).min(sy1);
    if dst_x1 <= dst_x0 || dst_y1 <= dst_y0 {
        return Ok(false);
    }
    let src_x0 = dst_x0 - dx_phys;
    let src_y0 = dst_y0 - dy_phys;
    let copy_w = (dst_x1 - dst_x0) as u16;
    let copy_h = (dst_y1 - dst_y0) as u16;
    let mut dst_px = dst.pixels_mut()?;
    if !blitter.is_noop()
        && let Some(src_rect) = PhysicalRect::new(src_x0 as u16, src_y0 as u16, copy_w, copy_h)
        && blitter.copy_rect(
            &mut dst_px,
            (dst_x0 as u16, dst_y0 as u16),
            &src_px,
            src_rect,
        )
    {
        return Ok(true);
    }
    let bpp = dst_px.format().bytes_per_pixel();
    let tex_w = dst_px.width();
    let src_stride = src_px.stride();
    let dst_stride = dst_px.stride();
    let s = src_px.bytes();
    let d = dst_px.bytes_mut();
    let row_bytes = usize::from(copy_w) * bpp;
    if copy_w == tex_w
        && dst_x0 == 0
        && src_x0 == 0
        && src_stride == dst_stride
        && dst_stride == row_bytes
    {
        let total = usize::from(copy_h) * dst_stride;
        let src_off = src_y0 as usize * src_stride;
        let dst_off = dst_y0 as usize * dst_stride;
        d[dst_off..dst_off + total].copy_from_slice(&s[src_off..src_off + total]);
        return Ok(false);
    }
    let src_x_off = src_x0 as usize * bpp;
    let dst_x_off = dst_x0 as usize * bpp;
    for row in 0..usize::from(copy_h) {
        let so = (src_y0 as usize + row) * src_stride + src_x_off;
        let dofs = (dst_y0 as usize + row) * dst_stride + dst_x_off;
        d[dofs..dofs + row_bytes].copy_from_slice(&s[so..so + row_bytes]);
    }
    Ok(false)
}

#[cfg(test)]
#[path = "../../tests/unit/surface/mirror.rs"]
mod tests;
