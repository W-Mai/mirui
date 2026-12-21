use core::error::Error;

use mirx::document::{ChunkAccessError, EncodeOptions, OpenOptions};
use mirx::extension::{Critical, Extension, ExtensionChunk, ExtensionSpec, Policy, Relocation};
use mirx::image::{
    ColorDescription, ColorFormat, FlatImageAsset, ImageView, RawImageAsset, SampleLayout,
    SurfaceDescriptor, SurfaceRequirements,
};
use mirx::meta::{Meta, MetaEntry, MetaValueRef};
use mirx::palette::Palette;
use mirx::reader::{
    ChunkOpenError, DuplicateChunkError, PayloadLimits, ReadError, ReadOptions, SingleChunkError,
};
use mirx::scene::{Scene, SceneOp, VectorView};
use mirx::types::{ByteAlignment, Color};
use mirx::{ChunkFlags, ChunkRef, ChunkType, Document, Reader, aligned_bytes, include_mirx};

static ALIGNED_CARGO: &[u8] = include_mirx!(align = 64, "../../Cargo.toml");
static PLAIN_CARGO: &[u8] = include_mirx!("../../Cargo.toml");

struct AudioBank<'a> {
    payload: &'a [u8],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct AudioBankError;

impl core::fmt::Display for AudioBankError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("invalid audio bank header")
    }
}

impl Error for AudioBankError {}

impl ExtensionSpec for AudioBank<'_> {
    const CHUNK_TYPE: ChunkType = match ChunkType::from_tag(*b"AB") {
        Some(tag) => tag,
        None => panic!("valid ASCII extension tag"),
    };
    const POLICY: Policy = Policy::infer()
        .with_relocation(Relocation::AssumeRelocatable)
        .with_critical_semantics(Critical::AssumeCriticalUnderstood);
}

impl<'a> ExtensionChunk<'a> for AudioBank<'a> {
    type Error = AudioBankError;

    fn open_chunk(chunk: ChunkRef<'a>, limits: &PayloadLimits) -> Result<Self, Self::Error> {
        let payload = chunk.payload();
        if payload.len() > limits.max_decoded_bytes() || !payload.starts_with(b"ABNK") {
            return Err(AudioBankError);
        }
        Ok(Self { payload })
    }
}

fn valid_module_bytes() -> Vec<u8> {
    let mut bytes = Vec::from(&b"MRVM"[..]);
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes.extend_from_slice(&0x1234_5678u32.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes
}

#[test]
fn alignment_macros_and_constants_guarantee_power_of_two_boundaries() {
    assert_eq!(ALIGNED_CARGO.as_ptr().addr() % 64, 0);
    assert_eq!(ALIGNED_CARGO, PLAIN_CARGO);

    let mut scratch = aligned_bytes!(align = 64, 128);
    assert_eq!(scratch.as_ptr().addr() % 64, 0);
    assert_eq!(scratch.len(), 128);
    scratch[0] = 0x5a;
    assert_eq!(scratch[0], 0x5a);

    assert_eq!(ByteAlignment::B1.get(), 1);
    assert_eq!(ByteAlignment::B4.get(), 4);
    assert_eq!(ByteAlignment::B8.get(), 8);
    assert_eq!(ByteAlignment::B16.get(), 16);
    assert_eq!(ByteAlignment::B32.get(), 32);
    assert_eq!(ByteAlignment::B64.get(), 64);
    assert_eq!(ByteAlignment::B128.get(), 128);
    assert_eq!(ByteAlignment::B256.get(), 256);

    let req = SurfaceRequirements::aligned(ByteAlignment::B64);
    assert_eq!(req.base_alignment(), ByteAlignment::B64);
}

#[test]
fn chunk_type_partitions_and_display_are_consistent() {
    assert!(ChunkType::IMAGE.is_standard());
    assert!(!ChunkType::IMAGE.is_private());
    assert_eq!(format!("{}", ChunkType::IMAGE), "IMAGE");

    let tag = ChunkType::from_tag(*b"SS").unwrap();
    assert!(!tag.is_standard());
    assert!(!tag.is_private());
    assert_eq!(format!("{tag}"), "SS (0x5353)");

    let private = ChunkType::new(0x8001).unwrap();
    assert!(private.is_private());
    assert_eq!(format!("{private}"), "0x8001");
    assert_eq!(ChunkType::from_tag([0, 1]), None);
}

#[test]
fn extension_roundtrip_open_for_and_document_access_work_without_boilerplate()
-> Result<(), Box<dyn Error>> {
    let mut doc = Document::new();
    let surface = SurfaceDescriptor::new(2, 2, SampleLayout::A8, ColorDescription::NONE)?;
    let img_id = doc.push_image(&RawImageAsset::new(surface, &[&[1, 2, 3, 4]]))?;
    doc.set_primary(img_id)?;

    let ext_id = doc.push_extension(
        Extension::owned_for::<AudioBank<'_>>(b"ABNK-pcm".to_vec())
            .with_flags(ChunkFlags::CRITICAL),
    )?;
    assert_eq!(
        doc.get(ext_id)
            .unwrap()
            .extension::<AudioBank<'_>>()?
            .payload,
        b"ABNK-pcm"
    );
    assert!(matches!(
        doc.get(img_id).unwrap().extension::<AudioBank<'_>>(),
        Err(ChunkAccessError::UnexpectedChunkType {
            expected,
            actual: ChunkType::IMAGE,
        }) if expected == AudioBank::CHUNK_TYPE
    ));

    let bytes = doc.finish()?.into_owned();

    // Structural open rejects unknown critical extension unless allowed or declared
    assert!(matches!(
        Reader::open(&bytes),
        Err(ReadError::UnknownCriticalChunk { chunk_type, .. }) if chunk_type == AudioBank::CHUNK_TYPE
    ));
    let declared = [AudioBank::CHUNK_TYPE];
    assert!(Reader::open_with(&bytes, &ReadOptions::new().with_critical_chunks(&declared)).is_ok());
    assert!(Reader::open_with(&bytes, &ReadOptions::host().allow_unknown_critical()).is_ok());

    // Typed profile accepts IMAGE + AudioBank together
    let reader = Reader::open_for::<(ImageView<'_>, AudioBank<'_>)>(&bytes, &ReadOptions::new())?;
    let primary_img: ImageView<'_> = reader
        .open_primary(&PayloadLimits::EMBEDDED)?
        .expect("primary image");
    assert_eq!(primary_img.surface().width(), 2);
    assert_eq!(primary_img.group_count(), 0);

    let bank: AudioBank<'_> = reader.open_single(&PayloadLimits::EMBEDDED)?;
    assert_eq!(bank.payload, b"ABNK-pcm");

    let chunk = reader.single_chunk(AudioBank::CHUNK_TYPE)?;
    assert_eq!(&bytes[chunk.payload_range()], b"ABNK-pcm");
    assert_eq!(reader.optional_single_chunk(ChunkType::META)?, None);

    // Reopen editable Document using const SOURCE_POLICY
    const POLICIES: &[mirx::extension::SourcePolicy] = &[AudioBank::SOURCE_POLICY];
    let mut reopened =
        Document::open_with(&bytes, &OpenOptions::host().with_source_policies(POLICIES))?;
    let mut meta = Meta::new();
    meta.push(MetaEntry::text("title", "demo"))?;
    reopened.push_meta(&meta)?;
    let patched = reopened.finish()?.into_owned();
    let patched_reader =
        Reader::open_for::<(ImageView<'_>, AudioBank<'_>)>(&patched, &ReadOptions::host())?;
    let decoded_meta = patched_reader
        .single_chunk(ChunkType::META)?
        .decode_meta(&PayloadLimits::HOST)?
        .expect("meta chunk");
    assert_eq!(decoded_meta.entries.len(), 1);
    Ok(())
}

#[test]
fn reader_open_primary_and_open_single_adapt_flat_images_automatically()
-> Result<(), Box<dyn Error>> {
    let flat = FlatImageAsset::packed(2, 2, ColorFormat::A8, &[10, 20, 30, 40])?;
    let bytes = Document::new_flat(flat)?.finish()?.into_owned();
    let reader = Reader::open_for::<ImageView<'_>>(&bytes, &ReadOptions::new())?;
    let primary: ImageView<'_> = reader
        .open_primary(&PayloadLimits::EMBEDDED)?
        .expect("flat primary image");
    assert_eq!(primary.surface().width(), 2);
    let single: ImageView<'_> = reader.open_single(&PayloadLimits::EMBEDDED)?;
    assert_eq!(single.surface().height(), 2);

    assert!(matches!(
        reader.open_single::<VectorView<'_>>(&PayloadLimits::EMBEDDED),
        Err(ChunkOpenError::Missing {
            chunk_type: ChunkType::VECTOR
        })
    ));
    assert!(matches!(
        reader.single_chunk(ChunkType::META),
        Err(SingleChunkError::Missing {
            chunk_type: ChunkType::META
        })
    ));
    Ok(())
}

#[test]
fn document_symmetric_views_and_replacements_cover_all_standard_chunks()
-> Result<(), Box<dyn Error>> {
    let mut src = Document::new_with_limits(&PayloadLimits::HOST);
    let mut meta = Meta::new();
    meta.push(MetaEntry::text("k", "v1"))?;
    src.push_meta(&meta)?;
    let palette = Palette::from_colors(vec![Color::rgb(1, 2, 3)]);
    src.push_palette(&palette)?;
    let scene = Scene::from_ops(vec![SceneOp::PopClip]);
    src.push_vector(&scene)?;
    let module_bytes = valid_module_bytes();
    src.push_module(&module_bytes)?;
    let src_bytes = src.encode(&EncodeOptions::new())?;

    let reader = Reader::open_with(&src_bytes, &ReadOptions::host())?;
    let meta_view = reader.open_single::<mirx::meta::MetaView<'_>>(&PayloadLimits::HOST)?;
    let palette_view =
        reader.open_single::<mirx::palette::PaletteView<'_>>(&PayloadLimits::HOST)?;
    let vector_view = reader.open_single::<VectorView<'_>>(&PayloadLimits::HOST)?;
    let module_view = reader.open_single::<mirx::module::ModuleView<'_>>(&PayloadLimits::HOST)?;

    let mut dst = Document::new_with_limits(&PayloadLimits::HOST);
    let meta_id = dst.push_meta_view(meta_view)?;
    let pal_id = dst.push_palette_view(palette_view)?;
    let vec_id = dst.push_vector_view(vector_view)?;
    let mod_id = dst.push_module_view(module_view)?;

    assert_eq!(
        dst.get(meta_id)
            .unwrap()
            .meta()?
            .get_first("k")
            .unwrap()
            .value,
        MetaValueRef::Text("v1")
    );
    assert_eq!(dst.get(meta_id).unwrap().decode_meta()?.entries.len(), 1);
    assert_eq!(dst.get(pal_id).unwrap().decode_palette()?.colors.len(), 1);
    assert_eq!(
        dst.get(vec_id).unwrap().vector()?.payload(),
        vector_view.payload()
    );
    assert_eq!(
        dst.get(mod_id).unwrap().module()?.abi_fingerprint(),
        0x1234_5678
    );

    // Replace via both owned and borrowed views
    let mut mod2 = valid_module_bytes();
    mod2[8..12].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
    dst.get_mut(mod_id).unwrap().replace_module(&mod2)?;
    assert_eq!(
        dst.get(mod_id).unwrap().module()?.abi_fingerprint(),
        0xDEAD_BEEF
    );
    dst.get_mut(mod_id)
        .unwrap()
        .replace_module_view(module_view)?;
    assert_eq!(
        dst.get(mod_id).unwrap().module()?.abi_fingerprint(),
        0x1234_5678
    );

    // Duplicate detection on Reader
    dst.push_meta_view(meta_view)?;
    let dup_bytes = dst.encode(&EncodeOptions::new())?;
    let dup_reader = Reader::open_with(&dup_bytes, &ReadOptions::host())?;
    assert_eq!(dup_reader.chunks_of(ChunkType::META).count(), 2);
    assert_eq!(
        dup_reader.optional_single_chunk(ChunkType::META),
        Err(DuplicateChunkError::Duplicate {
            chunk_type: ChunkType::META
        })
    );
    assert!(matches!(
        dup_reader.single_chunk(ChunkType::META),
        Err(SingleChunkError::Duplicate {
            chunk_type: ChunkType::META
        })
    ));
    Ok(())
}
