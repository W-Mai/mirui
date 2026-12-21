//! Layer 2 integration & CLI contract tests for `mircc` bundling & linking:
//! - Pure `.mirx` manifest + direct single-file bundling (zero `icu` dependency)
//! - Deterministic output byte equality
//! - `App::headless` mount, render, and i18n switch verification
//! - Mock `icu` CLI argument contract, `charset = "auto"`, `.mircc-cache` hit/invalidation,
//!   and explicit error diagnostics

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use mircc::pack::{PackError, PackOptions, pack_manifest};
use mirui::app::App;
use mirui::core::i18n::{I18n, Locale};
use mirui::core::resource::ResourceManager;
use mirui::render::FillRule;
use mirui::render::font::FontManager;
use mirui::render::paint::Paint;
use mirui::render::path::Path as MiruiPath;
use mirui::render::scene::SceneOp;
use mirui::render::texture::Texture;
use mirui::types::Color;
use mirui::types::{Fixed, Point, Transform};
use mirui::ui::IdMap;
use mirui::ui::widgets::Text;
use mirvm::{Module, VmRuntime, inspect_mirx};
use mirx::coding::Rle;
use mirx::document::EncodeOptions;
use mirx::image::{
    ColorDescription, ColorFormat, EncodedImageAsset, FlatImageAsset, SampleLayout,
    SurfaceDescriptor,
};
use mirx::scene::Scene;
use mirx::{ChunkFlags, Document};

static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempWorkspace {
    root: PathBuf,
}

impl TempWorkspace {
    fn new(tag: &str) -> Self {
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "mircc-pack-test-{tag}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    fn write(&self, rel: &str, bytes: &[u8]) -> PathBuf {
        let p = self.path(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&p, bytes).unwrap();
        p
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn sample_module_rs() -> &'static str {
    r#"
#[model(export)]
pub struct Hud {
    #[observe]
    pub rpm: i32,
}

#[model]
impl Hud {
    pub fn new() -> Self {
        Self { rpm: 3000 }
    }

    pub fn boost(&mut self) {
        self.rpm += 400;
    }
}

#[compose(export)]
pub fn panel(hud: model!(Hud)) {
    ui! {
        Column (id: "root_box", width: Dimension::px(180), height: Dimension::px(90)) {
            Image (id: "bg_img", src: "gauge_bg", frame: (4, 2))
            Image (id: "bolt_w", src: "bolt_icon", frame: (12, 12), color: ColorToken::Primary)
            Text (id: "title_w", font: FontToken::custom("hud_mono"), t!("hud.title"))
            Text (id: "rpm_w", text: ${ format!("RPM {}", hud.rpm()) })
        }
    }
}
"#
}

fn rle_image_mirx_bytes() -> Vec<u8> {
    let surface =
        SurfaceDescriptor::new(4, 2, SampleLayout::RGB888, ColorDescription::SRGB).unwrap();
    let samples = [
        40, 120, 240, 40, 120, 240, 40, 120, 240, 40, 120, 240, //
        10, 220, 80, 10, 220, 80, 10, 220, 80, 10, 220, 80, //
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
    doc.encode(&EncodeOptions::default()).unwrap()
}

fn flat_image_mirx_bytes() -> Vec<u8> {
    let pixels = vec![0xab; 2 * 2 * 4];
    let asset = FlatImageAsset::new(2, 2, ColorFormat::RGBA8888, 8, Cow::Borrowed(&pixels));
    Document::new_flat(asset)
        .unwrap()
        .encode(&EncodeOptions::default())
        .unwrap()
}

fn vector_mirx_bytes() -> Vec<u8> {
    let mut path = MiruiPath::new();
    path.move_to(Point::new(Fixed::ZERO, Fixed::ZERO))
        .line_to(Point::new(Fixed::from_int(12), Fixed::ZERO))
        .line_to(Point::new(Fixed::from_int(12), Fixed::from_int(12)))
        .close();
    let op: mirx::scene::SceneOp = SceneOp::FillPath {
        path,
        transform: Transform::IDENTITY,
        paint: Paint::Color(Color::rgba(255, 220, 40, 255)),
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

fn default_font_mirx_bytes() -> Vec<u8> {
    include_bytes!("../../../src/render/font/assets/default.mirx").to_vec()
}

const ANIMATION_RS: &[u8] = br#"
#[compose(export)]
pub fn panel() {
    ui! {
        Image (src: "anim", frame: (12, 12))
    }
}
"#;

fn animation_manifest(asset: &str) -> String {
    format!("[module]\nentry = \"panel.rs\"\n[assets.frames.anim]\n{asset}\n")
}

fn animation_mirx() -> Vec<u8> {
    use mirx::frames::{FrameSequence, FramesEncoder};
    let sequence = FrameSequence::new(2, 1000, 50).unwrap();
    let surface =
        SurfaceDescriptor::new(1, 1, SampleLayout::RGBA8888, ColorDescription::SRGB).unwrap();
    let mut encoder = FramesEncoder::new(sequence, surface).unwrap();
    encoder.push(&[255, 0, 0, 255]).unwrap();
    encoder.push(&[0, 255, 0, 255]).unwrap();
    let mut doc = Document::new();
    let id = doc
        .push_frames_with_flags(&encoder.finish().unwrap(), ChunkFlags::CRITICAL)
        .unwrap();
    doc.set_primary(id).unwrap();
    doc.encode(&EncodeOptions::new()).unwrap()
}

fn assert_animation_rendered(bytes: Vec<u8>) {
    use mirui::surface::FramebufferAccess;
    use mirui::types::Color;
    use mirvm::MirvmAppExt;

    assert_eq!(inspect_mirx(&bytes).unwrap().bundle_asset_count, 1);
    let module = Module::from_mirx(Rc::from(bytes)).unwrap();
    let mut app = App::headless(16, 16);
    app.with_widget(mirui::ui::widgets::image::view());
    let root = app.spawn_root().id();
    let module_id = app.load_module(&module).unwrap().id();
    VmRuntime::mount(&mut app.world, root, module_id, "panel", &[]).unwrap();
    app.step();
    assert_eq!(
        app.backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .get_pixel(2, 2),
        Color::rgb(255, 0, 0)
    );
    assert!(app.advance_frames(50_000_000));
    app.step();
    assert_eq!(
        app.backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .get_pixel(2, 2),
        Color::rgb(0, 255, 0)
    );
}

#[test]
fn frames_manifest_and_direct_cli_graft_deterministically() {
    let ws = TempWorkspace::new("frames-mirx");
    let entry = ws.write("panel.rs", ANIMATION_RS);
    let mut source = animation_mirx();
    let frames = ws.write("anim.mirx", &source);
    let manifest = ws.write(
        "mirvm.toml",
        animation_manifest("mirx = \"anim.mirx\"").as_bytes(),
    );
    let output = ws.path("packed.mirx");
    let pack = |args: &[&str]| {
        let result = Command::new(mircc_bin())
            .args(args)
            .arg("-o")
            .arg(&output)
            .arg("--no-bind")
            .env("PATH", "")
            .env_remove("MIRCC_ICU")
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        std::fs::read(&output).unwrap()
    };
    let bytes = pack(&[manifest.to_str().unwrap()]);
    assert_eq!(bytes, pack(&[manifest.to_str().unwrap()]));
    assert_eq!(
        bytes,
        pack(&[
            entry.to_str().unwrap(),
            "--frames",
            &format!("anim={}", frames.display())
        ])
    );
    fn read(bytes: &[u8]) -> mirx::ChunkRef<'_> {
        mirx::Reader::open(bytes)
            .unwrap()
            .chunks()
            .find(|c| c.chunk_type() == mirx::ChunkType::FRAMES)
            .unwrap()
    }
    assert_eq!(read(&bytes).payload(), read(&source).payload());
    assert_eq!(read(&bytes).flags(), read(&source).flags());
    assert_animation_rendered(bytes);

    let mut doc = Document::new();
    let view = read(&source)
        .frames(&mirx::reader::PayloadLimits::EMBEDDED)
        .unwrap()
        .unwrap();
    doc.push_frames_view(view).unwrap();
    doc.push_frames_view(view).unwrap();
    source = doc.encode(&EncodeOptions::new()).unwrap();
    ws.write("anim.mirx", &source);
    assert!(matches!(
        pack_manifest(&manifest, &PackOptions::default()),
        Err(PackError::AssetContainer { message, .. }) if message.contains("found 2")
    ));
}

#[cfg(unix)]
#[test]
fn mock_icu_frames_flags_cache_and_validation() {
    let ws = TempWorkspace::new("frames-mock");
    ws.write("panel.rs", ANIMATION_RS);
    ws.write("anim.gif", b"mock animation");
    let (icu_bin, log, _) = write_mock_icu(&ws, "icu frames mock");
    let settings = "src = \"anim.gif\"\nformat = \"rgba8888\"\ntimebase = 1000\ndefault_duration = 50\nplay_count = 2\nmax_delta_frames = 3\ntile = \"4x5\"\ninput_align = 32\nquality = 85";
    let manifest = ws.write("mirvm.toml", animation_manifest(settings).as_bytes());
    let options = PackOptions {
        icu_bin: Some(icu_bin),
        ..PackOptions::default()
    };
    let output = pack_manifest(&manifest, &options).unwrap();
    assert_eq!((output.icu_invocations, output.cache_hits), (1, 0));
    let logged = std::fs::read_to_string(&log).unwrap();
    assert!(logged.starts_with("encode-frames "));
    assert!(logged.contains("anim.gif -O "));
    assert!(logged.contains("/out.mirx -r --format rgba8888 --timebase 1000 --default-duration 50 --play-count 2 --max-delta-frames 3 --tile 4x5 --input-align 32 --quality 85"));
    let offline = PackOptions {
        offline: true,
        ..options.clone()
    };
    let output = pack_manifest(&manifest, &offline).unwrap();
    assert_eq!((output.icu_invocations, output.cache_hits), (0, 1));

    ws.write(
        "mirvm.toml",
        animation_manifest(&settings.replace("quality = 85", "quality = 86")).as_bytes(),
    );
    assert!(matches!(
        pack_manifest(&manifest, &offline),
        Err(PackError::OfflineCacheMiss { .. })
    ));
    assert_eq!(
        pack_manifest(&manifest, &options).unwrap().icu_invocations,
        1
    );
    ws.write("anim.gif", b"changed content");
    assert!(matches!(
        pack_manifest(&manifest, &offline),
        Err(PackError::OfflineCacheMiss { .. })
    ));
    let failure = Command::new(mircc_bin())
        .arg(&manifest)
        .arg("--icu")
        .arg(options.icu_bin.as_ref().unwrap())
        .env("MOCK_ICU_MODE", "fail")
        .output()
        .unwrap();
    assert!(!failure.status.success());
    let stderr = String::from_utf8_lossy(&failure.stderr);
    assert!(
        stderr.contains("42") && stderr.contains("simulated icu failure"),
        "{stderr}"
    );

    for asset in [
        "",
        "src = \"anim.gif\"\nmirx = \"anim.mirx\"",
        "mirx = \"anim.mirx\"\nplay_count = 0",
        "src = \"anim.gif\"\nformat = \"i1\"",
        "src = \"anim.gif\"\ntimebase = 1000001",
        "src = \"anim.gif\"\ndefault_duration = 0",
        "src = \"anim.gif\"\ntile = \"0x4\"",
        "src = \"anim.gif\"\ninput_align = 3",
        "src = \"anim.gif\"\nquality = 0",
        "src = \"anim.gif\"\nunknown = 0",
    ] {
        ws.write("mirvm.toml", animation_manifest(asset).as_bytes());
        assert!(
            matches!(
                pack_manifest(&manifest, &options),
                Err(PackError::Manifest(_))
            ),
            "{asset}"
        );
    }
}

#[test]
#[ignore = "requires a real icu binary with encode-frames via MIRCC_ICU or PATH"]
fn real_icu_two_frame_gif_pack_and_headless_render() {
    let ws = TempWorkspace::new("real-icu-frames");
    ws.write("panel.rs", ANIMATION_RS);
    let mut gif = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\xff\x00\x00\x00\xff\x00".to_vec();
    for codes in [0x44, 0x4c] {
        gif.extend_from_slice(b"\x21\xf9\x04\x04\x05\x00\x00\x00");
        gif.extend_from_slice(b"\x2c\x00\x00\x00\x00\x01\x00\x01\x00\x00");
        gif.extend_from_slice(&[2, 2, codes, 1, 0]);
    }
    gif.push(0x3b);
    ws.write("anim.gif", &gif);
    let manifest = ws.write(
        "mirvm.toml",
        animation_manifest("src = \"anim.gif\"").as_bytes(),
    );
    let output = ws.path("packed.mirx");
    let result = Command::new(mircc_bin())
        .arg(&manifest)
        .arg("-o")
        .arg(&output)
        .arg("--no-bind")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_animation_rendered(std::fs::read(output).unwrap());
}

fn mircc_bin() -> &'static str {
    env!("CARGO_BIN_EXE_mircc")
}

#[test]
fn pure_mirx_manifest_pack_is_deterministic_and_runs_in_headless_app() {
    let ws = TempWorkspace::new("pure-mirx");
    ws.write("src/module.rs", sample_module_rs().as_bytes());
    ws.write("assets/gauge_bg.mirx", &rle_image_mirx_bytes());
    ws.write("assets/bolt.mirx", &vector_mirx_bytes());
    ws.write("assets/hud_mono.mirx", &default_font_mirx_bytes());
    ws.write("i18n/en.toml", b"[hud]\ntitle = \"Telemetry EN\"\n");
    ws.write(
        "i18n/zh.json",
        r#"{"hud": {"title": "遥测中文"}}"#.as_bytes(),
    );
    let manifest_path = ws.write(
        "mirvm.toml",
        br#"
[module]
name = "telemetry_hud"
entry = "src/module.rs"
out_mirx = "dist/telemetry_hud.mirx"
out_bind = "dist/telemetry_hud.bind.rs"

[i18n]
en = "i18n/en.toml"
zh = "i18n/zh.json"

[assets.images.gauge_bg]
mirx = "assets/gauge_bg.mirx"

[assets.vectors.bolt_icon]
mirx = "assets/bolt.mirx"

[assets.fonts.hud_mono]
mirx = "assets/hud_mono.mirx"
size = 12
"#,
    );

    // Run via real `mircc` CLI binary with empty PATH to prove zero `icu` dependency.
    let status = Command::new(mircc_bin())
        .arg(&manifest_path)
        .env("PATH", "")
        .env_remove("MIRCC_ICU")
        .output()
        .expect("run mircc on manifest");
    assert!(
        status.status.success(),
        "mircc manifest build failed: {}",
        String::from_utf8_lossy(&status.stderr)
    );

    let first_mirx = std::fs::read(ws.path("dist/telemetry_hud.mirx")).unwrap();
    let first_bind = std::fs::read(ws.path("dist/telemetry_hud.bind.rs")).unwrap();

    // Run a second time via project directory (`mircc <dir>`) -> byte-for-byte deterministic output.
    let status2 = Command::new(mircc_bin())
        .arg(&ws.root)
        .env("PATH", "")
        .output()
        .expect("run mircc on project dir");
    assert!(status2.status.success());
    assert_eq!(
        first_mirx,
        std::fs::read(ws.path("dist/telemetry_hud.mirx")).unwrap()
    );
    assert_eq!(
        first_bind,
        std::fs::read(ws.path("dist/telemetry_hud.bind.rs")).unwrap()
    );

    let report = inspect_mirx(&first_mirx).expect("inspect packed mirx");
    assert_eq!(report.module_name.as_deref(), Some("telemetry_hud"));
    assert_eq!(report.bundle_asset_count, 4); // i18n + image + vector + font

    // Mount into App::headless, render, and verify assets + i18n switch.
    let mut app = App::headless(200, 100);
    app.world.insert_resource(I18n::new(Locale::EnUs));
    let root = app.spawn_root().id();
    let module = Module::from_mirx(Rc::from(first_mirx)).expect("load packed module");
    let mod_id =
        VmRuntime::instantiate_module(&mut app.world, &module).expect("instantiate packed module");
    VmRuntime::mount(&mut app.world, root, mod_id, "panel", &[]).expect("mount panel");
    app.step();

    let imgs = app
        .world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap();
    assert_eq!(imgs.load("gauge_bg").get().width(), 4);
    assert!(
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .find_vector_asset("bolt_icon")
            .is_some()
    );
    let fallback_face = app
        .world
        .resource::<FontManager>()
        .unwrap()
        .load("__missing__")
        .get()
        .face_id();
    assert_ne!(
        app.world
            .resource::<FontManager>()
            .unwrap()
            .load("hud_mono")
            .get()
            .face_id(),
        fallback_face
    );

    let title_entity = app
        .world
        .resource::<IdMap>()
        .unwrap()
        .get("title_w")
        .unwrap();
    assert_eq!(
        app.world
            .get::<Text>(title_entity)
            .unwrap()
            .resolve(app.world.resource::<I18n>()),
        "Telemetry EN"
    );
    app.world
        .resource_mut::<I18n>()
        .unwrap()
        .set_locale(Locale::ZhCn);
    assert_eq!(
        app.world
            .get::<Text>(title_entity)
            .unwrap()
            .resolve(app.world.resource::<I18n>()),
        "遥测中文"
    );
}

#[test]
fn direct_pack_cli_supports_preencoded_mirx_without_manifest() {
    let ws = TempWorkspace::new("direct-cli");
    let entry = ws.write("hud.rs", sample_module_rs().as_bytes());
    let img = ws.write("bg.mirx", &flat_image_mirx_bytes());
    let vec = ws.write("bolt.mirx", &vector_mirx_bytes());
    let font = ws.write("mono.mirx", &default_font_mirx_bytes());
    let en = ws.write("en.toml", b"[hud]\ntitle = \"Direct Mode\"\n");
    let out_mirx = ws.path("out/hud.mirx");

    let output = Command::new(mircc_bin())
        .arg(&entry)
        .arg("--image")
        .arg(format!("gauge_bg={}", img.display()))
        .arg("--vector")
        .arg(format!("bolt_icon={}", vec.display()))
        .arg("--font")
        .arg(format!("hud_mono:12={}", font.display()))
        .arg("--i18n")
        .arg(format!("en={}", en.display()))
        .arg("-o")
        .arg(&out_mirx)
        .arg("--no-bind")
        .output()
        .expect("run direct mircc bundle");
    assert!(
        output.status.success(),
        "direct pack failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(out_mirx.is_file());
    assert!(!ws.path("out/hud.bind.rs").exists());

    let report = inspect_mirx(&std::fs::read(&out_mirx).unwrap()).unwrap();
    assert_eq!(report.bundle_asset_count, 4);
}

#[cfg(unix)]
fn write_mock_icu(ws: &TempWorkspace, version: &str) -> (PathBuf, PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;

    let fixture_img = ws.write("fixtures/img.mirx", &rle_image_mirx_bytes());
    let fixture_vec = ws.write("fixtures/vec.mirx", &vector_mirx_bytes());
    let fixture_font = ws.write("fixtures/font.mirx", &default_font_mirx_bytes());
    let fixture_frames = ws.write("fixtures/frames.mirx", &animation_mirx());
    let log_file = ws.path("mock_icu.log");
    let charset_capture = ws.path("captured_charset.txt");
    let script_path = ws.path("mock_icu.sh");

    let script = format!(
        r#"#!/bin/sh
set -eu
if [ "$1" = "--version" ]; then
  echo "{version}"
  exit 0
fi
printf '%s\n' "$*" >> "{log}"
sub="$1"
shift
out_dir=""
src=""
charset_file=""
while [ $# -gt 0 ]; do
  case "$1" in
    -O) out_dir="$2"; shift 2 ;;
    --charset-file) charset_file="$2"; shift 2 ;;
    -F|--output-color-format|--mirx-coding|--mirx-quality|--output-stride-align|--dither|--size|--format|--bit-depth|--spread|--min-ppem|--max-ppem|--timebase|--default-duration|--play-count|--max-delta-frames|--tile|--input-align|--quality) shift 2 ;;
    -r|--override-output) shift ;;
    *) if [ -z "$src" ]; then src="$1"; fi; shift ;;
  esac
done

case "${{MOCK_ICU_MODE:-ok}}" in
  fail)
    echo "simulated icu failure" >&2
    exit 42
    ;;
  empty)
    exit 0
    ;;
  corrupt)
    printf 'NOT_MIRX' > "$out_dir/out.mirx"
    exit 0
    ;;
esac

if [ "$sub" = "bake-font" ]; then
  if [ -n "$charset_file" ]; then
    cp "$charset_file" "{charset_capture}"
  fi
  cp "{fixture_font}" "$out_dir/baked_font.mirx"
elif [ "$sub" = "encode-frames" ]; then
  cp "{fixture_frames}" "$out_dir"
elif [ "$sub" = "convert" ]; then
  case "$src" in
    *.svg) cp "{fixture_vec}" "$out_dir/out_vec.mirx" ;;
    *) cp "{fixture_img}" "$out_dir/out_img.mirx" ;;
  esac
fi
"#,
        version = version,
        log = log_file.display(),
        charset_capture = charset_capture.display(),
        fixture_font = fixture_font.display(),
        fixture_vec = fixture_vec.display(),
        fixture_img = fixture_img.display(),
        fixture_frames = fixture_frames.display(),
    );

    std::fs::write(&script_path, script).unwrap();
    let mut perms = std::fs::metadata(&script_path).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&script_path, perms).unwrap();
    (script_path, log_file, charset_capture)
}

#[cfg(unix)]
#[test]
fn mock_icu_contract_auto_charset_cache_hit_and_invalidation() {
    let ws = TempWorkspace::new("mock-icu");
    ws.write("src/module.rs", sample_module_rs().as_bytes());
    ws.write("assets/logo.png", b"FAKE_PNG_V1");
    ws.write("assets/bolt.svg", b"<svg/>");
    ws.write("assets/mono.ttf", b"FAKE_TTF_V1");
    ws.write("i18n/zh.toml", "hud.title = \"遥测仪\"\n".as_bytes());

    let manifest_text = r#"
[module]
name = "mock_hud"
entry = "src/module.rs"

[i18n]
zh = "i18n/zh.toml"

[assets.images.gauge_bg]
src = "assets/logo.png"
format = "rgb565"
coding = "lz4"
stride_align = 4

[assets.vectors.bolt_icon]
src = "assets/bolt.svg"

[assets.fonts.hud_mono]
src = "assets/mono.ttf"
size = 16
format = "gray"
bit_depth = 4
charset = "auto"
extra_chars = "0123456789%"
"#;
    let manifest_path = ws.write("mirvm.toml", manifest_text.as_bytes());
    let (mock_v1, log_file, charset_capture) = write_mock_icu(&ws, "icu 0.12.0");

    // 1. Cold run: invokes mock `icu` 3 times (image, vector, font)
    let opts = PackOptions {
        icu_bin: Some(mock_v1.clone()),
        ..PackOptions::default()
    };
    let out1 = pack_manifest(&manifest_path, &opts).expect("cold mock pack");
    assert_eq!(out1.icu_invocations, 3);
    assert_eq!(out1.cache_hits, 0);

    // Check CLI flags forwarded to mock `icu`
    let log = std::fs::read_to_string(&log_file).unwrap();
    assert!(log.contains("--output-color-format rgb565"));
    assert!(log.contains("--mirx-coding lz4"));
    assert!(log.contains("--output-stride-align 4"));
    assert!(log.contains("bake-font"));
    assert!(log.contains("--size 16"));
    assert!(log.contains("--format gray"));
    assert!(log.contains("--bit-depth 4"));

    // Check auto-extracted charset: sorted, deduped, includes Rust literal + ZH i18n + extra_chars
    let captured = std::fs::read_to_string(&charset_capture).unwrap();
    let chars: Vec<char> = captured.chars().collect();
    let mut sorted_dedup = chars.clone();
    sorted_dedup.sort_unstable();
    sorted_dedup.dedup();
    assert_eq!(
        chars, sorted_dedup,
        "charset must be sorted and deduplicated"
    );
    assert!(captured.contains('R') && captured.contains('P') && captured.contains('M'));
    assert!(captured.contains('遥') && captured.contains('测') && captured.contains('仪'));
    assert!(captured.contains('%') && captured.contains('9'));

    // 2. Warm run + `--offline`: 0 invocations, 3 cache hits!
    let offline_opts = PackOptions {
        icu_bin: Some(mock_v1.clone()),
        offline: true,
        ..PackOptions::default()
    };
    let out2 = pack_manifest(&manifest_path, &offline_opts).expect("warm offline pack");
    assert_eq!(out2.icu_invocations, 0);
    assert_eq!(out2.cache_hits, 3);

    // 3. Invalidation A: edit source PNG -> exactly 1 asset re-converted
    ws.write("assets/logo.png", b"FAKE_PNG_V2");
    let out3 = pack_manifest(&manifest_path, &opts).expect("source edit invalidates 1 asset");
    assert_eq!(out3.icu_invocations, 1);
    assert_eq!(out3.cache_hits, 2);

    // 4. Invalidation B: change image coding option -> 1 asset re-converted
    let manifest_v2 = manifest_text.replace("coding = \"lz4\"", "coding = \"rle\"");
    ws.write("mirvm.toml", manifest_v2.as_bytes());
    let out4 = pack_manifest(&manifest_path, &opts).expect("option edit invalidates 1 asset");
    assert_eq!(out4.icu_invocations, 1);
    assert_eq!(out4.cache_hits, 2);

    // 5. Invalidation C: change mock `icu --version` -> all 3 assets re-converted
    let (mock_v2, _, _) = write_mock_icu(&ws, "icu 0.13.0");
    let opts_v2 = PackOptions {
        icu_bin: Some(mock_v2),
        ..PackOptions::default()
    };
    let out5 = pack_manifest(&manifest_path, &opts_v2).expect("version change invalidates all 3");
    assert_eq!(out5.icu_invocations, 3);
    assert_eq!(out5.cache_hits, 0);
}

#[cfg(unix)]
#[test]
fn mock_icu_error_paths_and_manifest_validation() {
    let ws = TempWorkspace::new("errors");
    ws.write("src/module.rs", sample_module_rs().as_bytes());
    ws.write("assets/logo.png", b"FAKE_PNG");
    let manifest_path = ws.write(
        "mirvm.toml",
        br#"
[module]
entry = "src/module.rs"

[assets.images.logo]
src = "assets/logo.png"
"#,
    );

    // 1. Missing icu binary -> MissingIcu with actionable guidance
    let missing_err = pack_manifest(
        &manifest_path,
        &PackOptions {
            icu_bin: Some(Path::new("/nonexistent/path/to/icu").to_path_buf()),
            ..PackOptions::default()
        },
    )
    .unwrap_err();
    assert!(matches!(missing_err, PackError::MissingIcu));
    assert!(missing_err.to_string().contains("cargo install icu_tool"));

    // 2. Offline cold cache -> OfflineCacheMiss
    let (mock_ok, _, _) = write_mock_icu(&ws, "icu 0.12.0");
    let offline_err = pack_manifest(
        &manifest_path,
        &PackOptions {
            icu_bin: Some(mock_ok.clone()),
            offline: true,
            ..PackOptions::default()
        },
    )
    .unwrap_err();
    assert!(matches!(offline_err, PackError::OfflineCacheMiss { ref asset } if asset == "logo"));

    // 3. Mock non-zero exit -> CLI returns non-zero & propagates stderr
    let out_fail = Command::new(mircc_bin())
        .arg(&manifest_path)
        .arg("--icu")
        .arg(&mock_ok)
        .arg("--no-cache")
        .env("MOCK_ICU_MODE", "fail")
        .output()
        .unwrap();
    assert!(!out_fail.status.success());
    let stderr = String::from_utf8_lossy(&out_fail.stderr);
    assert!(stderr.contains("simulated icu failure"));

    // 4. Mock exit-0 without output -> fails cleanly instead of silent pass
    let out_empty = Command::new(mircc_bin())
        .arg(&manifest_path)
        .arg("--icu")
        .arg(&mock_ok)
        .arg("--no-cache")
        .env("MOCK_ICU_MODE", "empty")
        .output()
        .unwrap();
    assert!(!out_empty.status.success());
    assert!(String::from_utf8_lossy(&out_empty.stderr).contains("without producing a .mirx"));

    // 5. Mock outputs corrupt `.mirx` -> rejected at graft time
    let out_corrupt = Command::new(mircc_bin())
        .arg(&manifest_path)
        .arg("--icu")
        .arg(&mock_ok)
        .arg("--no-cache")
        .env("MOCK_ICU_MODE", "corrupt")
        .output()
        .unwrap();
    assert!(!out_corrupt.status.success());
    assert!(String::from_utf8_lossy(&out_corrupt.stderr).contains("invalid MIRX container"));

    // 6. Manifest validation: unknown field & mutually exclusive mirx/src
    let bad_unknown = ws.write(
        "bad_unknown.toml",
        b"[module]\nentry = \"src/module.rs\"\nunknown_key = 1\n",
    );
    assert!(matches!(
        pack_manifest(&bad_unknown, &PackOptions::default()).unwrap_err(),
        PackError::Manifest(_)
    ));

    let bad_both = ws.write(
        "bad_both.toml",
        b"[module]\nentry = \"src/module.rs\"\n[assets.images.x]\nmirx = \"a.mirx\"\nsrc = \"a.png\"\n",
    );
    assert!(matches!(
        pack_manifest(&bad_both, &PackOptions::default()).unwrap_err(),
        PackError::Manifest(_)
    ));
}

/// Minimal uncompressed RGBA PNG generator (valid IHDR + stored IDAT + IEND) for Layer 3 tests.
fn minimal_rgba_png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if (crc & 1) != 0 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    fn adler32(data: &[u8]) -> u32 {
        let (mut a, mut b) = (1u32, 0u32);
        for &byte in data {
            a = (a + u32::from(byte)) % 65_521;
            b = (b + a) % 65_521;
        }
        (b << 16) | a
    }
    fn push_chunk(out: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]) {
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(tag);
        out.extend_from_slice(payload);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }

    let mut row = Vec::with_capacity(1 + (width * 4) as usize);
    row.push(0); // filter type None
    for _ in 0..width {
        row.extend_from_slice(&rgba);
    }
    let mut raw = Vec::with_capacity(height as usize * row.len());
    for _ in 0..height {
        raw.extend_from_slice(&row);
    }
    let mut zlib = Vec::with_capacity(2 + 5 + raw.len() + 4);
    zlib.extend_from_slice(&[0x78, 0x01]); // zlib header (deflate, no dict)
    let len = raw.len() as u16;
    zlib.push(0x01); // BFINAL=1, BTYPE=00 (stored)
    zlib.extend_from_slice(&len.to_le_bytes());
    zlib.extend_from_slice(&(!len).to_le_bytes());
    zlib.extend_from_slice(&raw);
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut png = Vec::new();
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    push_chunk(&mut png, b"IHDR", &ihdr);
    push_chunk(&mut png, b"IDAT", &zlib);
    push_chunk(&mut png, b"IEND", &[]);
    png
}

/// Layer 3 end-to-end integration test against a real `W-Mai/icu` binary.
///
/// Run with:
/// `MIRCC_ICU=/path/to/icu cargo test -p mircc --test pack_cli real_icu_e2e -- --ignored --nocapture`
#[test]
#[ignore = "requires icu with convert and bake-font via MIRCC_ICU or PATH, plus a TTF font"]
fn real_icu_e2e_png_svg_ttf_pack_and_headless_render() {
    let ws = TempWorkspace::new("real-icu-e2e");
    ws.write("src/module.rs", sample_module_rs().as_bytes());
    ws.write(
        "assets/gauge_bg.png",
        &minimal_rgba_png(8, 8, [0x22, 0x99, 0xee, 0xff]),
    );
    ws.write(
        "assets/bolt.svg",
        br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16"><path d="M8 1 L3 9 H8 L7 15 L13 7 H8 Z" fill="#ffcc00"/></svg>"##,
    );
    ws.write("i18n/en.toml", b"[hud]\ntitle = \"Real ICU HUD\"\n");

    let ttf_path = std::env::var("MIRCC_TEST_TTF")
        .map(PathBuf::from)
        .ok()
        .filter(|p| p.is_file())
        .or_else(|| {
            [
                "/System/Library/Fonts/Supplemental/Arial.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            ]
            .into_iter()
            .map(PathBuf::from)
            .find(|p| p.is_file())
        })
        .expect(
            "real TTF font required (set MIRCC_TEST_TTF or run on macOS/Linux with system fonts)",
        );
    let ttf_bytes = std::fs::read(&ttf_path).expect("read test TTF");
    ws.write("assets/hud_mono.ttf", &ttf_bytes);

    let manifest = ws.write(
        "mirvm.toml",
        br#"
[module]
name = "real_icu_hud"
entry = "src/module.rs"

[i18n]
en = "i18n/en.toml"

[assets.images.gauge_bg]
src = "assets/gauge_bg.png"
format = "rgb565"
coding = "lz4"
stride_align = 4

[assets.vectors.bolt_icon]
src = "assets/bolt.svg"

[assets.fonts.hud_mono]
src = "assets/hud_mono.ttf"
size = 14
format = "gray"
bit_depth = 4
charset = "auto"
extra_chars = "0123456789 "
"#,
    );

    let out = pack_manifest(&manifest, &PackOptions::default()).expect("real icu pack");
    assert_eq!(out.icu_invocations, 3);
    assert_eq!(out.cache_hits, 0);

    // Second run hits `.mircc-cache` cleanly without invoking `icu`.
    let out2 = pack_manifest(
        &manifest,
        &PackOptions {
            offline: true,
            ..PackOptions::default()
        },
    )
    .expect("real icu warm offline pack");
    assert_eq!(out2.icu_invocations, 0);
    assert_eq!(out2.cache_hits, 3);

    let mirx_bytes = std::fs::read(&out.out_mirx).expect("read packed mirx");
    let report = inspect_mirx(&mirx_bytes).expect("inspect packed mirx");
    assert_eq!(report.bundle_asset_count, 4);

    let mut app = App::headless(200, 100);
    app.world.insert_resource(I18n::new(Locale::EnUs));
    let root = app.spawn_root().id();
    let module = Module::from_mirx(Rc::from(mirx_bytes)).expect("load real icu module");
    let mod_id = VmRuntime::instantiate_module(&mut app.world, &module)
        .expect("instantiate real icu module");
    VmRuntime::mount(&mut app.world, root, mod_id, "panel", &[]).expect("mount panel");
    app.step();

    let imgs = app
        .world
        .resource::<ResourceManager<Texture<'static>>>()
        .unwrap();
    assert_eq!(
        (
            imgs.load("gauge_bg").get().width(),
            imgs.load("gauge_bg").get().height()
        ),
        (8, 8)
    );
    assert!(
        app.world
            .resource::<VmRuntime>()
            .unwrap()
            .find_vector_asset("bolt_icon")
            .is_some()
    );
    let fallback_face = app
        .world
        .resource::<FontManager>()
        .unwrap()
        .load("__missing__")
        .get()
        .face_id();
    assert_ne!(
        app.world
            .resource::<FontManager>()
            .unwrap()
            .load("hud_mono")
            .get()
            .face_id(),
        fallback_face
    );
}

#[test]
fn native_profile_merges_verified_packages_and_bytecode_in_stable_order() {
    use mirui::api::{Mirui, NativeApi};
    use mirvm::{ModulePackage, format::ModuleBuilder};

    let ws = TempWorkspace::new("native-profile");
    let desc = Mirui::description();
    let encode = |ids: &[u16]| {
        let mut module = ModuleBuilder::new();
        let dep = module.add_native_dependency(desc.namespace, desc.version, desc.fingerprint);
        for &id in ids {
            module.add_native_import(dep, id, 0, 0);
        }
        let lang = module.add_native_dependency(mirvm::lang::NAMESPACE, 0, 0);
        module.add_native_import(lang, 0, 0, 0);
        module.encode()
    };
    let first = ws.write("one.mrvm", &encode(&[7, 2, 7]));
    let second = ws.write(
        "two.mirx",
        &ModulePackage::new(encode(&[5, 2])).encode_mirx().unwrap(),
    );
    let generate = |inputs: &[&Path], file: &str| {
        let path = ws.path(file);
        let output = Command::new(mircc_bin())
            .arg("link")
            .args(inputs)
            .arg("-o")
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        std::fs::read_to_string(path).unwrap()
    };
    let generated = generate(&[&first, &second], "src/profile.rs");
    assert_eq!(generated, generate(&[&second, &first, &first], "other.rs"));
    assert!(generated.contains(&format!("0x{:016x}", desc.fingerprint)));
    assert!(generated.contains("::mirui::api::Mirui"));
    assert!(generated.contains("[2, 5, 7]"));
    assert!(!generated.contains("lang"));
    syn::parse_str::<syn::Expr>(&generated).unwrap();

    let corrupt = ws.write("bad.mrvm", b"MRVM");
    let out = ws.path("src/profile.rs");
    let output = Command::new(mircc_bin())
        .arg("link")
        .args([&first, &corrupt])
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("bad.mrvm"));
    assert_eq!(std::fs::read_to_string(out).unwrap(), generated);
}

#[test]
fn native_profile_preserves_modules_referenced_by_an_output_alias() {
    let ws = TempWorkspace::new("native-profile-overwrite");
    let bytes = mirvm::format::ModuleBuilder::new().encode();
    let input = ws.write("module.mrvm", &bytes);
    let alias = ws.path("alias.rs");
    std::fs::hard_link(&input, &alias).unwrap();

    for dest in [&input, &alias] {
        let result = Command::new(mircc_bin())
            .arg("link")
            .arg(&input)
            .arg("--out")
            .arg(dest)
            .output()
            .unwrap();
        assert_eq!(std::fs::read(&input).unwrap(), bytes);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("overwrite input"));
    }
}

#[test]
fn inspect_generated_profile_resolves_sparse_ids_and_distinguishes_overloads() {
    use mirui::api::{CallableRef, Mirui, Mirx, NativeApi};
    use mirvm::format::ModuleBuilder;

    let ws = TempWorkspace::new("inspect-profile");
    let ui = Mirui::description();
    let scene = Mirx::description();
    let mut module = ModuleBuilder::new();
    for api in [scene, ui] {
        let dep = module.add_native_dependency(api.namespace, api.version, api.fingerprint);
        for (id, call) in api.callables() {
            let selected = match call {
                CallableRef::Method { owner, item } => {
                    matches!(owner.self_ty, mirui::api::TyRef::Named(t)
                        if (api.namespace == "mirx" && t.name == "Color" && matches!(item.name, "rgb" | "from"))
                            || (t.name == "ThemedColor" && item.name == "from"))
                }
                CallableRef::ComponentAttach(c) => c.name == "Button",
                CallableRef::EventBind(e) => e.name == "Tap",
                _ => false,
            };
            if selected {
                module.add_native_import(dep, id, 0, 0);
            }
        }
    }
    let input = ws.write("demo.mrvm", &module.encode());
    let path = ws.path("device.rs");
    let generate = Command::new(mircc_bin())
        .arg("link")
        .arg(&input)
        .arg("-o")
        .arg(&path)
        .output()
        .unwrap();
    assert!(generate.status.success(), "{generate:?}");
    let profile = std::fs::read(&path).unwrap();
    let inspect = Command::new(mircc_bin())
        .arg("inspect")
        .arg(&path)
        .output()
        .unwrap();
    assert!(inspect.status.success(), "{inspect:?}");
    let report = String::from_utf8(inspect.stdout).unwrap();
    for api in [ui, scene] {
        assert!(report.contains(&format!("0x{:016x}", api.fingerprint)));
        assert!(report.contains(&format!("/{} calls", api.callable_count())));
    }
    for label in [
        "ThemedColor::from(Color)",
        "ThemedColor::from(ColorToken)",
        "Color::rgb(u8, u8, u8)",
        "mirui::Color::from(Color)",
        "Color::from(mirui::Color)",
        "component attach",
        "Button",
        "event bind",
        "Tap",
    ] {
        assert!(report.contains(label), "{label} missing from {report}");
    }
    let rgb = scene
        .callables()
        .find_map(|(id, call)| match call {
            CallableRef::Method { item, .. } if item.name == "rgb" => Some(id),
            _ => None,
        })
        .unwrap();
    assert!(
        report
            .lines()
            .any(|line| line.contains(&format!("mirx#{rgb} ")) && line.contains("Color::rgb"))
    );
    assert_eq!(std::fs::read(&path).unwrap(), profile);

    let inspect_json = Command::new(mircc_bin())
        .args(["inspect", "--json"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(inspect_json.status.success(), "{inspect_json:?}");
    let parsed: serde_json::Value = serde_json::from_slice(&inspect_json.stdout).unwrap();
    assert_eq!(parsed["kind"], "native_profile");
    assert_eq!(parsed["namespaces"].as_array().unwrap().len(), 2);
}

#[test]
fn cli_check_strip_previews_completions_and_inspect_json() {
    let ws = TempWorkspace::new("cli-unified");
    let src = ws.write(
        "src/panel.rs",
        br#"
#[compose(export)]
pub fn panel() {
    ui! { Text("Hello") }
}

#[preview(name = "Card", size = (120, 60))]
pub fn card_preview() {
    ui! { Text("Preview") }
}
"#,
    );
    let manifest = ws.write(
        "mirvm.toml",
        br#"
[module]
name = "card_mod"
entry = "src/panel.rs"
strip_previews = true
"#,
    );

    // 1. `mircc --check` works on both `.rs` and `mirvm.toml` without writing outputs.
    for target in [&src, &manifest] {
        let out = Command::new(mircc_bin())
            .arg("--check")
            .arg(target)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "check failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(String::from_utf8_lossy(&out.stdout).starts_with("ok: "));
    }
    assert!(!ws.path("card_mod.mirx").exists());

    // 2. Manifest `strip_previews = true` strips #[preview] from packed output.
    let packed = ws.path("dist/card.mirx");
    let build = Command::new(mircc_bin())
        .arg(&manifest)
        .arg("-o")
        .arg(&packed)
        .arg("--no-bind")
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}",
        String::from_utf8_lossy(&build.stderr)
    );
    let inspected = Command::new(mircc_bin())
        .args(["inspect", "--json"])
        .arg(&packed)
        .output()
        .unwrap();
    assert!(inspected.status.success());
    let json: serde_json::Value = serde_json::from_slice(&inspected.stdout).unwrap();
    assert_eq!(json["kind"], "module");
    assert_eq!(json["container"], "mirx");
    assert_eq!(json["module_name"], "card_mod");

    // 3. `mircc completions zsh` emits a zsh completion script.
    let comp = Command::new(mircc_bin())
        .args(["completions", "zsh"])
        .output()
        .unwrap();
    assert!(comp.status.success());
    assert!(String::from_utf8_lossy(&comp.stdout).contains("#compdef mircc"));

    // 4. Misspelled subcommand produces an actionable hint.
    let typo = Command::new(mircc_bin()).arg("inspec").output().unwrap();
    assert!(!typo.status.success());
    assert!(String::from_utf8_lossy(&typo.stderr).contains("mircc inspect"));
}

#[test]
fn pack_validates_ext_mirx_containers_and_preview_inspects_extensions_and_meta() {
    use mirx::ChunkType;
    use mirx::extension::{Critical, Extension, Policy, Relocation, ReservedFlags};
    use mirx::meta::{Meta, MetaEntry};

    let ws = TempWorkspace::new("ext-inspect");
    ws.write(
        "src/panel.rs",
        br#"
#[compose(export)]
pub fn panel() {
    ui! { Text ("hello") }
}
"#,
    );

    // 1. Corrupt `[assets.ext.*]` payload must be rejected during pack.
    ws.write("assets/bad.mirx", b"NOT_A_MIRX_CONTAINER");
    let bad_manifest = ws.write(
        "bad.toml",
        br#"
[module]
entry = "src/panel.rs"

[assets.ext.broken]
kind = "sprite-stack"
mirx = "assets/bad.mirx"
"#,
    );
    let err = pack_manifest(&bad_manifest, &PackOptions::default()).unwrap_err();
    assert!(
        matches!(err, PackError::AssetContainer { ref asset, .. } if asset == "broken"),
        "expected AssetContainer error for corrupt ext mirx, got {err:?}"
    );

    // 2. Build a composite `.mirx` with IMAGE + META + SSTK (sprite-stack) + custom CRITICAL chunk.
    let mut doc = Document::new();
    let pixels = vec![0xFFu8; 4 * 2 * 4];
    let img_id = doc
        .push_image(&FlatImageAsset::new(
            4,
            2,
            ColorFormat::RGBA8888,
            16,
            Cow::Borrowed(&pixels),
        ))
        .unwrap();
    doc.set_primary(img_id).unwrap();

    let mut meta = Meta::new();
    meta.push(MetaEntry::text("author", "mirui-team")).unwrap();
    doc.push_meta(&meta).unwrap();

    // Valid 24-byte SSTK v1 header (canvas 2x2, 2 layers, pivot (1.0, 1.0), spacing 1.0) + 2*16B records.
    let mut sstk = Vec::new();
    sstk.extend_from_slice(b"SSTK");
    sstk.extend_from_slice(&1u16.to_le_bytes());
    sstk.extend_from_slice(&2u16.to_le_bytes());
    sstk.extend_from_slice(&2u16.to_le_bytes());
    sstk.extend_from_slice(&2u16.to_le_bytes());
    sstk.extend_from_slice(&256i32.to_le_bytes());
    sstk.extend_from_slice(&256i32.to_le_bytes());
    sstk.extend_from_slice(&256i32.to_le_bytes());
    sstk.resize(24 + 32, 0);
    doc.push_extension(
        Extension::borrowed(ChunkType::from_tag(*b"SS").unwrap(), &sstk)
            .with_policy(Policy::infer().with_relocation(Relocation::AssumeRelocatable)),
    )
    .unwrap();

    let crit_custom = ChunkType::new(0x9001).unwrap();
    doc.push_extension(
        Extension::borrowed(crit_custom, b"custom-critical")
            .with_flags(ChunkFlags::CRITICAL)
            .with_policy(Policy {
                relocation: Relocation::AssumeRelocatable,
                critical_semantics: Critical::AssumeCriticalUnderstood,
                reserved_flag_bits: ReservedFlags::Reject,
            }),
    )
    .unwrap();
    let composite = doc.encode(&EncodeOptions::new()).unwrap();
    let composite_path = ws.write("assets/ship.mirx", &composite);

    // 3. Valid `[assets.ext.*]` packs cleanly with `profile = "host"`.
    let good_manifest = ws.write(
        "good.toml",
        br#"
[module]
entry = "src/panel.rs"
profile = "host"

[assets.ext.ship]
kind = "sprite-stack"
mirx = "assets/ship.mirx"
"#,
    );
    let packed = pack_manifest(
        &good_manifest,
        &PackOptions {
            out_mirx: Some(ws.path("dist/ship_mod.mirx")),
            no_bind: true,
            ..PackOptions::default()
        },
    )
    .expect("valid ext mirx packs cleanly");
    assert_eq!(packed.asset_count, 1);

    // 4. `mircc` preview/inspector opens custom CRITICAL chunk without crashing,
    //    decodes META entries, and runs the built-in `SpriteStackInspector`.
    let chunks = mircc::preview::inspect_mirx_chunks(&composite).unwrap();
    assert_eq!(chunks.len(), 4);
    assert_eq!(
        chunks[1].meta_entries,
        vec![("author".into(), "mirui-team".into())]
    );
    let sstk_ext = chunks[2]
        .extension
        .as_ref()
        .expect("SpriteStackInspector must recognize SSTK");
    assert_eq!(sstk_ext.name, "sprite-stack");
    assert_eq!(sstk_ext.badge, "SSTK");
    assert!(sstk_ext.summary.contains("2×2"));
    assert!(sstk_ext.summary.contains("2 layers"));
    assert!(chunks[3].critical);
    assert_eq!(chunks[3].type_label, "0x9001");

    let assets = mircc::preview::assets::list_mirx_assets(&composite).unwrap();
    assert_eq!(assets.len(), 4);
    assert_eq!(assets[1].kind, mircc::preview::AssetKind::Meta);
    assert_eq!(assets[2].kind, mircc::preview::AssetKind::Extension);
    assert!(assets[3].critical);

    // 5. CLI `mircc inspect --json` prints all chunks, META, and sprite-stack fields.
    let inspected = Command::new(mircc_bin())
        .args(["inspect", "--json"])
        .arg(&composite_path)
        .output()
        .unwrap();
    assert!(
        inspected.status.success(),
        "{}",
        String::from_utf8_lossy(&inspected.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&inspected.stdout).unwrap();
    assert_eq!(json["chunk_count"], 4);
    assert_eq!(json["chunks"][1]["meta"]["author"], "mirui-team");
    assert_eq!(json["chunks"][2]["extension"]["name"], "sprite-stack");
    assert_eq!(json["chunks"][3]["critical"], true);
}
