//! Layer 1 contract tests for zero-reencode typed MIRX asset grafting via
//! `mirx::Document::push_{image_ref,font_view,vector_view}_with_flags` and
//! `mirvm::ModulePackage<'a>`, plus `ModuleResourcesPlugin::with_watched_file_fallback`.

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
use mirvm::{
    BundleFont, BundleImage, BundleVector, CapabilityMask, MirvmAppExt, Module, ModulePackage,
    ModuleResourcesPlugin, PackageError, Val, VmRuntime, inspect_mirx,
};
use mirx::coding::{Lz4, Rle};
use mirx::document::EncodeOptions;
use mirx::image::{
    ColorDescription, ColorFormat, EncodedImageAsset, ImageAsset, SampleLayout, SurfaceDescriptor,
};
use mirx::meta::{Meta, MetaEntry};
use mirx::reader::PayloadLimits;
use mirx::scene::Scene;
use mirx::{ChunkFlags, ChunkType, Document, Layout, Reader};

fn minimal_mrvm_returning(name: &str, answer: i32) -> Vec<u8> {
    let mut b = ModuleBuilder::new()
        .with_module_name(name)
        .with_capabilities(CapabilityMask::MODELS);
    let c = b.add_const(Val::i32(answer));
    let _f = b.add_function(
        "answer",
        FunctionFlags::NONE,
        0,
        0,
        2,
        vec![Inst::new(Op::PushConst, 0, c), Inst::op(Op::ReturnVal)],
    );
    b.encode()
}

fn minimal_mrvm(name: &str) -> Vec<u8> {
    minimal_mrvm_returning(name, 7)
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
fn typed_mirx_views_preserve_exact_bytes_flags_and_load_into_headless_app() {
    let rle_img_mirx = encoded_rle_image_mirx();
    let lz4_img_mirx = encoded_lz4_image_mirx();
    let flat_img_mirx = flat_rgb565_image_mirx();
    let font_mirx: &'static [u8] = include_bytes!("../../src/render/font/assets/default.mirx");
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
    let flat_view = Reader::open(&flat_img_mirx)
        .unwrap()
        .flat_image()
        .expect("flat image view");
    let src_font_chunk = Reader::open(font_mirx)
        .unwrap()
        .chunks()
        .find(|c| c.chunk_type() == ChunkType::FONT)
        .unwrap();
    let src_vec_chunk = Reader::open(&vec_mirx)
        .unwrap()
        .chunks()
        .find(|c| c.chunk_type() == ChunkType::VECTOR)
        .unwrap();

    // Open typed zero-copy views right from the validated readers.
    let rle_view = src_rle_chunk.image().unwrap().unwrap();
    let lz4_view = src_lz4_chunk.image().unwrap().unwrap();
    let font_view = src_font_chunk
        .font(&PayloadLimits::EMBEDDED)
        .unwrap()
        .unwrap();
    let vec_view = src_vec_chunk
        .vector(&PayloadLimits::EMBEDDED)
        .unwrap()
        .unwrap();

    let mrvm = minimal_mrvm("graft_e2e");
    let bundled = ModulePackage::new(mrvm.as_slice())
        .with_i18n(Locale::EnUs, "hud.title", "Grafted HUD")
        .with_image(
            "rle_img",
            BundleImage::from(rle_view).with_flags(src_rle_chunk.flags()),
        )
        .with_image(
            "lz4_img",
            BundleImage::from(lz4_view).with_flags(src_lz4_chunk.flags()),
        )
        .with_image("flat_img", flat_view)
        .with_font(
            "hud_font",
            12,
            BundleFont::from(font_view).with_flags(src_font_chunk.flags()),
        )
        .with_vector(
            "badge_vec",
            BundleVector::from(vec_view).with_flags(src_vec_chunk.flags()),
        )
        .encode_mirx()
        .expect("typed grafted bundle encodes");

    // 1. Inspect report and chunk table alignment
    let report = inspect_mirx(&bundled).expect("inspect grafted bundle");
    assert_eq!(report.module_name.as_deref(), Some("graft_e2e"));
    assert_eq!(report.bundle_asset_count, 6);
    assert_ne!(report.capabilities.0 & CapabilityMask::BUNDLE_ASSETS.0, 0);

    // 2. Verify zero-reencode byte-for-byte payload and flags preservation
    let reader = Reader::open(&bundled).expect("open bundled mirx");
    let chunks: Vec<_> = reader.chunks().collect();
    assert_eq!(chunks.len(), 7);
    assert_eq!(chunks[0].chunk_type(), ChunkType::MODULE);
    assert_eq!(chunks[1].chunk_type(), ChunkType::META);

    assert_eq!(chunks[2].chunk_type(), ChunkType::IMAGE);
    assert_eq!(chunks[2].flags(), src_rle_chunk.flags());
    assert_eq!(chunks[2].payload(), src_rle_chunk.payload());

    assert_eq!(chunks[3].chunk_type(), ChunkType::IMAGE);
    assert_eq!(chunks[3].flags(), src_lz4_chunk.flags());
    assert_eq!(chunks[3].payload(), src_lz4_chunk.payload());

    assert_eq!(chunks[4].chunk_type(), ChunkType::IMAGE);
    let promoted = chunks[4].image().unwrap().unwrap();
    assert_eq!(promoted.surface().width(), 2);
    assert_eq!(promoted.surface().height(), 2);

    assert_eq!(chunks[5].chunk_type(), ChunkType::FONT);
    assert_eq!(chunks[5].flags(), src_font_chunk.flags());
    assert_eq!(chunks[5].payload(), src_font_chunk.payload());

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
        assert_eq!(
            (
                imgs.load("rle_img").get().width(),
                imgs.load("rle_img").get().height()
            ),
            (4, 2)
        );
        assert_eq!(
            (
                imgs.load("lz4_img").get().width(),
                imgs.load("lz4_img").get().height()
            ),
            (4, 2)
        );
        assert_eq!(
            (
                imgs.load("flat_img").get().width(),
                imgs.load("flat_img").get().height()
            ),
            (2, 2)
        );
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
fn package_rejects_duplicate_indexed_and_already_bundled_inputs() {
    let rle_img_mirx = encoded_rle_image_mirx();
    let rle_view = Reader::open(&rle_img_mirx)
        .unwrap()
        .chunks()
        .find(|c| c.chunk_type() == ChunkType::IMAGE)
        .unwrap()
        .image()
        .unwrap()
        .unwrap();

    // 1. Duplicate asset name -> DuplicateAsset
    let err = ModulePackage::new(minimal_mrvm("dup_name"))
        .with_image("same", rle_view)
        .with_image("same", rle_view)
        .encode_mirx()
        .unwrap_err();
    assert!(matches!(err, PackageError::DuplicateAsset(ref n) if n == "same"));

    // 2. Indexed image -> UnsupportedIndexedImage
    let indexed_pixels = vec![0u8; 2];
    let palette = vec![0xffu8; 4 * 2];
    let indexed_asset = ImageAsset::new(2, 2, ColorFormat::I1, 1, Cow::Borrowed(&indexed_pixels))
        .with_extra(Cow::Borrowed(&palette));
    let err = ModulePackage::new(minimal_mrvm("indexed"))
        .with_image("pal", indexed_asset)
        .encode_mirx()
        .unwrap_err();
    assert!(matches!(err, PackageError::UnsupportedIndexedImage(ref n) if n == "pal"));

    // 3. Already-bundled MRVM -> AlreadyBundled
    let once = ModulePackage::new(minimal_mrvm("once"))
        .with_image("img", rle_view)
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
        .with_image("img2", rle_view)
        .encode_mirx()
        .unwrap_err();
    assert!(matches!(err, PackageError::AlreadyBundled));
}

#[test]
fn watched_file_fallback_loads_fallback_then_reloads_from_disk() {
    let mirx_v1 = ModulePackage::new(minimal_mrvm_returning("watched_v1", 11))
        .encode_mirx()
        .unwrap();
    let mirx_v2 = ModulePackage::new(minimal_mrvm_returning("watched_v2", 22))
        .encode_mirx()
        .unwrap();

    let tmp_path = std::env::temp_dir().join(format!(
        "mirvm-watched-file-test-{}.mirx",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&tmp_path);

    let mut app = App::headless(120, 80);
    app.add_plugin(ModuleResourcesPlugin::new().with_watched_file_fallback(
        "watched",
        tmp_path.clone(),
        mirx_v1,
    ));

    // File does not exist yet -> loads fallback cleanly.
    let mod_id = app
        .module_id("watched")
        .expect("fallback module resolves when disk file is absent");
    assert_eq!(
        VmRuntime::call(&mut app.world, mod_id, mirvm::FnId(0), &[])
            .unwrap()
            .as_i32(),
        Ok(11)
    );

    // Write v2 to disk -> reload resolves the on-disk bytes.
    std::fs::write(&tmp_path, &mirx_v2).unwrap();
    app.reload_module_token("watched").expect("reload watched");
    app.step();
    assert_eq!(
        VmRuntime::call(&mut app.world, mod_id, mirvm::FnId(0), &[])
            .unwrap()
            .as_i32(),
        Ok(22)
    );
    let _ = std::fs::remove_file(&tmp_path);
}
