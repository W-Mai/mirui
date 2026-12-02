//! Layer 1 contract tests for zero-reencode `.mirx` asset grafting via
//! `mirx::Document::push_chunk_ref` and `mirvm::ModulePackage::with_mirx_*`.

use std::borrow::Cow;
use std::rc::Rc;

use mirui::app::App;
use mirui::core::i18n::Locale;
use mirui::core::resource::ResourceManager;
use mirui::render::FillRule;
use mirui::render::font::FontManager;
use mirui::render::path::Path;
use mirui::render::scene::{MirxColor, Paint, SceneOp};
use mirui::render::texture::Texture;
use mirui::types::{Fixed, Point, Transform};
use mirvm::format::{FunctionFlags, Inst, ModuleBuilder, Op};
use mirvm::{CapabilityMask, Module, ModulePackage, PackageError, Val, VmRuntime, inspect_mirx};
use mirx::coding::{Lz4, Rle};
use mirx::document::EncodeOptions;
use mirx::image::{
    ColorDescription, ColorFormat, EncodedImageAsset, ImageAsset, SampleLayout, SurfaceDescriptor,
};
use mirx::meta::{Meta, MetaEntry};
use mirx::scene::Scene;
use mirx::{ChunkFlags, ChunkType, Document, Layout, Reader};

fn minimal_mrvm(name: &str) -> Vec<u8> {
    let mut b = ModuleBuilder::new()
        .with_module_name(name)
        .with_capabilities(CapabilityMask::MODELS);
    let c7 = b.add_const(Val::i32(7));
    let _f = b.add_function(
        "answer",
        FunctionFlags::NONE,
        0,
        0,
        2,
        vec![Inst::new(Op::PushConst, 0, c7), Inst::op(Op::ReturnVal)],
    );
    b.encode()
}

fn encoded_rle_image_mirx() -> Vec<u8> {
    let surface =
        SurfaceDescriptor::new(4, 2, SampleLayout::RGB888, ColorDescription::SRGB).unwrap();
    let samples = [
        200, 30, 40, 200, 30, 40, 200, 30, 40, 200, 30, 40, // row 0
        10, 180, 90, 10, 180, 90, 10, 180, 90, 10, 180, 90, // row 1
    ];
    let rle = Rle::new().with_element_size(3).unwrap();
    let mut stream = [0u8; 64];
    let len = rle.encode_into(&samples, &mut stream).unwrap();

    let mut doc = Document::new();
    let id = doc
        .push_encoded_image_with_flags(
            &EncodedImageAsset::new(surface, rle.record(), &stream[..len]),
            ChunkFlags::CRITICAL,
        )
        .unwrap();
    doc.set_primary(id).unwrap();
    // Attach an auxiliary META chunk to verify non-matching chunks are ignored cleanly.
    doc.push_meta(&Meta::from_entries(vec![MetaEntry::text(
        "tool", "icu-test",
    )]))
    .unwrap();
    doc.encode(&EncodeOptions::default()).unwrap()
}

fn encoded_lz4_image_mirx() -> Vec<u8> {
    let surface =
        SurfaceDescriptor::new(4, 2, SampleLayout::RGBA8888, ColorDescription::SRGB).unwrap();
    let mut samples = [0u8; 4 * 2 * 4];
    for px in samples.chunks_exact_mut(4) {
        px.copy_from_slice(&[0x12, 0x88, 0xee, 0xff]);
    }
    let lz4 = Lz4::new();
    let mut table = [0u32; Lz4::TABLE_LEN];
    let mut stream = [0u8; 128];
    let len = lz4
        .encoder(&mut table)
        .unwrap()
        .encode_into(&samples, &mut stream)
        .unwrap();

    let mut doc = Document::new();
    let id = doc
        .push_encoded_image_with_flags(
            &EncodedImageAsset::new(surface, lz4.record(), &stream[..len]),
            ChunkFlags::CRITICAL,
        )
        .unwrap();
    doc.set_primary(id).unwrap();
    doc.encode(&EncodeOptions::default()).unwrap()
}

fn flat_rgb565_image_mirx() -> Vec<u8> {
    let pixels = vec![0x1fu8; 2 * 2 * 2];
    let asset = ImageAsset::new(2, 2, ColorFormat::RGB565, 4, Cow::Borrowed(&pixels));
    let doc = Document::new_flat(asset).unwrap();
    assert_eq!(doc.layout(), Layout::Flat);
    doc.encode(&EncodeOptions::default()).unwrap()
}

fn vector_mirx() -> Vec<u8> {
    let mut path = Path::new();
    path.move_to(Point::new(Fixed::ZERO, Fixed::ZERO))
        .line_to(Point::new(Fixed::from_int(12), Fixed::ZERO))
        .line_to(Point::new(Fixed::from_int(12), Fixed::from_int(12)))
        .close();
    let op: mirx::scene::SceneOp = SceneOp::FillPath {
        path,
        transform: Transform::IDENTITY,
        paint: Paint::Color(MirxColor::rgba(255, 200, 0, 255)),
        opa: 255,
        fill_rule: FillRule::NonZero,
    }
    .into();
    let scene = Scene::from_ops(vec![op]);
    let mut doc = Document::new();
    let id = doc
        .push_vector_with_flags(&scene, ChunkFlags::CRITICAL)
        .unwrap();
    doc.set_primary(id).unwrap();
    doc.encode(&EncodeOptions::default()).unwrap()
}

#[test]
fn grafted_assets_preserve_exact_bytes_flags_and_load_into_headless_app() {
    let rle_img_mirx = encoded_rle_image_mirx();
    let lz4_img_mirx = encoded_lz4_image_mirx();
    let flat_img_mirx = flat_rgb565_image_mirx();
    let font_mirx = include_bytes!("../../src/render/font/assets/default.mirx").to_vec();
    let vec_mirx = vector_mirx();

    let src_rle_chunk = Reader::open(&rle_img_mirx)
        .unwrap()
        .chunks()
        .find(|c| c.chunk_type() == ChunkType::IMAGE)
        .unwrap();
    let src_lz4_chunk = Reader::open(&lz4_img_mirx)
        .unwrap()
        .chunks()
        .find(|c| c.chunk_type() == ChunkType::IMAGE)
        .unwrap();
    let src_font_chunk = Reader::open(&font_mirx)
        .unwrap()
        .chunks()
        .find(|c| c.chunk_type() == ChunkType::FONT)
        .unwrap();
    let src_vec_chunk = Reader::open(&vec_mirx)
        .unwrap()
        .chunks()
        .find(|c| c.chunk_type() == ChunkType::VECTOR)
        .unwrap();

    let bundled = ModulePackage::new(minimal_mrvm("graft_e2e"))
        .with_i18n(Locale::EnUs, "hud.title", "Grafted HUD")
        .with_mirx_image("rle_img", rle_img_mirx.clone())
        .with_mirx_image("lz4_img", lz4_img_mirx.clone())
        .with_mirx_image("flat_img", flat_img_mirx)
        .with_mirx_font("hud_font", 12, font_mirx.clone())
        .with_mirx_vector("badge_vec", vec_mirx.clone())
        .encode_mirx()
        .expect("grafted bundle encodes");

    // 1. Inspect report and chunk table alignment
    let report = inspect_mirx(&bundled).expect("inspect grafted bundle");
    assert_eq!(report.module_name.as_deref(), Some("graft_e2e"));
    assert_eq!(report.bundle_asset_count, 6); // 1 i18n + 3 images + 1 font + 1 vector
    assert_ne!(report.capabilities.0 & CapabilityMask::BUNDLE_ASSETS.0, 0);

    // 2. Verify zero-reencode byte-for-byte payload and flags preservation
    let reader = Reader::open(&bundled).expect("open bundled mirx");
    let chunks: Vec<_> = reader.chunks().collect();
    assert_eq!(chunks.len(), 7); // chunk 0 = MODULE, 1 = META(i18n), 2..=6 = assets
    assert_eq!(chunks[0].chunk_type(), ChunkType::MODULE);
    assert_eq!(chunks[1].chunk_type(), ChunkType::META);

    // RLE image
    assert_eq!(chunks[2].chunk_type(), ChunkType::IMAGE);
    assert_eq!(chunks[2].flags(), src_rle_chunk.flags());
    assert_eq!(chunks[2].payload(), src_rle_chunk.payload());

    // LZ4 image
    assert_eq!(chunks[3].chunk_type(), ChunkType::IMAGE);
    assert_eq!(chunks[3].flags(), src_lz4_chunk.flags());
    assert_eq!(chunks[3].payload(), src_lz4_chunk.payload());

    // Promoted FLAT image
    assert_eq!(chunks[4].chunk_type(), ChunkType::IMAGE);
    let promoted = chunks[4].image().unwrap().unwrap();
    assert_eq!(promoted.surface().width(), 2);
    assert_eq!(promoted.surface().height(), 2);

    // Font
    assert_eq!(chunks[5].chunk_type(), ChunkType::FONT);
    assert_eq!(chunks[5].flags(), src_font_chunk.flags());
    assert_eq!(chunks[5].payload(), src_font_chunk.payload());

    // Vector
    assert_eq!(chunks[6].chunk_type(), ChunkType::VECTOR);
    assert_eq!(chunks[6].flags(), src_vec_chunk.flags());
    assert_eq!(chunks[6].payload(), src_vec_chunk.payload());

    // 3. Instantiate in App::headless and confirm every grafted asset loads & unloads cleanly
    let mut app = App::headless(120, 80);
    let module = Module::from_mirx(Rc::from(bundled)).expect("load grafted module");
    let mod_id =
        VmRuntime::instantiate_module(&mut app.world, &module).expect("instantiate grafted module");
    let fallback_face_id = app
        .world
        .resource::<FontManager>()
        .unwrap()
        .load("__nonexistent_fallback__")
        .get()
        .face_id();
    assert_ne!(
        app.world
            .resource::<FontManager>()
            .unwrap()
            .load("hud_font")
            .get()
            .face_id(),
        fallback_face_id
    );
    {
        let imgs = app
            .world
            .resource::<ResourceManager<Texture<'static>>>()
            .unwrap();
        let rle_tex = imgs.load("rle_img");
        assert_eq!((rle_tex.get().width(), rle_tex.get().height()), (4, 2));
        let lz4_tex = imgs.load("lz4_img");
        assert_eq!((lz4_tex.get().width(), lz4_tex.get().height()), (4, 2));
        let flat_tex = imgs.load("flat_img");
        assert_eq!((flat_tex.get().width(), flat_tex.get().height()), (2, 2));
    }
    assert!(
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .find_vector_asset("badge_vec")
            .is_some()
    );

    assert!(VmRuntime::unload(&mut app.world, mod_id));
    {
        let imgs = app
            .world
            .resource::<ResourceManager<Texture<'static>>>()
            .unwrap();
        // After unload, lookup falls back to the 1x1 fallback texture.
        assert_eq!(imgs.load("rle_img").get().width(), 1);
    }
    assert!(
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .find_vector_asset("badge_vec")
            .is_none()
    );
}

#[test]
fn grafting_rejects_mismatched_ambiguous_indexed_duplicate_and_corrupt_inputs() {
    let rle_img = encoded_rle_image_mirx();
    let flat_img = flat_rgb565_image_mirx();
    let font_mirx = include_bytes!("../../src/render/font/assets/default.mirx").to_vec();

    // 1. IMAGE passed to with_mirx_font -> UnexpectedAssetChunk
    let err = ModulePackage::new(minimal_mrvm("bad_kind"))
        .with_mirx_font("oops", 12, rle_img.clone())
        .encode_mirx()
        .unwrap_err();
    assert!(matches!(
        err,
        PackageError::UnexpectedAssetChunk {
            expected: ChunkType::FONT,
            actual: Some(ChunkType::IMAGE),
            ..
        }
    ));

    // 2. FLAT image passed to with_mirx_vector -> UnexpectedAssetChunk
    let err = ModulePackage::new(minimal_mrvm("bad_flat"))
        .with_mirx_vector("oops", flat_img)
        .encode_mirx()
        .unwrap_err();
    assert!(matches!(
        err,
        PackageError::UnexpectedAssetChunk {
            expected: ChunkType::VECTOR,
            actual: Some(ChunkType::IMAGE),
            ..
        }
    ));

    // 3. Ambiguous container (2 FONT chunks) -> AmbiguousAssetChunk
    let src_font = Reader::open(&font_mirx)
        .unwrap()
        .chunks()
        .find(|c| c.chunk_type() == ChunkType::FONT)
        .unwrap();
    let mut multi_doc = Document::new();
    let id1 = multi_doc.push_chunk_ref(src_font).unwrap();
    multi_doc.set_primary(id1).unwrap();
    multi_doc.push_chunk_ref(src_font).unwrap();
    let multi_font = multi_doc.encode(&EncodeOptions::default()).unwrap();

    let err = ModulePackage::new(minimal_mrvm("ambiguous"))
        .with_mirx_font("dup_font", 12, multi_font)
        .encode_mirx()
        .unwrap_err();
    assert!(matches!(
        err,
        PackageError::AmbiguousAssetChunk {
            expected: ChunkType::FONT,
            count: 2,
            ..
        }
    ));

    // 4. Duplicate asset name -> DuplicateAsset
    let err = ModulePackage::new(minimal_mrvm("dup_name"))
        .with_mirx_image("same", rle_img.clone())
        .with_mirx_image("same", rle_img.clone())
        .encode_mirx()
        .unwrap_err();
    assert!(matches!(err, PackageError::DuplicateAsset(ref n) if n == "same"));

    // 5. Indexed image -> UnsupportedIndexedImage
    let indexed_pixels = vec![0u8; 2];
    let palette = vec![0xffu8; 4 * 2]; // I1 => 2 RGBA entries
    let indexed_asset = ImageAsset::new(2, 2, ColorFormat::I1, 1, Cow::Borrowed(&indexed_pixels))
        .with_extra(Cow::Borrowed(&palette));
    let indexed_mirx = Document::new_flat(indexed_asset)
        .unwrap()
        .encode(&EncodeOptions::default())
        .unwrap();
    let err = ModulePackage::new(minimal_mrvm("indexed"))
        .with_mirx_image("pal", indexed_mirx)
        .encode_mirx()
        .unwrap_err();
    assert!(matches!(err, PackageError::UnsupportedIndexedImage(ref n) if n == "pal"));

    // 6. Corrupt container bytes -> Container
    let err = ModulePackage::new(minimal_mrvm("corrupt"))
        .with_mirx_image("broken", b"NOT_A_MIRX_FILE".to_vec())
        .encode_mirx()
        .unwrap_err();
    assert!(matches!(err, PackageError::Container(_)));

    // 7. Already-bundled MRVM -> AlreadyBundled
    let once = ModulePackage::new(minimal_mrvm("once"))
        .with_mirx_image("img", rle_img.clone())
        .encode_mirx()
        .unwrap();
    let bundled_mrvm = Reader::open(&once)
        .unwrap()
        .primary()
        .unwrap()
        .unwrap()
        .module()
        .unwrap()
        .unwrap()
        .bytes()
        .to_vec();
    let err = ModulePackage::new(bundled_mrvm)
        .with_mirx_image("img2", rle_img)
        .encode_mirx()
        .unwrap_err();
    assert!(matches!(err, PackageError::AlreadyBundled));
}
