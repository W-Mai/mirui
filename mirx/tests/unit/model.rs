use super::*;

#[test]
fn chunk_type_covers_standard_and_custom_nonzero_values() {
    assert_eq!(ChunkType::IMAGE.raw(), chunk_type::IMAGE);
    assert_eq!(ChunkType::new(0), None);
    assert_eq!(ChunkType::new(0xbeef).map(ChunkType::raw), Some(0xbeef));
    assert_eq!(ChunkType::try_from(0), Err(InvalidChunkType));
}

#[test]
fn chunk_flags_retain_unknown_bits() {
    let flags = ChunkFlags::from_bits_retain(0xa501);
    assert_eq!(flags.bits(), 0xa501);
    assert!(flags.is_critical());
    assert!(!ChunkFlags::NONE.is_critical());
}

#[test]
fn primary_hints_retain_full_sample_layout() {
    let known = PrimaryHints::new(
        crate::image::SampleLayout::from_color_format(ColorFormat::RGB565),
        8,
        4,
        16,
    );
    assert_eq!(known.known_color_format(), Some(ColorFormat::RGB565));
    assert_eq!(known.width(), 8);
    assert_eq!(known.height(), 4);
    assert_eq!(known.stride(), 16);

    let unknown = PrimaryHints::new(crate::image::SampleLayout::new(0xfedc), 0, 0, 0);
    assert_eq!(unknown.sample_layout().raw(), 0xfedc);
    assert_eq!(unknown.known_color_format(), None);
    assert!(!unknown.is_zero());
    assert!(PrimaryHints::ZERO.is_zero());
}
