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
use mirui::render::paint::Paint;
use mirui::render::path::Path;
use mirui::render::scene::SceneOp;
use mirui::render::texture::{IndexedFormat, SampleFormat, Texture};
use mirui::types::{Color, Fixed, Point, Transform};
use mirvm::format::{FunctionFlags, Inst, ModuleBuilder, Op};
use mirvm::{
    BundleFont, BundleImage, BundleVector, CapabilityMask, MirvmAppExt, Module, ModulePackage,
    ModuleResourcesPlugin, PackageError, Val, VmRuntime, inspect_mirx,
};
use mirx::coding::{Lz4, Rle};
use mirx::document::EncodeOptions;
use mirx::image::{
    ColorDescription, ColorFormat, EncodedImageAsset, FlatImageAsset, SampleLayout,
    SurfaceDescriptor,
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
    let asset = FlatImageAsset::new(2, 2, ColorFormat::RGB565, 4, Cow::Borrowed(&pixels));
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
        paint: Paint::Color(Color::rgba(255, 200, 0, 255)),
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
    let font_mirx: &'static [u8] = include_bytes!("../../../src/render/font/assets/default.mirx");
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
fn package_rejects_duplicate_and_already_bundled_inputs() {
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

    // 2. Already-bundled MRVM -> AlreadyBundled
    let once = ModulePackage::new(minimal_mrvm("once"))
        .with_image("img", rle_view)
        .encode_mirx()
        .unwrap();
    let bundled_mrvm = Reader::open(&once)
        .unwrap()
        .primary()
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
fn indexed_color_images_package_and_decode_pixel_accurately() {
    use mirui::types::Color;

    // 1. Raw I1 ImageAsset (2x2: [1, 0; 0, 1] MSB-first => row0=0b1000_0000, row1=0b0100_0000)
    let i1_palette: [u8; 8] = [
        10, 20, 30, 255, // index 0
        240, 120, 40, 255, // index 1
    ];
    let i1_pixels: [u8; 2] = [0b1000_0000, 0b0100_0000];
    let i1_asset = FlatImageAsset::new(2, 2, ColorFormat::I1, 1, Cow::Borrowed(&i1_pixels))
        .with_extra(Cow::Borrowed(&i1_palette));

    // 2. Flat I4 image promoted during packaging (2x1: indices [3, 12] => byte 0x3C)
    let mut i4_palette = [0u8; 16 * 4];
    i4_palette[3 * 4..3 * 4 + 4].copy_from_slice(&[50, 180, 90, 255]);
    i4_palette[12 * 4..12 * 4 + 4].copy_from_slice(&[200, 30, 210, 255]);
    let i4_pixels = [0x3Cu8];
    let i4_flat_mirx = Document::new_flat(
        FlatImageAsset::new(2, 1, ColorFormat::I4, 1, Cow::Borrowed(&i4_pixels))
            .with_extra(Cow::Borrowed(&i4_palette)),
    )
    .unwrap()
    .encode(&EncodeOptions::default())
    .unwrap();

    // 3. Encoded RLE I8 image grafted zero-reencode (4x1: indices [0, 1, 2, 2])
    let mut i8_palette = vec![0u8; 256 * 4];
    i8_palette[0..4].copy_from_slice(&[1, 2, 3, 255]);
    i8_palette[4..8].copy_from_slice(&[40, 50, 60, 255]);
    i8_palette[8..12].copy_from_slice(&[90, 100, 250, 255]);
    let i8_samples = [0u8, 1, 2, 2];
    let rle = Rle::new().with_element_size(1).unwrap();
    let mut stream = [0u8; 32];
    let len = rle.encode_into(&i8_samples, &mut stream).unwrap();
    let i8_surface =
        SurfaceDescriptor::new(4, 1, SampleLayout::I8, ColorDescription::SRGB).unwrap();
    let mut i8_doc = Document::new();
    let i8_id = i8_doc
        .push_encoded_image_with_flags(
            &EncodedImageAsset::new(i8_surface, rle.record(), &stream[..len])
                .with_color_table(&i8_palette),
            ChunkFlags::CRITICAL,
        )
        .unwrap();
    i8_doc.set_primary(i8_id).unwrap();
    let i8_mirx = i8_doc.encode(&EncodeOptions::default()).unwrap();
    let src_i8_chunk = Reader::open(&i8_mirx)
        .unwrap()
        .chunks()
        .find(|c| c.chunk_type() == ChunkType::IMAGE)
        .unwrap();

    let bundled = ModulePackage::new(minimal_mrvm("indexed_pkg"))
        .with_image("pal_i1", i1_asset)
        .with_image("pal_i4", BundleImage::from_mirx(&i4_flat_mirx).unwrap())
        .with_image("pal_i8", BundleImage::from_mirx(&i8_mirx).unwrap())
        .encode_mirx()
        .expect("indexed images package cleanly");

    let reader = Reader::open(&bundled).unwrap();
    let chunks: Vec<_> = reader.chunks().collect();
    assert_eq!(chunks.len(), 4);
    assert_eq!(chunks[3].flags(), src_i8_chunk.flags());
    assert_eq!(
        chunks[3].payload(),
        src_i8_chunk.payload(),
        "encoded indexed image grafts byte-for-byte without re-encoding"
    );

    let mut app = App::headless(32, 32);
    let module = Module::from_mirx(Rc::from(bundled)).expect("load indexed bundle");
    let mod_id =
        VmRuntime::instantiate_module(&mut app.world, &module).expect("instantiate indexed bundle");

    {
        let imgs = app
            .world
            .resource::<ResourceManager<Texture<'static>>>()
            .unwrap();

        let h1 = imgs.load("pal_i1");
        let t1 = h1.get();
        let g1 = t1.read_pixels().unwrap();
        assert_eq!(t1.sample_format(), SampleFormat::Indexed(IndexedFormat::I1));
        assert_eq!((t1.width(), t1.height()), (2, 2));
        assert_eq!(g1.get_pixel(0, 0), Color::rgba(240, 120, 40, 255));
        assert_eq!(g1.get_pixel(1, 0), Color::rgba(10, 20, 30, 255));
        assert_eq!(g1.get_pixel(0, 1), Color::rgba(10, 20, 30, 255));
        assert_eq!(g1.get_pixel(1, 1), Color::rgba(240, 120, 40, 255));

        let h4 = imgs.load("pal_i4");
        let t4 = h4.get();
        let g4 = t4.read_pixels().unwrap();
        assert_eq!(t4.sample_format(), SampleFormat::Indexed(IndexedFormat::I4));
        assert_eq!((t4.width(), t4.height()), (2, 1));
        assert_eq!(g4.get_pixel(0, 0), Color::rgba(50, 180, 90, 255));
        assert_eq!(g4.get_pixel(1, 0), Color::rgba(200, 30, 210, 255));

        let h8 = imgs.load("pal_i8");
        let t8 = h8.get();
        let g8 = t8.read_pixels().unwrap();
        assert_eq!(t8.sample_format(), SampleFormat::Indexed(IndexedFormat::I8));
        assert_eq!((t8.width(), t8.height()), (4, 1));
        assert_eq!(g8.get_pixel(0, 0), Color::rgba(1, 2, 3, 255));
        assert_eq!(g8.get_pixel(1, 0), Color::rgba(40, 50, 60, 255));
        assert_eq!(g8.get_pixel(2, 0), Color::rgba(90, 100, 250, 255));
        assert_eq!(g8.get_pixel(3, 0), Color::rgba(90, 100, 250, 255));
    }

    assert!(VmRuntime::unload(&mut app.world, mod_id));
}

#[test]
fn watched_file_fallback_loads_fallback_then_reloads_from_disk() {
    let mirx_v1 = ModulePackage::new(minimal_mrvm_returning("watched_v1", 11))
        .encode_mirx()
        .unwrap();
    let mirx_v2 = ModulePackage::new(minimal_mrvm_returning("watched_v2", 22))
        .encode_mirx()
        .unwrap();

    let dir = mirui_test_support::temp::TempDir::new("mirvm-watched-file-test");
    let tmp_path = dir.join("watched.mirx");

    let mut app = App::headless(120, 80);
    app.add_plugin(ModuleResourcesPlugin::new().with_watched_file_fallback(
        "watched",
        tmp_path.clone(),
        mirx_v1,
    ));

    // File does not exist yet -> loads fallback cleanly.
    let mod_id = app
        .module("watched")
        .expect("fallback module resolves when disk file is absent")
        .id();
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
}

fn animation_mrvm() -> Vec<u8> {
    use mirui::api::NativeApi;
    use mirui_schema::{api::CallableRef, prop::PropId};
    use mirvm::format::{BlueprintOp, ExportKind};

    let mut builder = ModuleBuilder::new()
        .with_module_name("animation")
        .with_capabilities(CapabilityMask::UI_TREE.union(CapabilityMask::HOST_WRITE));
    let desc = mirui::api::Mirui::description();
    let dep = builder.add_native_dependency("mirui", desc.version, desc.fingerprint);
    let image_spawn_id = desc
        .callables()
        .find_map(|(id, c)| match c {
            CallableRef::WidgetSpawn(w) if w.name == "Image" => Some(id),
            _ => None,
        })
        .unwrap();
    let spawn_imp = builder.add_native_import(dep, image_spawn_id, 1, 1);
    let spawn_fn = builder.add_function(
        "spawn_image",
        FunctionFlags::NONE,
        1,
        1,
        2,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::NativeCall, 0, spawn_imp),
            Inst::op(Op::ReturnVal),
        ],
    );
    let token = builder.add_str("anim");
    let src = builder.add_const(Val::const_str(token));
    let size = builder.add_const(Val::dimension_px_fixed(Fixed::from_int(12)));
    let blueprint = builder.add_blueprint(vec![
        BlueprintOp::SpawnNative { fn_idx: spawn_fn },
        BlueprintOp::SetConstProp {
            prop_id: PropId::ImageSource as u16,
            const_idx: src,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Width as u16,
            const_idx: size,
        },
        BlueprintOp::SetConstProp {
            prop_id: PropId::Height as u16,
            const_idx: size,
        },
        BlueprintOp::PopWidget,
        BlueprintOp::End,
    ]);
    let panel = builder.add_function(
        "panel",
        FunctionFlags::COMPOSE,
        1,
        1,
        2,
        vec![
            Inst::new(Op::LoadLocal, 0, 0),
            Inst::new(Op::MountBlueprint, 0, blueprint),
            Inst::op(Op::ReturnVal),
        ],
    );
    builder.add_export(ExportKind::Compose, "panel", panel, 0);
    builder.encode()
}

fn animation_frames(
    layout: SampleLayout,
    first: &[u8],
    last: &[u8],
) -> mirx::frames::EncodedFrames {
    use mirx::frames::{FrameSequence, FramesEncoder};
    let sequence = FrameSequence::new(2, 1000, 40).unwrap().with_play_count(2);
    let color = if layout == SampleLayout::A8 {
        ColorDescription::NONE
    } else {
        ColorDescription::SRGB
    };
    let surface = SurfaceDescriptor::new(2, 1, layout, color).unwrap();
    let mut encoder = FramesEncoder::new(sequence, surface)
        .unwrap()
        .with_input_alignment(mirx::types::ByteAlignment::new(64).unwrap())
        .unwrap();
    encoder.push(first).unwrap();
    encoder.push_with_duration(last, 60).unwrap();
    encoder.finish().unwrap()
}

#[test]
fn frames_graft_playback_completion_reload_and_unload() {
    use mirui::surface::FramebufferAccess;
    use mirui::types::Color;
    use mirvm::BundleFrames;

    let red = [255, 0, 0, 255, 255, 0, 0, 255];
    let green = [0, 255, 0, 255, 0, 255, 0, 255];
    let encoded = animation_frames(SampleLayout::RGBA8888, &red, &green);
    let payload = encoded.payload().to_vec();
    let mut source = Document::new();
    source
        .push_frames_with_flags(&encoded, ChunkFlags::CRITICAL)
        .unwrap();
    let source = source.encode(&EncodeOptions::new()).unwrap();
    let original = Reader::open(&source).unwrap().chunks().next().unwrap();
    let view = original.frames(&PayloadLimits::EMBEDDED).unwrap().unwrap();

    let mut graft = Document::new();
    graft
        .push_frames_view_with_flags(view, original.flags())
        .unwrap();
    let graft = graft.encode(&EncodeOptions::new()).unwrap();
    let graft = Reader::open(&graft).unwrap().chunks().next().unwrap();
    assert_eq!(graft.payload(), payload);
    assert_eq!(graft.flags(), original.flags());

    let bytes = ModulePackage::new(animation_mrvm())
        .with_frames(
            "anim",
            BundleFrames::from(view).with_flags(original.flags()),
        )
        .encode_mirx()
        .unwrap();
    assert_eq!(inspect_mirx(&bytes).unwrap().bundle_asset_count, 1);
    let bundled = Reader::open(&bytes).unwrap().chunks().nth(1).unwrap();
    assert_eq!(bundled.payload(), payload);
    assert_eq!(bundled.flags(), ChunkFlags::CRITICAL);
    bundled.frames(&PayloadLimits::EMBEDDED).unwrap().unwrap();

    let mut app = App::headless(20, 20);
    app.with_widget(mirui::ui::widgets::image::view());
    let root = app.spawn_root().id();
    let manager = ResourceManager::new(
        mirui::core::cache::MaxSize::Bytes(0),
        Texture::from_static(&[0; 4], 1, 1, mirui::render::texture::ColorFormat::RGBA8888).unwrap(),
    );
    app.world.insert_resource(manager);
    let module = Module::from_mirx(Rc::from(bytes)).unwrap();
    let module_id = app.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut app.world, root, module_id, "panel", &[]).unwrap();
    fn pixel<B: FramebufferAccess>(app: &mut App<B>) -> Color {
        app.step();
        app.backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .get_pixel(2, 2)
    }
    assert_eq!(pixel(&mut app), Color::rgb(255, 0, 0));
    assert!(!app.advance_frames(39_999_999));
    {
        let texture = app
            .world
            .resource::<ResourceManager<Texture<'static>>>()
            .unwrap()
            .resolve("anim");
        let guard = texture.read_pixels().unwrap();
        assert!(!app.advance_frames(1));
        assert_eq!(guard.get_pixel(0, 0), Color::rgb(255, 0, 0));
    }
    assert!(app.advance_frames(0));
    assert_eq!(pixel(&mut app), Color::rgb(0, 255, 0));
    assert!(app.advance_frames(60_000_000));
    assert_eq!(pixel(&mut app), Color::rgb(255, 0, 0));
    assert!(app.advance_frames(100_000_000));
    assert_eq!(pixel(&mut app), Color::rgb(0, 255, 0));
    assert!(!app.advance_frames(u64::MAX));

    let replacement = ModulePackage::new(animation_mrvm())
        .with_frames(
            "anim",
            animation_frames(SampleLayout::RGBA8888, &green, &red),
        )
        .encode_mirx()
        .unwrap();
    let replacement = Module::from_mirx(Rc::from(replacement)).unwrap();
    app.reload_module(module_id, &replacement).unwrap();
    assert_eq!(pixel(&mut app), Color::rgb(0, 255, 0));
    app.add_plugin(ModuleResourcesPlugin::new());
    app.world.insert_resource(mirui::ecs::MonoClock::manual(0));
    assert_eq!(pixel(&mut app), Color::rgb(0, 255, 0));
    app.world
        .resource_mut::<mirui::ecs::MonoClock>()
        .unwrap()
        .advance_ms(40);
    assert_eq!(pixel(&mut app), Color::rgb(255, 0, 0));

    assert!(app.unload_module(module_id));
    assert!(!app.advance_frames(100_000_000));
    let images = app
        .world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap();
    assert_eq!(images.resolve("anim").width(), 1);
}

#[test]
fn frames_pack_rejects_unsupported_layout_and_shared_image_name() {
    let unsupported = animation_frames(SampleLayout::A8, &[0, 0], &[255, 255]);
    assert!(matches!(
        ModulePackage::new(animation_mrvm()).with_frames("anim", unsupported).encode_mirx(),
        Err(PackageError::InvalidFrames(name)) if name == "anim"
    ));
    let frames = animation_frames(SampleLayout::RGBA8888, &[0; 8], &[255; 8]);
    let image = FlatImageAsset::new(1, 1, ColorFormat::RGBA8888, 4, Cow::Borrowed(&[0; 4]));
    assert!(matches!(
        ModulePackage::new(animation_mrvm()).with_frames("anim", frames)
            .with_image("anim", image).encode_mirx(),
        Err(PackageError::DuplicateAsset(name)) if name == "anim"
    ));
}

#[test]
fn bundle_asset_from_mirx_grafts_zero_reencode_and_rejects_mismatched_chunks() {
    let rle_img_mirx = encoded_rle_image_mirx();
    let flat_img_mirx = flat_rgb565_image_mirx();
    let font_mirx: &'static [u8] = include_bytes!("../../../src/render/font/assets/default.mirx");
    let vec_mirx = vector_mirx();
    let frames_payload = animation_frames(SampleLayout::RGBA8888, &[0; 8], &[255; 8]);
    let mut frames_doc = Document::new();
    let fid = frames_doc
        .push_frames_view_with_flags(
            mirx::frames::FramesView::open(frames_payload.payload(), &PayloadLimits::EMBEDDED)
                .unwrap(),
            ChunkFlags::CRITICAL,
        )
        .unwrap();
    frames_doc.set_primary(fid).unwrap();
    let frames_mirx = frames_doc.encode(&EncodeOptions::default()).unwrap();

    let bundled = ModulePackage::new(minimal_mrvm("from_mirx_graft"))
        .with_image("rle", BundleImage::from_mirx(&rle_img_mirx).unwrap())
        .with_image("flat", BundleImage::from_mirx(&flat_img_mirx).unwrap())
        .with_font("mono", 8, BundleFont::from_mirx(font_mirx).unwrap())
        .with_vector("vec", BundleVector::from_mirx(&vec_mirx).unwrap())
        .with_frames(
            "anim",
            mirvm::BundleFrames::from_mirx(&frames_mirx).unwrap(),
        )
        .encode_mirx()
        .expect("encode grafted bundle via Bundle*::from_mirx");

    let reader = Reader::open(&bundled).unwrap();
    let chunks: Vec<_> = reader.chunks().collect();
    assert_eq!(chunks.len(), 6);
    assert_eq!(chunks[0].chunk_type(), ChunkType::MODULE);
    assert_eq!(chunks[1].chunk_type(), ChunkType::IMAGE);
    assert_eq!(chunks[1].flags(), ChunkFlags::CRITICAL);
    assert_eq!(chunks[2].chunk_type(), ChunkType::IMAGE);
    assert_eq!(chunks[3].chunk_type(), ChunkType::FONT);
    assert_eq!(chunks[4].chunk_type(), ChunkType::VECTOR);
    assert_eq!(chunks[4].flags(), ChunkFlags::CRITICAL);
    assert_eq!(chunks[5].chunk_type(), ChunkType::FRAMES);
    assert_eq!(chunks[5].flags(), ChunkFlags::CRITICAL);

    assert!(matches!(
        BundleFont::from_mirx(&flat_img_mirx),
        Err(PackageError::InvalidAsset(_))
    ));
    assert!(matches!(
        BundleVector::from_mirx(font_mirx),
        Err(PackageError::InvalidAsset(_))
    ));
}

#[test]
fn indexed_color_images_enforce_per_image_and_cumulative_rgba_budgets() {
    use mirvm::VmError;
    use mirvm::runtime::{MAX_BUNDLED_IMAGE_DECODED_BYTES, MAX_BUNDLED_TOTAL_IMAGE_DECODED_BYTES};

    // 1. Raw I1 image: 192x192 packed is only 4,608 B, but expands 32x to 147,456 B RGBA8888
    //    which exceeds `MAX_BUNDLED_IMAGE_DECODED_BYTES` (128 KiB).
    let i1_palette: [u8; 8] = [0, 0, 0, 255, 255, 255, 255, 255];
    let oversized_w: u16 = 192;
    let oversized_h: u16 = 192;
    assert!(
        usize::from(oversized_w) * usize::from(oversized_h) * 4 > MAX_BUNDLED_IMAGE_DECODED_BYTES
    );
    let oversized_i1_pixels = vec![0xAAu8; usize::from(oversized_w / 8) * usize::from(oversized_h)];
    let oversized_i1 = FlatImageAsset::new(
        u32::from(oversized_w),
        u32::from(oversized_h),
        ColorFormat::I1,
        u32::from(oversized_w / 8),
        Cow::Borrowed(&oversized_i1_pixels),
    )
    .with_extra(Cow::Borrowed(&i1_palette));

    let raw_i1_bundle = ModulePackage::new(minimal_mrvm("oversized_raw_i1"))
        .with_image("big_i1", oversized_i1)
        .encode_mirx()
        .expect("package oversized raw I1");
    let raw_i1_module = Module::from_mirx(Rc::from(raw_i1_bundle)).expect("open raw I1 mirx");
    let mut app = App::headless(32, 32);
    assert!(matches!(
        VmRuntime::instantiate_module(&mut app.world, &raw_i1_module),
        Err(VmError::AssetLoadFailed)
    ));

    // 2. Encoded RLE I8 image: 192x192 packed is 36,864 B (<= 128 KiB) and compresses to a tiny
    //    RLE stream, yet decoded RGBA8888 is 147,456 B (> 128 KiB) and must be rejected BEFORE
    //    decode/RGBA allocation.
    let i8_palette = vec![255u8; 256 * 4];
    let i8_samples = vec![7u8; usize::from(oversized_w) * usize::from(oversized_h)];
    let rle = Rle::new().with_element_size(1).unwrap();
    let mut rle_stream = vec![0u8; i8_samples.len() * 2];
    let rle_len = rle.encode_into(&i8_samples, &mut rle_stream).unwrap();
    let i8_surface = SurfaceDescriptor::new(
        u32::from(oversized_w),
        u32::from(oversized_h),
        SampleLayout::I8,
        ColorDescription::SRGB,
    )
    .unwrap();
    let mut i8_doc = Document::new();
    let i8_id = i8_doc
        .push_encoded_image_with_flags(
            &EncodedImageAsset::new(i8_surface, rle.record(), &rle_stream[..rle_len])
                .with_color_table(&i8_palette),
            ChunkFlags::CRITICAL,
        )
        .unwrap();
    i8_doc.set_primary(i8_id).unwrap();
    let i8_mirx = i8_doc.encode(&EncodeOptions::default()).unwrap();

    let encoded_i8_bundle = ModulePackage::new(minimal_mrvm("oversized_rle_i8"))
        .with_image("big_rle_i8", BundleImage::from_mirx(&i8_mirx).unwrap())
        .encode_mirx()
        .expect("package oversized RLE I8");
    let encoded_i8_module =
        Module::from_mirx(Rc::from(encoded_i8_bundle)).expect("open RLE I8 mirx");
    assert!(matches!(
        VmRuntime::instantiate_module(&mut app.world, &encoded_i8_module),
        Err(VmError::AssetLoadFailed)
    ));

    // 3. Cumulative bundle budget: each 160x160 I1 image is 3,200 B packed and 102,400 B RGBA
    //    (fits per-image 128 KiB limit). Five images total 512,000 B (<= 512 KiB) and succeed;
    //    a sixth pushes cumulative RGBA bytes to 614,400 B (> 512 KiB) and is rejected atomically.
    let tile_w: u16 = 160;
    let tile_h: u16 = 160;
    let tile_rgba = usize::from(tile_w) * usize::from(tile_h) * 4;
    assert!(tile_rgba <= MAX_BUNDLED_IMAGE_DECODED_BYTES);
    assert!(tile_rgba * 5 <= MAX_BUNDLED_TOTAL_IMAGE_DECODED_BYTES);
    assert!(tile_rgba * 6 > MAX_BUNDLED_TOTAL_IMAGE_DECODED_BYTES);
    let tile_pixels = vec![0x55u8; usize::from(tile_w / 8) * usize::from(tile_h)];
    let make_tile = || {
        FlatImageAsset::new(
            u32::from(tile_w),
            u32::from(tile_h),
            ColorFormat::I1,
            u32::from(tile_w / 8),
            Cow::Borrowed(&tile_pixels),
        )
        .with_extra(Cow::Borrowed(&i1_palette))
    };

    let mut pkg_ok = ModulePackage::new(minimal_mrvm("cum_ok"));
    for i in 0..5 {
        pkg_ok = pkg_ok.with_image(format!("tile_{i}"), make_tile());
    }
    let ok_bundle = pkg_ok.encode_mirx().expect("package 5 tiles");
    let ok_mod = Module::from_mirx(Rc::from(ok_bundle)).expect("open 5-tile mirx");
    let ok_id = VmRuntime::instantiate_module(&mut app.world, &ok_mod)
        .expect("5 tiles within cumulative budget must load");
    assert!(VmRuntime::unload(&mut app.world, ok_id));

    let mut pkg_over = ModulePackage::new(minimal_mrvm("cum_over"));
    for i in 0..6 {
        pkg_over = pkg_over.with_image(format!("tile_{i}"), make_tile());
    }
    let over_bundle = pkg_over.encode_mirx().expect("package 6 tiles");
    let over_mod = Module::from_mirx(Rc::from(over_bundle)).expect("open 6-tile mirx");
    assert!(matches!(
        VmRuntime::instantiate_module(&mut app.world, &over_mod),
        Err(VmError::AssetLoadFailed)
    ));
}

#[test]
fn retained_font_pins_only_its_original_package_until_the_last_handle_drops() {
    fn revision(size: u16) -> (Module, std::rc::Weak<[u8]>) {
        let font = include_bytes!("../../../src/render/font/assets/default.mirx");
        let bytes: Rc<[u8]> = ModulePackage::new(minimal_mrvm("font_owner"))
            .with_font("body", size, BundleFont::from_mirx(font).unwrap())
            .encode_mirx()
            .unwrap()
            .into();
        let weak = Rc::downgrade(&bytes);
        (Module::from_mirx(bytes).unwrap(), weak)
    }

    let mut app = App::headless(120, 80);
    let (first, old) = revision(10);
    let id = VmRuntime::instantiate_module(&mut app.world, &first).unwrap();
    drop(first);
    let font = app.world.resource::<FontManager>().unwrap().resolve("body");
    assert_eq!(font.size, 10);
    for _ in 0..4 {
        let (bad, rejected) = revision(32);
        let error = VmRuntime::activate_reload(&mut app, id, &bad, |app| {
            assert_eq!(
                app.world
                    .resource::<FontManager>()
                    .unwrap()
                    .resolve("body")
                    .size,
                32
            );
            Err::<(), _>(mirvm::VmError::DivisionByZero)
        })
        .unwrap_err();
        assert_eq!(error, mirvm::VmError::DivisionByZero);
        drop(bad);
        assert!(rejected.upgrade().is_none());
        assert_eq!(
            app.world
                .resource::<FontManager>()
                .unwrap()
                .resolve("body")
                .size,
            10
        );
    }
    let (second, current) = revision(16);
    VmRuntime::reload_module(&mut app.world, id, &second).unwrap();
    drop(second);
    assert_eq!(
        app.world
            .resource::<FontManager>()
            .unwrap()
            .resolve("body")
            .size,
        16
    );
    assert!(old.upgrade().is_some());
    assert!(VmRuntime::unload(&mut app.world, id));
    assert!(current.upgrade().is_none());
    assert!(font.raster(font.map_char('A').unwrap(), 10).is_some());
    drop(font);
    assert!(old.upgrade().is_none());
}

#[test]
fn aggregate_asset_budget_rejects_a_second_decode_before_publishing_anything() {
    use mirvm::{VmError, VmLimits};
    let pixels = vec![0x1fu8; 64 * 48 * 2];
    let image = FlatImageAsset::new(64, 48, ColorFormat::RGB565, 128, Cow::Borrowed(&pixels));
    let encoded = Document::new_flat(image)
        .unwrap()
        .encode(&EncodeOptions::default())
        .unwrap();
    let package = |both| {
        let mut pkg = ModulePackage::new(minimal_mrvm("bounded"))
            .with_image("visible", BundleImage::from_mirx(&encoded).unwrap());
        if both {
            pkg = pkg.with_image("extra", BundleImage::from_mirx(&encoded).unwrap());
        }
        Module::from_mirx(pkg.encode_mirx().unwrap()).unwrap()
    };
    let mut app = App::headless(16, 16);
    app.world
        .insert_resource(VmRuntime::new().with_vm_limits(VmLimits {
            asset_bytes: 8192,
            ..VmLimits::mcu_standard()
        }));
    let first = package(false);
    let id = VmRuntime::instantiate_module(&mut app.world, &first).unwrap();
    let current = app
        .world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap()
        .resolve("visible");
    assert_eq!(current.width(), 64);
    let oversized = package(true);
    assert!(matches!(
        VmRuntime::reload_module(&mut app.world, id, &oversized),
        Err(VmError::ResourceLimitExceeded)
    ));
    let manager = app
        .world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap();
    assert!(manager.resident("extra").is_none());
    assert!(manager.resolve("visible").ptr_eq(&current));
    VmRuntime::reload_module(&mut app.world, id, &first).unwrap();
}

#[test]
fn zero_asset_budget_accepts_code_and_denies_asset_tables_without_installing_them() {
    use mirvm::{VmError, VmLimits};
    let mut app = App::headless(16, 16);
    app.world
        .insert_resource(VmRuntime::new().with_vm_limits(VmLimits {
            asset_bytes: 0,
            ..VmLimits::mcu_standard()
        }));
    let plain = Module::from_mirx(
        ModulePackage::new(minimal_mrvm("plain"))
            .encode_mirx()
            .unwrap(),
    )
    .unwrap();
    let id = VmRuntime::instantiate_module(&mut app.world, &plain).unwrap();
    let font = include_bytes!("../../../src/render/font/assets/default.mirx");
    let with_font = Module::from_mirx(
        ModulePackage::new(minimal_mrvm("plain"))
            .with_font("body", 20, BundleFont::from_mirx(font).unwrap())
            .encode_mirx()
            .unwrap(),
    )
    .unwrap();
    assert!(matches!(
        VmRuntime::reload_module(&mut app.world, id, &with_font),
        Err(VmError::ResourceLimitExceeded)
    ));
    assert!(
        app.world
            .resource::<FontManager>()
            .unwrap()
            .resident("body")
            .is_none()
    );
}

#[test]
fn bundle_from_mirx_with_forwards_custom_payload_limits_to_reader() {
    use mirvm::BundleFrames;
    use mirx::ChunkFlags;
    use mirx::frames::{FrameEncodingSet, FrameSequence, FramesEncoder};
    use mirx::reader::PayloadLimits;

    // Exceed EMBEDDED's max_frame_records (4,096) so Reader::open rejects it at container preflight.
    let frame_count = PayloadLimits::EMBEDDED.max_frame_records() + 1;
    let surface =
        SurfaceDescriptor::new(1, 1, SampleLayout::RGB565, ColorDescription::SRGB).unwrap();
    let mut encoder =
        FramesEncoder::new(FrameSequence::new(frame_count, 1_000, 1).unwrap(), surface)
            .unwrap()
            .with_profiles(FrameEncodingSet::lossless())
            .unwrap();
    for _ in 0..frame_count {
        encoder.push(&[0x3C, 0xC3]).unwrap();
    }
    let mut doc = Document::new_with_limits(&PayloadLimits::HOST);
    let id = doc
        .push_frames_with_flags(&encoder.finish().unwrap(), ChunkFlags::CRITICAL)
        .unwrap();
    doc.set_primary(id).unwrap();
    let bytes = doc.encode(&EncodeOptions::default()).unwrap();

    assert!(
        mirx::Reader::open_for::<mirx::frames::FramesView<'_>>(
            &bytes,
            &mirx::reader::ReadOptions::new()
        )
        .is_err()
    );
    assert!(BundleFrames::from_mirx(&bytes).is_err());
    let host_frames = BundleFrames::from_mirx_with(&bytes, &PayloadLimits::HOST)
        .expect("BundleFrames::from_mirx_with must forward HOST limits to Reader");

    // ModulePackage must also honor configured HOST limits when encoding large frame counts
    // (both grafted Views and owned EncodedFrames).
    let bundled_bytes = ModulePackage::new(minimal_mrvm("host_frames"))
        .with_payload_limits(&PayloadLimits::HOST)
        .with_frames("long_anim", host_frames)
        .encode_mirx()
        .expect("ModulePackage with HOST limits packages >4096 frames cleanly");
    let report = mirvm::inspect_mirx(&bundled_bytes).expect("inspect_mirx opens HOST bundle");
    assert_eq!(report.bundle_asset_count, 1);
}

#[test]
fn hot_reload_reuses_unchanged_assets_and_preserves_rollback_and_audio_refs() {
    use mirui::app::plugins::AudioPlugin;
    use mirui::audio::{AudioBank, AudioHandle, SilentAudioSink};
    use mirvm::BundleAudio;

    static EMPTY_BANK: AudioBank = AudioBank::new(&[]);
    let mut app = App::headless(32, 32);
    app.add_plugin(AudioPlugin::new(SilentAudioSink::default(), &EMPTY_BANK));
    app.world.insert_resource(VmRuntime::new());

    let font_bytes = include_bytes!("../../../src/render/font/assets/default.mirx");
    let vec_bytes = vector_mirx();
    let img_v1_pixels = vec![0x22u8; 8 * 8 * 4];
    let img_v2_pixels = vec![0x99u8; 8 * 8 * 4];
    let pcm_samples = vec![1200i16; 400];
    let audio_payload = mirx::audio::encode_audio_payload(&pcm_samples, 1, 16_000).unwrap();

    let build_pkg = |answer: i32, pixels: &[u8]| {
        Module::from_mirx(
            ModulePackage::new(minimal_mrvm_returning("reuse_mod", answer))
                .with_font("ui_font", 16, BundleFont::from_mirx(font_bytes).unwrap())
                .with_image_rgba("hero", 8, 8, pixels)
                .with_vector("badge", BundleVector::from_mirx(&vec_bytes).unwrap())
                .with_audio(
                    "click",
                    BundleAudio::from_owned_payload(audio_payload.clone()).unwrap(),
                )
                .encode_mirx()
                .unwrap(),
        )
        .unwrap()
    };

    let v1 = build_pkg(1, &img_v1_pixels);
    let v2_same_assets = build_pkg(2, &img_v1_pixels);
    let v3_new_image = build_pkg(3, &img_v2_pixels);

    let id = VmRuntime::instantiate_module(&mut app.world, &v1).unwrap();
    drop(v1);
    let tex_h1 = app
        .world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap()
        .resident("hero")
        .unwrap();
    assert!(
        app.world
            .resource::<FontManager>()
            .unwrap()
            .resident("ui_font")
            .is_some()
    );
    assert!(
        app.world
            .resource::<AudioHandle>()
            .unwrap()
            .play_named_clip("click")
    );

    // 1. Reload with code-only edit: Texture handle must be pointer-identical
    //    (zero re-decode, same cache_revision), Font stays resident without pinning
    //    the retired module buffer, and reused Audio clip stays playable after old stage retires.
    VmRuntime::reload_module(&mut app.world, id, &v2_same_assets).unwrap();
    let tex_h2 = app
        .world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap()
        .resident("hero")
        .unwrap();
    assert!(
        tex_h1.ptr_eq(&tex_h2),
        "unchanged texture should reuse Handle"
    );
    assert_eq!(tex_h1.cache_revision, tex_h2.cache_revision);
    assert!(
        app.world
            .resource::<FontManager>()
            .unwrap()
            .resident("ui_font")
            .is_some()
    );
    assert!(
        app.world
            .resource::<AudioHandle>()
            .unwrap()
            .play_named_clip("click"),
        "reused audio clip must stay registered after old stage retires"
    );

    // 2. Failed reload (activate callback rejects): rollback must keep original handles
    //    and audio clip intact even when candidate changed the image.
    let err: Result<(), mirvm::VmError> =
        VmRuntime::activate_reload(&mut app, id, &v3_new_image, |_| {
            Err(mirvm::VmError::PermissionDenied)
        });
    assert!(err.is_err());
    let tex_after_rollback = app
        .world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap()
        .resident("hero")
        .unwrap();
    assert!(
        tex_h1.ptr_eq(&tex_after_rollback),
        "rollback must restore original texture handle"
    );
    assert!(
        app.world
            .resource::<AudioHandle>()
            .unwrap()
            .play_named_clip("click"),
        "rollback must preserve live audio clip refcount"
    );

    // 3. Reload with changed image pixels allocates a fresh Texture handle & revision,
    //    while still keeping Font resident and Audio clip reused.
    VmRuntime::reload_module(&mut app.world, id, &v3_new_image).unwrap();
    let tex_h3 = app
        .world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap()
        .resident("hero")
        .unwrap();
    assert!(
        !tex_h1.ptr_eq(&tex_h3),
        "changed image must decode fresh Handle"
    );
    assert_ne!(tex_h1.cache_revision, tex_h3.cache_revision);
    assert!(
        app.world
            .resource::<FontManager>()
            .unwrap()
            .resident("ui_font")
            .is_some()
    );
    assert!(
        app.world
            .resource::<AudioHandle>()
            .unwrap()
            .play_named_clip("click")
    );

    // 4. Same-name audio replacement + rollback + multi-module stack-top resolution.
    let pcm_samples_v2 = vec![-2400i16; 400];
    let audio_payload_v2 = mirx::audio::encode_audio_payload(&pcm_samples_v2, 1, 16_000).unwrap();
    let v4_new_audio = Module::from_mirx(
        ModulePackage::new(minimal_mrvm_returning("reuse_mod", 4))
            .with_font("ui_font", 16, BundleFont::from_mirx(font_bytes).unwrap())
            .with_image_rgba("hero", 8, 8, &img_v2_pixels)
            .with_vector("badge", BundleVector::from_mirx(&vec_bytes).unwrap())
            .with_audio(
                "click",
                BundleAudio::from_owned_payload(audio_payload_v2.clone()).unwrap(),
            )
            .encode_mirx()
            .unwrap(),
    )
    .unwrap();
    let clip_id_v1 = app
        .world
        .resource::<AudioHandle>()
        .unwrap()
        .clip_by_name("click")
        .unwrap();
    // Rollback of changed audio must restore clip_id_v1 as active top.
    let rb: Result<(), mirvm::VmError> =
        VmRuntime::activate_reload(&mut app, id, &v4_new_audio, |_| {
            Err(mirvm::VmError::PermissionDenied)
        });
    assert!(rb.is_err());
    assert_eq!(
        app.world
            .resource::<AudioHandle>()
            .unwrap()
            .clip_by_name("click"),
        Some(clip_id_v1)
    );
    // Committing changed audio installs a fresh ClipId and retires clip_id_v1 cleanly.
    VmRuntime::reload_module(&mut app.world, id, &v4_new_audio).unwrap();
    let clip_id_v2 = app
        .world
        .resource::<AudioHandle>()
        .unwrap()
        .clip_by_name("click")
        .unwrap();
    assert_ne!(clip_id_v1, clip_id_v2);
    assert!(
        app.world
            .resource::<AudioHandle>()
            .unwrap()
            .play_named_clip("click")
    );

    // 5. Multi-module 3-layer stack [M1:A, M2:B, M3:A] for Image, Font, and Audio:
    //    M3's Audio must NOT reuse buried M1's older serial (so M3 wins clip_by_name!),
    //    and unloading M3 exposes M2's B cleanly.
    let m1_mod = Module::from_mirx(
        ModulePackage::new(minimal_mrvm_returning("stack_m1", 10))
            .with_font("stack_font", 12, BundleFont::from_mirx(font_bytes).unwrap())
            .with_image_rgba("stack_img", 8, 8, &img_v1_pixels)
            .with_audio(
                "stack_sfx",
                BundleAudio::from_owned_payload(audio_payload.clone()).unwrap(),
            )
            .encode_mirx()
            .unwrap(),
    )
    .unwrap();
    let m2_mod = Module::from_mirx(
        ModulePackage::new(minimal_mrvm_returning("stack_m2", 20))
            .with_font("stack_font", 20, BundleFont::from_mirx(font_bytes).unwrap())
            .with_image_rgba("stack_img", 8, 8, &img_v2_pixels)
            .with_audio(
                "stack_sfx",
                BundleAudio::from_owned_payload(audio_payload_v2.clone()).unwrap(),
            )
            .encode_mirx()
            .unwrap(),
    )
    .unwrap();
    let m3_mod = Module::from_mirx(
        ModulePackage::new(minimal_mrvm_returning("stack_m3", 30))
            .with_font("stack_font", 12, BundleFont::from_mirx(font_bytes).unwrap())
            .with_image_rgba("stack_img", 8, 8, &img_v1_pixels)
            .with_audio(
                "stack_sfx",
                BundleAudio::from_owned_payload(audio_payload.clone()).unwrap(),
            )
            .encode_mirx()
            .unwrap(),
    )
    .unwrap();

    let m1 = VmRuntime::instantiate_module(&mut app.world, &m1_mod).unwrap();
    let m1_img = app
        .world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap()
        .resident("stack_img")
        .unwrap();
    let m1_sfx = app
        .world
        .resource::<AudioHandle>()
        .unwrap()
        .clip_by_name("stack_sfx")
        .unwrap();

    let m2 = VmRuntime::instantiate_module(&mut app.world, &m2_mod).unwrap();
    let m2_img = app
        .world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap()
        .resident("stack_img")
        .unwrap();
    let m2_sfx = app
        .world
        .resource::<AudioHandle>()
        .unwrap()
        .clip_by_name("stack_sfx")
        .unwrap();
    assert!(!m1_img.ptr_eq(&m2_img));
    assert_ne!(m1_sfx, m2_sfx);

    let m3 = VmRuntime::instantiate_module(&mut app.world, &m3_mod).unwrap();
    let m3_img = app
        .world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap()
        .resident("stack_img")
        .unwrap();
    let m3_sfx = app
        .world
        .resource::<AudioHandle>()
        .unwrap()
        .clip_by_name("stack_sfx")
        .unwrap();
    assert!(
        m3_img.ptr_eq(&m1_img),
        "M3 reuses M1's identical texture handle"
    );
    assert_ne!(
        m3_sfx, m1_sfx,
        "M3 must NOT reuse buried M1 ClipId with older serial"
    );
    assert_ne!(
        m3_sfx, m2_sfx,
        "M3's newer ClipId must win clip_by_name over M2"
    );
    assert_eq!(
        app.world
            .resource::<FontManager>()
            .unwrap()
            .resident("stack_font")
            .unwrap()
            .size,
        12
    );

    // Unloading M3 exposes M2's B (font size 20, m2_img, m2_sfx).
    assert!(VmRuntime::unload(&mut app.world, m3));
    assert!(
        app.world
            .resource::<ResourceManager<Texture<'static>>>()
            .unwrap()
            .resident("stack_img")
            .unwrap()
            .ptr_eq(&m2_img)
    );
    assert_eq!(
        app.world
            .resource::<FontManager>()
            .unwrap()
            .resident("stack_font")
            .unwrap()
            .size,
        20
    );
    assert_eq!(
        app.world
            .resource::<AudioHandle>()
            .unwrap()
            .clip_by_name("stack_sfx"),
        Some(m2_sfx)
    );
    assert!(VmRuntime::unload(&mut app.world, m2));
    assert!(VmRuntime::unload(&mut app.world, m1));

    // 6. Verify retired module SharedBytes is NOT pinned by unchanged bundled Font
    //    (so TransferService can immediately recycle the retired allocation via try_into_vec).
    let v1_bytes = ModulePackage::new(minimal_mrvm_returning("unpin_mod", 1))
        .with_font("body", 16, BundleFont::from_mirx(font_bytes).unwrap())
        .with_image_rgba("pic", 8, 8, &img_v1_pixels)
        .encode_mirx()
        .unwrap();
    let shared_v1 = mirui::core::resource::SharedBytes::from(v1_bytes);
    let m_unpin_v1 = Module::from_mirx(shared_v1.clone()).unwrap();
    let unpin_id = VmRuntime::instantiate_module(&mut app.world, &m_unpin_v1).unwrap();
    drop(m_unpin_v1);
    let m_unpin_v2 = Module::from_mirx(
        ModulePackage::new(minimal_mrvm_returning("unpin_mod", 2))
            .with_font("body", 16, BundleFont::from_mirx(font_bytes).unwrap())
            .with_image_rgba("pic", 8, 8, &img_v1_pixels)
            .encode_mirx()
            .unwrap(),
    )
    .unwrap();
    VmRuntime::reload_module(&mut app.world, unpin_id, &m_unpin_v2).unwrap();
    assert!(
        shared_v1.try_into_vec().is_ok(),
        "reloading with unchanged bundled Font + reused Image must not pin retired .mirx bytes"
    );
    assert!(VmRuntime::unload(&mut app.world, unpin_id));

    // 7. Unloading the module drops the last audio clip ref and cleans up.
    assert!(VmRuntime::unload(&mut app.world, id));
    assert!(
        !app.world
            .resource::<AudioHandle>()
            .unwrap()
            .play_named_clip("click"),
        "audio clip must unload once the last owning module unloads"
    );
}
