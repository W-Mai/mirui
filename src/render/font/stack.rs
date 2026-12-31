//! Font selection shared by shaping, ink measurement and painting.

use super::{
    Font, FontFaceId, FontGlyphSource, FontManager, FontMetrics, FontStack, FontToken, FontTypeface,
};
use crate::core::cache::Handle;
use crate::types::{Fixed, Point, Rect};
use alloc::rc::Rc;

const MAX_RESOLVED_FONT_STACK: usize = if cfg!(feature = "std") { 64 } else { 8 };

/// Retain the registered faces and the layout size separately. Neither
/// shaping nor ink measurement needs an owned copy of the family name.
pub(crate) struct ResolvedFontStack {
    fonts: [Option<Handle<Font>>; MAX_RESOLVED_FONT_STACK],
    len: usize,
    ppem: u16,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FontStackCapacityError {
    pub(crate) required: usize,
    pub(crate) limit: usize,
}

impl ResolvedFontStack {
    pub(crate) fn resolve(
        manager: Option<&FontManager>,
        stack: &FontStack,
        font_size: Option<u16>,
        limit: usize,
    ) -> Result<Option<Self>, FontStackCapacityError> {
        let mut len = 1 + stack.fallbacks().len();
        let limit = limit.min(MAX_RESOLVED_FONT_STACK);
        if len > limit {
            return Err(FontStackCapacityError {
                required: len,
                limit,
            });
        }
        let Some(manager) = manager else {
            return Ok(None);
        };
        // A registered FALLBACK face closes the stack unless it already
        // names it or has no room left.
        let backing = (len < limit && stack.iter().all(|token| *token != FontToken::FALLBACK))
            .then(|| manager.resolve_registered(FontToken::FALLBACK.cache_key()))
            .flatten();
        let primary = manager.resolve(stack.primary().cache_key());
        let ppem = primary.ppem_for(font_size);
        let mut fonts = [const { None }; MAX_RESOLVED_FONT_STACK];
        fonts[0] = Some(primary);
        for (slot, token) in fonts[1..].iter_mut().zip(stack.fallbacks()) {
            *slot = Some(manager.resolve(token.cache_key()));
        }
        if let Some(backing) = backing {
            fonts[len] = Some(backing);
            len += 1;
        }
        Ok(Some(Self { fonts, len, ppem }))
    }

    fn from_cached(primary: Handle<Font>, backing: Option<Handle<Font>>, ppem: u16) -> Self {
        let mut fonts = [const { None }; MAX_RESOLVED_FONT_STACK];
        fonts[0] = Some(primary);
        let len = if let Some(backing) = backing {
            fonts[1] = Some(backing);
            2
        } else {
            1
        };
        Self { fonts, len, ppem }
    }

    fn primary(&self) -> &Font {
        self.fonts[0].as_deref().expect("font stack has a primary")
    }

    pub(crate) fn metrics(&self) -> FontMetrics {
        self.primary().metrics(self.ppem)
    }

    pub(crate) fn space_advance(&self) -> Fixed {
        let primary = self.primary();
        primary
            .map_char(' ')
            .and_then(|glyph| primary.glyph_advance(glyph, self.ppem))
            .filter(|&adv| adv > Fixed::ZERO)
            .unwrap_or_else(|| {
                let half = self.metrics().line_height / Fixed::from_int(2);
                if half > Fixed::ZERO { half } else { Fixed::ONE }
            })
    }

    fn find(&self, id: FontFaceId) -> Option<(usize, &Font)> {
        self.fonts[..self.len]
            .iter()
            .enumerate()
            .find_map(|(index, entry)| {
                let font = entry.as_deref()?;
                (font.face_id() == id).then_some((index, font))
            })
    }

    pub(crate) fn for_paint(&self) -> PaintFonts<'_> {
        PaintFonts {
            stack: self,
            resized: None,
        }
    }

    /// Physical ink, relative to the text layout. Round outwards before
    /// translation so the measurement also covers fractional pen positions.
    pub(crate) fn raster_run_ink(
        &self,
        face: FontFaceId,
        baseline: Point,
        glyphs: &[textflow::shaping::PositionedGlyph],
        scale: Fixed,
    ) -> Option<Rect> {
        let (_, font) = self.find(face)?;
        let pos = font.line_origin_at(baseline, self.ppem);
        let pos = Point::new(pos.x * scale, pos.y * scale);
        let mut pixel_rect: Option<(i32, i32, i32, i32)> = None;
        font.for_each_positioned_raster(pos, glyphs, scale, self.ppem, |raster| {
            if let Some(bounds) = raster.pixel_bounds() {
                pixel_rect = Some(match pixel_rect {
                    Some(a) => (
                        a.0.min(bounds.0),
                        a.1.min(bounds.1),
                        a.2.max(bounds.2),
                        a.3.max(bounds.3),
                    ),
                    None => bounds,
                });
            }
        });
        let pixel_rect = pixel_rect.or_else(|| {
            let first = glyphs.first()?.origin;
            glyphs
                .iter()
                .filter_map(|glyph| {
                    let local = font
                        .glyph_ink_bounds(glyph.glyph_id(), self.ppem)
                        .filter(|r| r.w > Fixed::ZERO && r.h > Fixed::ZERO)?;
                    let dx = glyph
                        .origin
                        .x
                        .checked_sub(first.x)?
                        .checked_add(glyph.offset.x)?;
                    let dy = glyph
                        .origin
                        .y
                        .checked_sub(first.y)?
                        .checked_add(glyph.offset.y)?;
                    let x0 =
                        pos.x + crate::types::fixed::from_textflow(dx) * scale + local.x * scale;
                    let y0 =
                        pos.y + crate::types::fixed::from_textflow(dy) * scale + local.y * scale;
                    let x1 = x0 + local.w * scale;
                    let y1 = y0 + local.h * scale;
                    Some((
                        x0.floor().to_int(),
                        y0.floor().to_int(),
                        x1.ceil().to_int(),
                        y1.ceil().to_int(),
                    ))
                })
                .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
        })?;
        let (x, y, right, bottom) = pixel_rect;
        let span = |start: i32, end: i32| {
            let left = start.checked_mul(256)?;
            let right = end.checked_mul(256)?;
            Some((
                Fixed::from_bits(left),
                Fixed::from_bits(right.checked_sub(left)?),
            ))
        };
        let (x, w) = span(x, right)?;
        let (y, h) = span(y, bottom)?;
        Some(Rect { x, y, w, h })
    }

    pub(crate) fn layout_fingerprint(
        &self,
        language: Option<&str>,
        shaping: crate::ui::widgets::ShapingPolicy,
    ) -> u64 {
        let mut fingerprint = 0xcbf2_9ce4_8422_2325_u64;
        let mut write = |bytes: &[u8]| {
            for byte in bytes {
                fingerprint ^= u64::from(*byte);
                fingerprint = fingerprint.wrapping_mul(0x100_0000_01b3);
            }
        };
        write(&self.ppem.to_le_bytes());
        write(&[match shaping {
            crate::ui::widgets::ShapingPolicy::Auto => 0,
            crate::ui::widgets::ShapingPolicy::Simple => 1,
            crate::ui::widgets::ShapingPolicy::Required => 2,
        }]);
        if let Some(language) = language {
            write(language.as_bytes());
        }
        for font in self.fonts[..self.len].iter().filter_map(Option::as_ref) {
            write(&font.face_id().value().to_le_bytes());
            write(&font.revision().to_le_bytes());
            let storage = font.storage_identity() as u64;
            write(&storage.to_le_bytes());
        }
        fingerprint
    }

    pub(crate) const fn len(&self) -> usize {
        self.len
    }

    pub(crate) fn with_glyph_sources<R>(
        &self,
        shaping: crate::ui::widgets::ShapingPolicy,
        f: impl FnOnce(&[&dyn textflow::shaping::GlyphSource]) -> R,
    ) -> R {
        if self.len == 1 {
            let source = FontGlyphSource::new(self.primary(), self.ppem, shaping);
            let glyph_source: &dyn textflow::shaping::GlyphSource = &source;
            return f(core::slice::from_ref(&glyph_source));
        }
        self.with_glyph_sources_multi(shaping, f)
    }

    #[cold]
    #[inline(never)]
    fn with_glyph_sources_multi<R>(
        &self,
        shaping: crate::ui::widgets::ShapingPolicy,
        f: impl FnOnce(&[&dyn textflow::shaping::GlyphSource]) -> R,
    ) -> R {
        let primary = self.primary();
        let sources: [FontGlyphSource<'_>; MAX_RESOLVED_FONT_STACK] =
            core::array::from_fn(|index| {
                let font = self.fonts[index].as_deref().unwrap_or(primary);
                FontGlyphSource::new(font, self.ppem, shaping)
            });
        let glyph_sources: [&dyn textflow::shaping::GlyphSource; MAX_RESOLVED_FONT_STACK] =
            core::array::from_fn(|index| &sources[index] as &dyn textflow::shaping::GlyphSource);
        f(&glyph_sources[..self.len])
    }

    pub(crate) fn with_typefaces<'a, R>(
        &'a self,
        language: Option<&'a str>,
        shaping: crate::ui::widgets::ShapingPolicy,
        f: impl FnOnce(&[&dyn textflow::shaping::Typeface]) -> R,
    ) -> R {
        if self.len == 1 {
            let face = FontTypeface::new(self.primary(), self.ppem)
                .with_language(language)
                .with_shaping(shaping);
            let typeface: &dyn textflow::shaping::Typeface = &face;
            return f(core::slice::from_ref(&typeface));
        }
        self.with_typefaces_multi(language, shaping, f)
    }

    #[cold]
    #[inline(never)]
    fn with_typefaces_multi<'a, R>(
        &'a self,
        language: Option<&'a str>,
        shaping: crate::ui::widgets::ShapingPolicy,
        f: impl FnOnce(&[&dyn textflow::shaping::Typeface]) -> R,
    ) -> R {
        let primary = self.primary();
        let faces: [FontTypeface<'_>; MAX_RESOLVED_FONT_STACK] = core::array::from_fn(|index| {
            let font = self.fonts[index].as_deref().unwrap_or(primary);
            FontTypeface::new(font, self.ppem)
                .with_language(language)
                .with_shaping(shaping)
        });
        let typefaces: [&dyn textflow::shaping::Typeface; MAX_RESOLVED_FONT_STACK] =
            core::array::from_fn(|index| &faces[index] as &dyn textflow::shaping::Typeface);
        f(&typefaces[..self.len])
    }
}

const RESOLVED_FONT_CACHE_SLOTS: usize = 4;

struct CachedFontStackEntry {
    revision_cell: Rc<core::cell::Cell<u64>>,
    revision: u64,
    primary_token: FontToken,
    font_size: Option<u16>,
    allow_backing: bool,
    primary: Handle<Font>,
    backing: Option<Handle<Font>>,
    ppem: u16,
}

/// Fixed-size inline cache for single-token font stacks keyed by manager
/// revision, avoiding repeated `FontManager` lookups across measure, layout,
/// measurement and paint passes of the same frame.
pub(crate) struct ResolvedFontStackCache {
    slots: [Option<CachedFontStackEntry>; RESOLVED_FONT_CACHE_SLOTS],
    next_slot: usize,
}

impl Default for ResolvedFontStackCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ResolvedFontStackCache {
    pub(crate) const fn new() -> Self {
        Self {
            slots: [const { None }; RESOLVED_FONT_CACHE_SLOTS],
            next_slot: 0,
        }
    }

    pub(crate) fn clear(&mut self) {
        for slot in &mut self.slots {
            *slot = None;
        }
        self.next_slot = 0;
    }

    pub(crate) fn resolve(
        &mut self,
        manager: Option<&FontManager>,
        stack: &FontStack,
        font_size: Option<u16>,
        limit: usize,
    ) -> Result<Option<ResolvedFontStack>, FontStackCapacityError> {
        let required = 1 + stack.fallbacks().len();
        let clamped_limit = limit.min(MAX_RESOLVED_FONT_STACK);
        if required > clamped_limit {
            return Err(FontStackCapacityError {
                required,
                limit: clamped_limit,
            });
        }
        let Some(manager) = manager else {
            return Ok(None);
        };
        if !stack.fallbacks().is_empty()
            || matches!(
                stack.primary(),
                FontToken::Custom(alloc::borrow::Cow::Owned(_))
            )
        {
            return ResolvedFontStack::resolve(Some(manager), stack, font_size, limit);
        }

        let allow_backing = clamped_limit > 1;
        let (rev_ptr, revision) = manager.revision_snapshot();
        let mut has_stale = false;
        for entry in self.slots.iter().flatten() {
            if Rc::as_ptr(&entry.revision_cell) != rev_ptr || entry.revision != revision {
                has_stale = true;
                continue;
            }
            if entry.font_size == font_size
                && entry.allow_backing == allow_backing
                && entry.primary_token == *stack.primary()
            {
                return Ok(Some(ResolvedFontStack::from_cached(
                    entry.primary.clone(),
                    entry.backing.clone(),
                    entry.ppem,
                )));
            }
        }
        if has_stale {
            self.clear();
        }

        let resolved = ResolvedFontStack::resolve(Some(manager), stack, font_size, limit)?;
        if let Some(ref resolved) = resolved
            && let Some(primary) = resolved.fonts[0].as_ref()
        {
            let backing = if resolved.len > 1 {
                resolved.fonts[1].clone()
            } else {
                None
            };
            // Re-read revision in case resolving populated a static/factory entry.
            let (_, post_revision) = manager.revision_snapshot();
            if post_revision != revision {
                self.clear();
            }
            self.slots[self.next_slot] = Some(CachedFontStackEntry {
                revision_cell: manager.revision_cell(),
                revision: post_revision,
                primary_token: stack.primary().clone(),
                font_size,
                allow_backing,
                primary: primary.clone(),
                backing,
                ppem: resolved.ppem,
            });
            self.next_slot = (self.next_slot + 1) % RESOLVED_FONT_CACHE_SLOTS;
        }
        Ok(resolved)
    }
}

/// Draw commands borrow a font at the requested size. Only materialize an
/// override when a drawn face differs from the layout size, reusing it across
/// consecutive runs of the same face.
pub(crate) struct PaintFonts<'a> {
    stack: &'a ResolvedFontStack,
    resized: Option<(usize, Font)>,
}

impl PaintFonts<'_> {
    pub(crate) fn font(&mut self, id: FontFaceId) -> Option<&Font> {
        let (index, face) = self.stack.find(id)?;
        if face.size == self.stack.ppem {
            return Some(face);
        }
        if !matches!(self.resized, Some((cached, _)) if cached == index) {
            self.resized = Some((
                index,
                Font {
                    size: self.stack.ppem,
                    ..face.clone()
                },
            ));
        }
        self.resized.as_ref().map(|(_, font)| font)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/render/font/stack.rs"]
mod tests;
