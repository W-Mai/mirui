//! Borrowed MIRX FONT access for the renderer-neutral textflow pipeline.

use textflow::shaping::{
    FlowPoint, FontAccessError, FontId, FontMetrics, GlyphId, GlyphSource, ShapeError,
    ShapeRequest, ShapedGlyph, SimpleTypeface, Typeface,
};
#[cfg(feature = "complex-scripts")]
use textflow::shaping::{ScriptProvider, ScriptTypeface};
#[cfg(feature = "complex-scripts")]
use textflow::unicode::Script;

#[derive(Clone, Copy, Debug)]
/// Borrowed MIRX face data exposed through textflow's scalar font contract.
pub struct MirxGlyphSource<'a> {
    id: FontId,
    face: ::mirx::font::FontView<'a>,
}

impl<'a> MirxGlyphSource<'a> {
    /// Binds a stable application font identity to a validated MIRX FONT view.
    pub const fn new(id: FontId, face: ::mirx::font::FontView<'a>) -> Self {
        Self { id, face }
    }

    /// Returns the stable font identity used by shaped runs and caches.
    pub const fn id(self) -> FontId {
        self.id
    }

    /// Returns the underlying validated MIRX FONT view.
    pub const fn view(self) -> ::mirx::font::FontView<'a> {
        self.face
    }

    /// Creates a borrowed typeface whose output coordinates use Q24.8 pixels at `ppem`.
    pub const fn typeface(&self, ppem: u16) -> MirxTypeface<'_, 'a> {
        MirxTypeface { source: self, ppem }
    }

    #[cfg(feature = "complex-scripts")]
    const fn shaping_data(self) -> Option<::mirx::font::ShapingData<'a>> {
        self.face.shaping_data()
    }
}

#[derive(Clone, Copy, Debug)]
/// A borrowed textflow typeface backed by one MIRX glyph source.
pub struct MirxTypeface<'source, 'font> {
    source: &'source MirxGlyphSource<'font>,
    ppem: u16,
}

impl MirxTypeface<'_, '_> {
    /// Returns the glyph source backing this typeface.
    pub const fn source(&self) -> &MirxGlyphSource<'_> {
        self.source
    }

    /// Returns the pixel size used to normalize face-unit metrics and positions.
    pub const fn ppem(&self) -> u16 {
        self.ppem
    }

    fn scale(&self, value: i32) -> Result<i32, FontAccessError> {
        crate::types::fixed::checked_scale_q24_8(
            value,
            self.ppem,
            self.source.face.face().units_per_em(),
        )
        .ok_or(FontAccessError::Malformed)
    }

    fn scale_shaped_glyphs(
        &self,
        count: usize,
        output: &mut [ShapedGlyph],
    ) -> Result<usize, ShapeError> {
        let upem = self.source.face.face().units_per_em();
        if upem == 0 {
            return if count == 0 {
                Ok(0)
            } else {
                Err(FontAccessError::Malformed.into())
            };
        }
        if self.ppem == upem {
            return Ok(count);
        }
        let mut last_raw_x: Option<(i32, i32)> = None;
        for glyph in &mut output[..count] {
            let raw_x = glyph.advance.x;
            glyph.advance.x = if raw_x == 0 {
                0
            } else if let Some((cached_raw, cached_scaled)) = last_raw_x
                && cached_raw == raw_x
            {
                cached_scaled
            } else {
                let scaled = self.scale(raw_x)?;
                last_raw_x = Some((raw_x, scaled));
                scaled
            };
            if glyph.advance.y != 0 {
                glyph.advance.y = self.scale(glyph.advance.y)?;
            }
            if glyph.offset.x != 0 {
                glyph.offset.x = self.scale(glyph.offset.x)?;
            }
            if glyph.offset.y != 0 {
                glyph.offset.y = self.scale(glyph.offset.y)?;
            }
        }
        Ok(count)
    }

    #[cfg(feature = "complex-scripts")]
    pub(crate) fn shape_complex_into(
        &self,
        request: &ShapeRequest<'_>,
        output: &mut [ShapedGlyph],
    ) -> Option<Result<usize, ShapeError>> {
        let shaping = self.source.shaping_data()?;
        let result = match request.script {
            Script::Arabic | Script::Devanagari | Script::Thai => {
                shape_complex_script(self.source, shaping, request, output)
            }
            _ => crate::text::opentype::shape(self.source, shaping, request, output),
        };
        Some(result.and_then(|count| self.scale_shaped_glyphs(count, output)))
    }
}

impl Typeface for MirxTypeface<'_, '_> {
    fn id(&self) -> FontId {
        self.source.id
    }

    fn metrics(&self) -> Result<FontMetrics, FontAccessError> {
        let metrics = self.source.metrics()?;
        Ok(FontMetrics {
            units_per_em: metrics.units_per_em,
            ascender: self.scale(metrics.ascender)?,
            descender: self.scale(metrics.descender)?,
            line_gap: self.scale(metrics.line_gap)?,
        })
    }

    fn covers(&self, grapheme: &str) -> Result<bool, FontAccessError> {
        if grapheme.is_empty() {
            return Ok(false);
        }
        for character in grapheme.chars() {
            if self.source.glyph_for(character)?.is_none() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn supports_complex_shaping(&self) -> bool {
        #[cfg(feature = "complex-scripts")]
        {
            self.source.shaping_data().is_some()
        }
        #[cfg(not(feature = "complex-scripts"))]
        {
            false
        }
    }

    fn has_kerning(&self) -> bool {
        if self.supports_complex_shaping() {
            true
        } else {
            self.source.has_kerning()
        }
    }

    fn shape_into(
        &self,
        request: &ShapeRequest<'_>,
        output: &mut [ShapedGlyph],
    ) -> Result<usize, ShapeError> {
        #[cfg(feature = "complex-scripts")]
        if let Some(result) = self.shape_complex_into(request, output) {
            return result;
        }
        let count = SimpleTypeface::new(self.source).shape_into(request, output)?;
        self.scale_shaped_glyphs(count, output)
    }
}

impl GlyphSource for MirxGlyphSource<'_> {
    fn id(&self) -> FontId {
        self.id
    }

    fn metrics(&self) -> Result<FontMetrics, FontAccessError> {
        let face = self.face.face();
        Ok(FontMetrics {
            units_per_em: face.units_per_em(),
            ascender: fixed_raw(face.ascender()),
            descender: fixed_raw(face.descender()),
            line_gap: fixed_raw(face.line_gap()),
        })
    }

    fn glyph_for(&self, character: char) -> Result<Option<GlyphId>, FontAccessError> {
        Ok(self
            .face
            .map_char(character)
            .map(|glyph| GlyphId::new(glyph.get())))
    }

    fn glyph_advance(&self, glyph: GlyphId) -> Result<FlowPoint, FontAccessError> {
        let glyph = ::mirx::font::GlyphId::new(glyph.value());
        let x = match self.face.advance(glyph) {
            Some(value) => fixed_raw(value),
            None => {
                let shaping = self.face.shaping_data().ok_or(FontAccessError::Malformed)?;
                i32::from(horizontal_advance(shaping, glyph.get())?) << 8
            }
        };
        Ok(FlowPoint { x, y: 0 })
    }

    fn notdef_glyph(&self) -> Result<Option<GlyphId>, FontAccessError> {
        Ok(Some(GlyphId::new(self.face.face().default_glyph().get())))
    }

    fn has_kerning(&self) -> bool {
        self.face
            .shaping_data()
            .is_some_and(|shaping| shaping.table(*b"kern").is_some())
    }

    fn kerning(&self, left: GlyphId, right: GlyphId) -> Result<i32, FontAccessError> {
        let Some(shaping) = self.face.shaping_data() else {
            return Ok(0);
        };
        legacy_kerning(shaping, left.value(), right.value()).map(|value| i32::from(value) << 8)
    }
}

#[cfg(feature = "complex-scripts")]
#[cold]
#[inline(never)]
fn shape_complex_script(
    source: &MirxGlyphSource<'_>,
    shaping: ::mirx::font::ShapingData<'_>,
    request: &ShapeRequest<'_>,
    output: &mut [ShapedGlyph],
) -> Result<usize, ShapeError> {
    let shaping = crate::text::opentype::OpenTypeShaping::new(shaping);
    let scripts: [&dyn ScriptProvider; 3] = [
        &textflow::scripts::ARABIC,
        &textflow::scripts::DEVANAGARI,
        &textflow::scripts::THAI,
    ];
    ScriptTypeface::new(source, &shaping)
        .with_scripts(&scripts)
        .shape_into(request, output)
}

#[inline]
const fn fixed_raw(value: ::mirx::types::Fixed) -> i32 {
    let (whole, fractional) = value.to_parts();
    (whole << 8) | (fractional as i32)
}

fn horizontal_advance(
    shaping: ::mirx::font::ShapingData<'_>,
    glyph: u16,
) -> Result<u16, FontAccessError> {
    let hhea = shaping.table(*b"hhea").ok_or(FontAccessError::Malformed)?;
    let hmtx = shaping.table(*b"hmtx").ok_or(FontAccessError::Malformed)?;
    let maxp = shaping.table(*b"maxp").ok_or(FontAccessError::Malformed)?;
    horizontal_advance_tables(hhea, hmtx, maxp, glyph)
}

fn horizontal_advance_tables(
    hhea: &[u8],
    hmtx: &[u8],
    maxp: &[u8],
    glyph: u16,
) -> Result<u16, FontAccessError> {
    let metric_count = read_u16(hhea, 34).ok_or(FontAccessError::Malformed)?;
    let glyph_count = read_u16(maxp, 4).ok_or(FontAccessError::Malformed)?;
    if metric_count == 0 || metric_count > glyph_count || glyph >= glyph_count {
        return Err(FontAccessError::Malformed);
    }
    let required = usize::from(metric_count)
        .checked_mul(4)
        .and_then(|metrics| {
            usize::from(glyph_count - metric_count)
                .checked_mul(2)
                .and_then(|bearings| metrics.checked_add(bearings))
        })
        .ok_or(FontAccessError::Malformed)?;
    if hmtx.len() < required {
        return Err(FontAccessError::Malformed);
    }
    let metric = usize::from(glyph.min(metric_count - 1));
    read_u16(hmtx, metric * 4).ok_or(FontAccessError::Malformed)
}

fn legacy_kerning(
    shaping: ::mirx::font::ShapingData<'_>,
    left: u16,
    right: u16,
) -> Result<i16, FontAccessError> {
    let Some(table) = shaping.table(*b"kern") else {
        return Ok(0);
    };
    legacy_kerning_table(table, left, right)
}

fn legacy_kerning_table(table: &[u8], left: u16, right: u16) -> Result<i16, FontAccessError> {
    if read_u16(table, 0) != Some(0) {
        return Ok(0);
    }
    let count = read_u16(table, 2).ok_or(FontAccessError::Malformed)?;
    let key = u32::from(left) << 16 | u32::from(right);
    let mut offset = 4usize;
    let mut value = 0i32;
    for _ in 0..count {
        let length = usize::from(read_u16(table, offset + 2).ok_or(FontAccessError::Malformed)?);
        let coverage = read_u16(table, offset + 4).ok_or(FontAccessError::Malformed)?;
        if length < 6
            || offset
                .checked_add(length)
                .is_none_or(|end| end > table.len())
        {
            return Err(FontAccessError::Malformed);
        }
        let format = coverage >> 8;
        let horizontal = coverage & 1 != 0;
        let cross_stream = coverage & 4 != 0;
        if format == 0 && horizontal && !cross_stream {
            let delta = format_zero_pair(&table[offset + 6..offset + length], key)?;
            if coverage & 8 != 0 {
                value = i32::from(delta);
            } else {
                value = value
                    .checked_add(i32::from(delta))
                    .ok_or(FontAccessError::Malformed)?;
            }
        }
        offset += length;
    }
    i16::try_from(value).map_err(|_| FontAccessError::Malformed)
}

fn format_zero_pair(bytes: &[u8], key: u32) -> Result<i16, FontAccessError> {
    let count = usize::from(read_u16(bytes, 0).ok_or(FontAccessError::Malformed)?);
    let records = bytes.get(8..).ok_or(FontAccessError::Malformed)?;
    if count.checked_mul(6).is_none_or(|size| size > records.len()) {
        return Err(FontAccessError::Malformed);
    }
    let mut start = 0usize;
    let mut end = count;
    while start < end {
        let middle = start + (end - start) / 2;
        let offset = middle * 6;
        let current = read_u32(records, offset).ok_or(FontAccessError::Malformed)?;
        match current.cmp(&key) {
            core::cmp::Ordering::Less => start = middle + 1,
            core::cmp::Ordering::Greater => end = middle,
            core::cmp::Ordering::Equal => {
                return read_i16(records, offset + 4).ok_or(FontAccessError::Malformed);
            }
        }
    }
    Ok(0)
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn read_i16(bytes: &[u8], offset: usize) -> Option<i16> {
    Some(i16::from_be_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        bytes.get(offset..offset + 4)?.try_into().ok()?,
    ))
}

#[cfg(test)]
#[path = "../../tests/unit/text/mirx.rs"]
mod tests;
