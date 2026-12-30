use std::path::PathBuf;
use std::process::Command;

use mircc::preview::{PreviewColorFormat, PreviewConfig, PreviewSession, PreviewTheme};

use mirui_test_support::png::assert_valid_png_file as assert_valid_png;
use mirui_test_support::temp::TempDir;

fn mircc_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_mircc"))
}

fn temp_dir(name: &str) -> TempDir {
    TempDir::new(&format!("mircc-preview-test-{name}"))
}

const SAMPLE_PREVIEW_RS: &str = r#"
use mirui::prelude::*;

#[model]
pub struct Counter {
    pub count: i32,
}

#[preview(name = "Counter · Dark", size = (240, 140), theme = "dark")]
#[preview(name = "Counter · Light Wide", size = (320, 160), theme = "light", locale = "en-US")]
pub fn counter_preview(c: model!(Counter)) -> Entity {
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            padding: 14,
            gap: 8,
            bg_color: ColorToken::Surface
        ) {
            Text (id: "title", "Preview Demo", font_size: 16, text_color: ColorToken::OnSurface)
            Text (id: "count", format!("Count: {}", c.count), text_color: ColorToken::Primary)
        }
    }
}
"#;

#[test]
fn preview_list_and_headless_snapshots_cover_variants_and_rgb565() {
    let dir = temp_dir("variants");
    let src = dir.join("counter.rs");
    std::fs::write(&src, SAMPLE_PREVIEW_RS).unwrap();

    // 1. `mircc preview --list --json` replaces old `mircc previews`
    let list_out = Command::new(mircc_bin())
        .args(["preview", "--list", "--json"])
        .arg(&src)
        .output()
        .expect("run mircc preview --list");
    assert!(
        list_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&list_out.stderr)
    );
    let json_str = String::from_utf8(list_out.stdout).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&json_str).expect("valid JSON");
    assert_eq!(parsed.as_array().unwrap().len(), 2);
    assert_eq!(parsed[0]["name"], "Counter · Dark");
    assert_eq!(parsed[1]["name"], "Counter · Light Wide");

    // 2. Default entry (RGBA8888) snapshot
    let png_dark = dir.join("dark.png");
    let out = Command::new(mircc_bin())
        .args(["preview"])
        .arg(&src)
        .args(["--snapshot"])
        .arg(&png_dark)
        .output()
        .expect("run mircc preview --snapshot");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let bytes_dark = assert_valid_png(&png_dark);

    // 3. Second variant + RGB565 quantization simulation + --at clock advance
    let png_565 = dir.join("light_565.png");
    let out_565 = Command::new(mircc_bin())
        .args(["preview"])
        .arg(&src)
        .args([
            "--entry",
            "Counter · Light Wide",
            "--format",
            "rgb565",
            "--at",
            "120",
            "--snapshot",
        ])
        .arg(&png_565)
        .output()
        .expect("run mircc preview rgb565");
    assert!(
        out_565.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out_565.stderr)
    );
    let bytes_565 = assert_valid_png(&png_565);
    assert_ne!(bytes_dark, bytes_565, "different variants must differ");
}

#[test]
fn preview_manifest_packs_in_memory_without_polluting_directory() {
    let dir = temp_dir("manifest");
    std::fs::write(dir.join("panel.rs"), SAMPLE_PREVIEW_RS).unwrap();
    std::fs::write(
        dir.join("mirvm.toml"),
        r#"
[module]
name = "demo_panel"
entry = "panel.rs"
"#,
    )
    .unwrap();

    let out_dir = temp_dir("manifest-out");
    let out_png = out_dir.join("snap.png");
    let status = Command::new(mircc_bin())
        .args(["preview"])
        .arg(dir.path())
        .args(["--snapshot"])
        .arg(&out_png)
        .output()
        .expect("run mircc preview dir");
    assert!(
        status.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&status.stderr)
    );
    assert_valid_png(&out_png);

    // Must NOT write `.mirx`, `.mrvm`, or `.bind.rs` into the project directory!
    assert!(!dir.join("demo_panel.mirx").exists());
    assert!(!dir.join("demo_panel.bind.rs").exists());
    assert!(!dir.join("demo_panel.mrvm").exists());

    if let Some(p) = out_png.parent() {
        let _ = std::fs::remove_dir_all(p);
    }
}

#[test]
fn preview_pure_mirx_assets_font_image_vector_and_frames() {
    let dir = temp_dir("assets");

    // 1. FONT (.mirx) — reuse repo's real `ui_geist.mirx`
    let geist_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../src/gallery/demos/assets/ui_geist.mirx");
    let font_png = dir.join("font.png");
    let out_font = Command::new(mircc_bin())
        .args(["preview"])
        .arg(&geist_path)
        .args(["--size", "420x260", "--snapshot"])
        .arg(&font_png)
        .output()
        .expect("preview FONT mirx");
    assert!(
        out_font.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out_font.stderr)
    );
    assert_valid_png(&font_png);

    // 2. IMAGE (.mirx)
    let img_mirx = dir.join("swatch.mirx");
    let mut doc = mirx::Document::new();
    let mut rgba = vec![0u8; 16 * 16 * 4];
    for (i, px) in rgba.chunks_exact_mut(4).enumerate() {
        px.copy_from_slice(&[((i % 16) * 16) as u8, ((i / 16) * 16) as u8, 220, 255]);
    }
    let asset = mirx::image::FlatImageAsset::new(
        16,
        16,
        mirx::image::ColorFormat::RGBA8888,
        16 * 4,
        std::borrow::Cow::Borrowed(&rgba),
    );
    doc.push_image(&asset).unwrap();
    std::fs::write(
        &img_mirx,
        doc.encode(&mirx::document::EncodeOptions::default())
            .unwrap(),
    )
    .unwrap();

    let img_png = dir.join("image.png");
    let out_img = Command::new(mircc_bin())
        .args(["preview"])
        .arg(&img_mirx)
        .args(["--size", "200x160", "--snapshot"])
        .arg(&img_png)
        .output()
        .expect("preview IMAGE mirx");
    assert!(
        out_img.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out_img.stderr)
    );
    assert_valid_png(&img_png);

    // 3. FRAMES (.mirx) — verify --at 0 vs --at 200 produce distinct rendered frames
    let frames_mirx = dir.join("anim.mirx");
    let f_surface = mirx::image::SurfaceDescriptor::new(
        16,
        16,
        mirx::image::SampleLayout::RGBA8888,
        mirx::image::ColorDescription::SRGB,
    )
    .unwrap();
    let seq = mirx::frames::FrameSequence::new(2, 1000, 150)
        .unwrap()
        .with_play_count(0);
    let mut enc = mirx::frames::FramesEncoder::new(seq, f_surface)
        .unwrap()
        .without_tiles()
        .unwrap();
    let mut f0 = vec![0u8; 16 * 16 * 4];
    for px in f0.chunks_exact_mut(4) {
        px.copy_from_slice(&[240, 40, 40, 255]);
    }
    let mut f1 = vec![0u8; 16 * 16 * 4];
    for px in f1.chunks_exact_mut(4) {
        px.copy_from_slice(&[40, 220, 90, 255]);
    }
    enc.push(&f0).unwrap();
    enc.push(&f1).unwrap();
    let encoded_frames = enc.finish().unwrap();
    let mut f_doc = mirx::Document::new();
    f_doc.push_frames(&encoded_frames).unwrap();
    std::fs::write(
        &frames_mirx,
        f_doc
            .encode(&mirx::document::EncodeOptions::default())
            .unwrap(),
    )
    .unwrap();

    let frame0_png = dir.join("frame0.png");
    let frame1_png = dir.join("frame1.png");
    let out_f0 = Command::new(mircc_bin())
        .args(["preview"])
        .arg(&frames_mirx)
        .args(["--size", "200x160", "--at", "0", "--snapshot"])
        .arg(&frame0_png)
        .output()
        .unwrap();
    assert!(
        out_f0.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out_f0.stderr)
    );
    let out_f1 = Command::new(mircc_bin())
        .args(["preview"])
        .arg(&frames_mirx)
        .args(["--size", "200x160", "--at", "200", "--snapshot"])
        .arg(&frame1_png)
        .output()
        .unwrap();
    assert!(
        out_f1.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out_f1.stderr)
    );
    let b0 = assert_valid_png(&frame0_png);
    let b1 = assert_valid_png(&frame1_png);
    assert_ne!(
        b0, b1,
        "FRAMES --at 0 and --at 200 should render different frames"
    );

    // 4. VECTOR (.mirx)
    let vec_mirx = dir.join("icon.mirx");
    let mut scene = mirui::render::scene::Scene::new();
    scene.push(mirui::render::scene::SceneOp::FillRect {
        area: mirui::types::Rect::new(4, 4, 40, 40),
        transform: mirui::types::Transform::IDENTITY,
        quad: None,
        color: mirui::types::Color::rgb(64, 180, 255),
        radius: mirui::types::Fixed::from_int(8),
        opa: 255,
    });
    let v_bytes = scene.encode().unwrap();
    let v_view =
        mirx::scene::VectorView::open(&v_bytes, &mirx::reader::PayloadLimits::HOST).unwrap();
    let mut v_doc = mirx::Document::new();
    v_doc.push_vector_view(v_view).unwrap();
    std::fs::write(
        &vec_mirx,
        v_doc
            .encode(&mirx::document::EncodeOptions::default())
            .unwrap(),
    )
    .unwrap();
    let vec_png = dir.join("vector.png");
    let out_vec = Command::new(mircc_bin())
        .args(["preview"])
        .arg(&vec_mirx)
        .args(["--size", "200x160", "--snapshot"])
        .arg(&vec_png)
        .output()
        .unwrap();
    assert!(
        out_vec.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out_vec.stderr)
    );
    assert_valid_png(&vec_png);

    // 5. Multi-asset `.mirx` pack: CLI `--list`, `inspect`, Contact Sheet overview,
    //    aspect-safe zoom/backdrop/pixel-grid, and clean native-resolution PNG export.
    let pack_mirx = dir.join("pack.mirx");
    let mut pack = mirx::Document::new();
    let img_a = mirx::image::FlatImageAsset::new(
        16,
        16,
        mirx::image::ColorFormat::RGBA8888,
        16 * 4,
        std::borrow::Cow::Borrowed(&rgba),
    );
    let tall_rgba = vec![0x88u8; 8 * 32 * 4];
    let img_b = mirx::image::FlatImageAsset::new(
        8,
        32,
        mirx::image::ColorFormat::RGBA8888,
        8 * 4,
        std::borrow::Cow::Borrowed(&tall_rgba),
    );
    pack.push_image(&img_a).unwrap();
    pack.push_image(&img_b).unwrap();
    std::fs::write(
        &pack_mirx,
        pack.encode(&mirx::document::EncodeOptions::default())
            .unwrap(),
    )
    .unwrap();

    let out_list = Command::new(mircc_bin())
        .args(["preview", "--list", "--json"])
        .arg(&pack_mirx)
        .output()
        .unwrap();
    assert!(out_list.status.success());
    let list_stdout = String::from_utf8_lossy(&out_list.stdout);
    assert!(list_stdout.contains("\"image_0\"") && list_stdout.contains("\"image_1\""));

    let out_inspect = Command::new(mircc_bin())
        .args(["inspect", "--json"])
        .arg(&pack_mirx)
        .output()
        .unwrap();
    assert!(out_inspect.status.success());
    let inspect_stdout = String::from_utf8_lossy(&out_inspect.stdout);
    assert!(
        inspect_stdout.contains("\"mirx_assets\"") && inspect_stdout.contains("\"asset_count\": 2")
    );

    let mut session = PreviewSession::open(PreviewConfig::new(&pack_mirx)).unwrap();
    assert!(session.is_asset_mode());
    assert!(session.can_toggle_asset_overview());
    assert!(session.toggle_asset_overview().unwrap());
    assert!(session.is_asset_overview());
    session.select_asset(1).unwrap();
    assert!(!session.is_asset_overview());
    session.zoom_asset_in();
    session.cycle_asset_backdrop();
    session.set_asset_pixel_grid(true);
    let clean_png = dir.join("clean_tall.png");
    let exported_dims = session.export_interactive_snapshot(&clean_png).unwrap();
    assert_eq!(exported_dims, Some((8, 32)));
    let clean_bytes = assert_valid_png(&clean_png);
    let ihdr_w = u32::from_be_bytes([
        clean_bytes[16],
        clean_bytes[17],
        clean_bytes[18],
        clean_bytes[19],
    ]);
    let ihdr_h = u32::from_be_bytes([
        clean_bytes[20],
        clean_bytes[21],
        clean_bytes[22],
        clean_bytes[23],
    ]);
    assert_eq!((ihdr_w, ihdr_h), (8, 32));

    // Also render Asset mode through the full Studio Host Chrome (Dark frosted dock + Light hover hint).
    let asset_dump_dir = std::env::var_os("MIRCC_STUDIO_DUMP_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| dir.path().to_path_buf());
    let _ = std::fs::create_dir_all(&asset_dump_dir);
    let asset_chrome_png = asset_dump_dir.join("18-studio-asset-frosted-dock-760x480.png");
    let mut asset_session =
        PreviewSession::open_interactive(PreviewConfig::new(&pack_mirx)).unwrap();
    asset_session.resize_guest(760, 480 - mircc::preview::hud::HUD_HEIGHT as u16);
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        asset_session,
        760,
        480,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 1,
            inspector_open: true,
            ..Default::default()
        },
        &asset_chrome_png,
    )
    .expect("render asset studio chrome with frosted dock");
    assert_valid_png(&asset_chrome_png);

    // Light theme asset preview with top-left floating hover hint (`All Assets Grid [A]`).
    let asset_light_hover_png = asset_dump_dir.join("18b-studio-asset-light-hover-760x480.png");
    let mut asset_light_session = PreviewSession::open_interactive(
        PreviewConfig::new(&pack_mirx).with_theme(PreviewTheme::Light),
    )
    .unwrap();
    asset_light_session.resize_guest(760, 480 - mircc::preview::hud::HUD_HEIGHT as u16);
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        asset_light_session,
        760,
        480,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 1,
            studio_light: true,
            hover_pos: Some((32, 18)),
            ..Default::default()
        },
        &asset_light_hover_png,
    )
    .expect("render light asset studio chrome with hover hint");
    assert_valid_png(&asset_light_hover_png);
}

#[test]
fn preview_auto_stubs_custom_mrapi_and_strict_mode_rejects() {
    use mirui_schema::api::*;

    static HW_API: ApiDescription = ApiDescription {
        namespace: "device_hw",
        mount: "",
        version: 1,
        modules: &[ModuleDesc {
            path: "",
            consts: &[],
            fns: &[FnDesc {
                name: "battery_pct",
                receiver: Receiver::None,
                params: &[],
                ret: TyRef::I32,
                caps: Caps::PURE,
                is_const: false,
                erased: &[],
            }],
        }],
        ..ApiDescription::EMPTY
    }
    .sealed();

    let dir = temp_dir("mrapi-stub");
    let mrapi = dir.join("device_hw.mrapi");
    std::fs::write(&mrapi, wire::encode(&HW_API)).unwrap();

    let src = dir.join("battery.rs");
    std::fs::write(
        &src,
        r#"
use mirui::prelude::*;

#[compose(export)]
pub fn panel() -> Entity {
    let pct = device_hw::battery_pct();
    ui! {
        Column (width: Dimension::FULL, height: Dimension::FULL, padding: 12) {
            Text (format!("Battery: {pct}%"))
        }
    }
}
"#,
    )
    .unwrap();

    // Default: auto-stubs `device_hw::battery_pct()` -> returns deterministic 0
    let out_png = dir.join("stubbed.png");
    let ok = Command::new(mircc_bin())
        .args(["preview"])
        .arg(&src)
        .args(["-e"])
        .arg(&mrapi)
        .args(["--snapshot"])
        .arg(&out_png)
        .output()
        .unwrap();
    assert!(
        ok.status.success(),
        "auto-stubbed preview failed: {}",
        String::from_utf8_lossy(&ok.stderr)
    );
    assert_valid_png(&out_png);

    // Strict mode: must refuse missing host implementation
    let strict = Command::new(mircc_bin())
        .args(["preview"])
        .arg(&src)
        .args(["-e"])
        .arg(&mrapi)
        .args(["--strict-extensions", "--snapshot"])
        .arg(dir.join("strict.png"))
        .output()
        .unwrap();
    assert!(
        !strict.status.success(),
        "strict mode should fail when extension is unimplemented"
    );
}

#[test]
fn transactional_reload_preserves_previous_frame_on_compile_error() {
    let dir = temp_dir("reload");
    let src = dir.join("live.rs");
    std::fs::write(&src, SAMPLE_PREVIEW_RS).unwrap();

    let cfg = PreviewConfig::new(&src)
        .with_theme(PreviewTheme::Dark)
        .with_format(PreviewColorFormat::Rgba8888);
    let mut session = PreviewSession::open(cfg).expect("initial open");
    assert!(session.last_error().is_none());
    let (w, h, first_px) = session.guest_rgba_pixels();
    let baseline = (w, h, first_px.to_vec());

    // Break syntax on disk; reload must fail WITHOUT clobbering the live Guest frame.
    std::fs::write(&src, "use mirui::prelude::*; fn broken( { }").unwrap();
    let err = session.reload().unwrap_err();
    assert!(!err.is_empty());
    assert!(session.last_error().is_some());
    let (w2, h2, after_err_px) = session.guest_rgba_pixels();
    assert_eq!((w2, h2, after_err_px.to_vec()), baseline);

    // Fix source on disk; reload must recover and clear last_error.
    std::fs::write(&src, SAMPLE_PREVIEW_RS).unwrap();
    session.reload().expect("reload after fix");
    assert!(session.last_error().is_none());
}

#[test]
fn studio_chrome_renders_locked_hud_narrow_window_and_diagnostic_drawer() {
    let dump_dir = std::env::var_os("MIRCC_STUDIO_DUMP_DIR").map(PathBuf::from);
    let temp = temp_dir("studio-chrome");
    let out_dir = match &dump_dir {
        Some(dir) => {
            std::fs::create_dir_all(dir).expect("create dump dir");
            dir.clone()
        }
        None => temp.path().to_path_buf(),
    };

    let src = temp.join("counter.rs");
    std::fs::write(&src, SAMPLE_PREVIEW_RS).unwrap();

    // 1. Standard 800×480 Studio window in Locked 2× mode with simulated hover over floating dock button
    let cfg = PreviewConfig::new(&src)
        .with_theme(PreviewTheme::Dark)
        .with_format(PreviewColorFormat::Rgba8888);
    let session = PreviewSession::open(cfg.clone()).expect("open studio session");
    let locked_png = out_dir.join("01-studio-locked-hover-800x480.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_hover(
        session,
        800,
        480,
        2,
        false,
        Some((516, 451)),
        &locked_png,
    )
    .expect("render locked studio chrome with hover");
    assert_valid_png(&locked_png);

    // 1b. Hover over primary Snap CTA button (right end of top 36px strip)
    let session_snap_hover = PreviewSession::open(cfg.clone()).expect("open snap hover session");
    let snap_hover_png = out_dir.join("01b-studio-snap-hover-800x480.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_hover(
        session_snap_hover,
        800,
        480,
        2,
        false,
        Some((762, 18)),
        &snap_hover_png,
    )
    .expect("render snap hover studio chrome");
    assert_valid_png(&snap_hover_png);

    // 1c. Light theme with hover over floating dock button (`Play / Pause [Space]`)
    let session_light_hover = PreviewSession::open(
        PreviewConfig::new(&src)
            .with_theme(PreviewTheme::Light)
            .with_format(PreviewColorFormat::Rgba8888),
    )
    .expect("open light hover session");
    let light_hover_png = out_dir.join("01c-studio-light-hover-800x480.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        session_light_hover,
        800,
        480,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 2,
            studio_light: true,
            hover_pos: Some((516, 451)),
            ..Default::default()
        },
        &light_hover_png,
    )
    .expect("render light studio chrome with floating hover hint");
    assert_valid_png(&light_hover_png);

    // 2. Narrow 620×340 Studio window WITH hover on floating dock Free Size button:
    //    floating top-left hint must NEVER push or wrap any capsule!
    let session_narrow = PreviewSession::open(cfg.clone()).expect("open narrow session");
    let narrow_png = out_dir.join("02-studio-narrow-hover-620x340.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_hover(
        session_narrow,
        620,
        340,
        1,
        false,
        Some((168, 311)),
        &narrow_png,
    )
    .expect("render narrow studio chrome with floating hover");
    assert_valid_png(&narrow_png);

    // 3. Expanded diagnostic drawer over preserved live Guest frame
    let mut session_err = PreviewSession::open(cfg).expect("open err session");
    std::fs::write(&src, "use mirui::prelude::*; fn broken( { }").unwrap();
    assert!(session_err.reload().is_err());
    let diag_png = out_dir.join("03-studio-diag-drawer-800x520.png");
    mircc::preview::hud::render_studio_chrome_snapshot(session_err, 800, 520, 2, true, &diag_png)
        .expect("render studio diag drawer");
    assert_valid_png(&diag_png);

    // 4. Audio preset (`chimes.rs`) exercises MiruiAudio native bindings + mute toggle
    let chimes_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../docs/examples/mirvm-playground/src/presets/chimes.rs");
    if chimes_path.exists() {
        let mut audio_session =
            PreviewSession::open(PreviewConfig::new(&chimes_path)).expect("open chimes.rs");
        assert!(!audio_session.audio_muted());
        assert!(audio_session.toggle_audio_muted());
        assert!(audio_session.audio_muted());
        assert!(!audio_session.toggle_audio_muted());
        let chimes_png = out_dir.join("04-studio-chimes-700x400.png");
        mircc::preview::hud::render_studio_chrome_snapshot(
            audio_session,
            700,
            400,
            2,
            false,
            &chimes_png,
        )
        .expect("render chimes studio chrome");
        assert_valid_png(&chimes_png);
    }

    // 5. Studio Inspector Strip + Pixel Grid (4×) + Live Color Eyedropper + Hardware Presets + Rotate
    std::fs::write(&src, SAMPLE_PREVIEW_RS).unwrap();
    let mut insp_session =
        PreviewSession::open(PreviewConfig::new(&src).with_format(PreviewColorFormat::Rgb565))
            .expect("open inspector session");
    let rgba_bytes =
        usize::from(insp_session.logical_size().0) * usize::from(insp_session.logical_size().1) * 4;
    assert_eq!(insp_session.framebuffer_bytes(), rgba_bytes / 2);
    insp_session.set_locked_size(160, 80);
    assert_eq!(insp_session.logical_size(), (160, 80));
    insp_session.rotate_orientation();
    assert_eq!(insp_session.logical_size(), (80, 160));
    insp_session.rotate_orientation();
    assert_eq!(insp_session.logical_size(), (160, 80));

    let insp_png = out_dir.join("05-studio-inspector-grid-820x500.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        insp_session,
        820,
        500,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 4,
            inspector_open: true,
            pixel_grid: true,
            eyedropper_guest_pos: Some((22, 46)),
            ..Default::default()
        },
        &insp_png,
    )
    .expect("render studio inspector + pixel grid");
    assert_valid_png(&insp_png);

    // 6. Studio Shortcuts Cheatsheet + Inspector Strip
    let help_session = PreviewSession::open(PreviewConfig::new(&src)).expect("open help session");
    let help_png = out_dir.join("06-studio-shortcuts-820x540.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        help_session,
        820,
        540,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 2,
            inspector_open: true,
            help_open: true,
            ..Default::default()
        },
        &help_png,
    )
    .expect("render studio shortcuts cheatsheet");
    assert_valid_png(&help_png);

    // 7. Declarative 540ms `STAGE_MORPH` transition mid-flight (Watch 240×240 -> Handheld 320×240 @ 220ms)
    let mut spring_session =
        PreviewSession::open(PreviewConfig::new(&src)).expect("open spring session");
    spring_session.set_locked_size(240, 240);
    let spring_png = out_dir.join("07-studio-morph-midflight-900x580.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        spring_session,
        900,
        580,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 1,
            frame_kind: Some(mircc::preview::hud::StageFrameKind::Watch),
            spring_preset_to: Some((320, 240, 220)),
            ..Default::default()
        },
        &spring_png,
    )
    .expect("render studio STAGE_MORPH mid-flight");
    assert_valid_png(&spring_png);

    // 7b-7k. Hardware-agnostic chassis form factors (Dark, Light, and 4× Watch)
    for (name, kind, light, scale, win_w, win_h) in [
        (
            "07b-studio-chassis-watch-dark-900x600.png",
            mircc::preview::hud::StageFrameKind::Watch,
            false,
            1u8,
            900u16,
            600u16,
        ),
        (
            "07c-studio-chassis-handheld-dark-900x600.png",
            mircc::preview::hud::StageFrameKind::Handheld,
            false,
            1,
            900,
            600,
        ),
        (
            "07d-studio-chassis-bar-dark-900x600.png",
            mircc::preview::hud::StageFrameKind::Bar,
            false,
            1,
            900,
            600,
        ),
        (
            "07e-studio-chassis-compact-dark-900x600.png",
            mircc::preview::hud::StageFrameKind::Compact,
            false,
            2,
            900,
            600,
        ),
        (
            "07f-studio-chassis-watch-light-900x600.png",
            mircc::preview::hud::StageFrameKind::Watch,
            true,
            1,
            900,
            600,
        ),
        (
            "07g-studio-chassis-handheld-light-900x600.png",
            mircc::preview::hud::StageFrameKind::Handheld,
            true,
            1,
            900,
            600,
        ),
        (
            "07h-studio-chassis-compact-light-900x600.png",
            mircc::preview::hud::StageFrameKind::Compact,
            true,
            2,
            900,
            600,
        ),
        (
            "07i-studio-chassis-bar-light-900x600.png",
            mircc::preview::hud::StageFrameKind::Bar,
            true,
            1,
            900,
            600,
        ),
        (
            "07j-studio-chassis-free-dark-900x600.png",
            mircc::preview::hud::StageFrameKind::Free,
            false,
            1,
            900,
            600,
        ),
        (
            "07k-studio-chassis-watch-4x-light-1440x1020.png",
            mircc::preview::hud::StageFrameKind::Watch,
            true,
            4,
            1440,
            1020,
        ),
        (
            "07l-studio-chassis-compact-3x-dark-1000x760.png",
            mircc::preview::hud::StageFrameKind::Compact,
            false,
            3,
            1000,
            760,
        ),
    ] {
        let mut s = PreviewSession::open(PreviewConfig::new(&src)).expect("open chassis session");
        if light {
            s.toggle_theme();
        }
        let png = out_dir.join(name);
        mircc::preview::hud::render_studio_chrome_snapshot_with_options(
            s,
            win_w,
            win_h,
            mircc::preview::hud::StudioSnapshotOptions {
                scale,
                studio_light: light,
                frame_kind: Some(kind),
                ..Default::default()
            },
            &png,
        )
        .expect("render chassis snapshot");
        assert_valid_png(&png);
    }
}

const RICH_STUDIO_MODELS_V1: &str = r#"
use mirui::prelude::*;
use mirui::ui::widgets::{Text, TextDocument};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Pair {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, PartialEq, Eq)]
pub enum DriveMode {
    Eco,
    Boost(i32),
}

#[model]
pub struct SubCfg {
    #[observe]
    pub host: String,
    #[observe]
    pub active: bool,
}

#[model]
impl SubCfg {
    pub fn new() -> Self {
        Self {
            host: String::from("usb-0"),
            active: true,
        }
    }
}

#[model]
pub struct TaskRow {
    #[observe]
    pub title: String,
    #[observe]
    pub done: bool,
}

#[model]
impl TaskRow {
    pub fn new() -> Self {
        Self {
            title: String::from("calibrate"),
            done: false,
        }
    }
}

#[model(export)]
pub struct TelemetryModel {
    #[observe]
    pub pilot: String,
    #[observe]
    pub armed: bool,
    #[observe]
    pub rpm: i32,
    #[observe]
    pub accent: Color,
    #[observe]
    pub limit: Option<i32>,
    #[observe]
    pub mode: DriveMode,
    #[observe]
    pub origin: Pair,
    #[observe]
    pub samples: Vec<i32>,
    pub notes: model!(owned TextDocument),
    pub sub: model!(owned SubCfg),
    pub tasks: model!(owned ModelList<TaskRow>),
    pub peers: model!(owned ModelMap<String, TaskRow>),
    pub flags: model!(owned ModelSet<String>),
}

#[model]
impl TelemetryModel {
    pub fn new() -> Self {
        let mut doc = TextDocument::new();
        let _ = doc.set_capacity(64);
        let _ = doc.set_text("ready");
        Self {
            pilot: String::from("Ada"),
            armed: true,
            rpm: 4800,
            accent: Color::rgba(0x4c, 0xd6, 0x80, 0xff),
            limit: None,
            mode: DriveMode::Eco,
            origin: Pair { x: 12, y: 24 },
            samples: vec![10, 20],
            notes: doc.into(),
            sub: SubCfg::new().into(),
            tasks: ModelList::new().into(),
            peers: ModelMap::new().into(),
            flags: ModelSet::new().into(),
        }
    }
}

#[preview(name = "Cockpit · Dark", size = (240, 160), theme = "dark")]
pub fn preview_dark(m: model!(TelemetryModel)) -> Entity {
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            padding: 12,
            gap: 5,
            bg_color: ColorToken::Surface
        ) {
            Text ("COCKPIT V1", font_size: 10, text_color: ColorToken::OnSurfaceVariant)
            Text ("{}", ${ m.pilot().clone() }, font_size: 15, text_color: ColorToken::OnSurface)
            Row (gap: 8) {
                Text ("RPM {}", ${ m.rpm() }, font_size: 12, text_color: ColorToken::Primary)
                Text ("tasks:{} tags:{}", ${ m.tasks().len() }, ${ m.flags().len() }, font_size: 11, text_color: ColorToken::Secondary)
            }
            View (width: Dimension::FULL, height: 8, border_radius: 4, bg_color: ${ m.accent() })
        }
    }
}

#[preview(name = "Cockpit · Light", size = (240, 160), theme = "light")]
pub fn preview_light(m: model!(TelemetryModel)) -> Entity {
    ui! {
        Column (
            width: Dimension::FULL,
            height: Dimension::FULL,
            padding: 12,
            gap: 5,
            bg_color: ColorToken::Surface
        ) {
            Text ("DAYLIGHT", font_size: 10, text_color: ColorToken::OnSurfaceVariant)
            Text ("{}", ${ m.pilot().clone() }, font_size: 15, text_color: ColorToken::OnSurface)
            Text ("RPM {}", ${ m.rpm() }, font_size: 12, text_color: ColorToken::Primary)
        }
    }
}
"#;

#[test]
fn hot_reload_and_entry_switch_preserve_live_models_strings_and_collections() {
    use mirvm::inspect::{
        FieldPathSeg, InspectedChild, InspectedValue, ModelEditOp, ModelEditTarget, ScalarInput,
    };

    let dir = temp_dir("stateful-reload");
    let src = dir.join("cockpit.rs");
    std::fs::write(&src, RICH_STUDIO_MODELS_V1).unwrap();

    let mut session = PreviewSession::open(PreviewConfig::new(&src)).expect("open rich session");
    let roots = session.inspect_models();
    assert_eq!(
        roots.len(),
        1,
        "item-only TaskRow must not appear as a root card"
    );
    let slot = roots[0].slot;
    let generation = Some(roots[0].generation);

    // Mutate String, rpm, Color, Option(Some), Enum(Boost(95)), Vec, ModelList, ModelMap, ModelSet
    assert!(
        session
            .edit_model(
                &ModelEditTarget::field(slot, generation, 0),
                ModelEditOp::SetString("Grace Hopper".to_string()),
            )
            .unwrap()
    );
    assert!(
        session
            .edit_model(
                &ModelEditTarget::field(slot, generation, 2),
                ModelEditOp::SetScalar(ScalarInput::Signed(7200)),
            )
            .unwrap()
    );
    assert!(
        session
            .edit_model(
                &ModelEditTarget::field(slot, generation, 3),
                ModelEditOp::SetScalar(ScalarInput::Color {
                    r: 0xff,
                    g: 0x40,
                    b: 0x80,
                    a: 0xff
                }),
            )
            .unwrap()
    );
    assert!(
        session
            .edit_model(
                &ModelEditTarget::field(slot, generation, 4),
                ModelEditOp::SetOptionSome(true),
            )
            .unwrap()
    );
    assert!(
        session
            .edit_model(
                &ModelEditTarget {
                    slot,
                    generation,
                    path: vec![FieldPathSeg::Field(4), FieldPathSeg::OptionPayload],
                },
                ModelEditOp::SetScalar(ScalarInput::Signed(8500)),
            )
            .unwrap()
    );
    assert!(
        session
            .edit_model(
                &ModelEditTarget::field(slot, generation, 5),
                ModelEditOp::SetEnumVariant { disc: 1 },
            )
            .unwrap()
    );
    assert!(
        session
            .edit_model(
                &ModelEditTarget {
                    slot,
                    generation,
                    path: vec![FieldPathSeg::Field(5), FieldPathSeg::VariantField(0)],
                },
                ModelEditOp::SetScalar(ScalarInput::Signed(95)),
            )
            .unwrap()
    );
    assert!(
        session
            .edit_model(
                &ModelEditTarget::slot_only(slot, generation),
                ModelEditOp::CollectionPushDefault {
                    child_idx: 1,
                    key: None
                },
            )
            .unwrap()
    );
    assert!(
        session
            .edit_model(
                &ModelEditTarget::slot_only(slot, generation),
                ModelEditOp::CollectionPushDefault {
                    child_idx: 2,
                    key: Some("alpha".to_string())
                },
            )
            .unwrap()
    );
    assert!(
        session
            .edit_model(
                &ModelEditTarget::slot_only(slot, generation),
                ModelEditOp::CollectionPushDefault {
                    child_idx: 3,
                    key: Some("turbo".to_string())
                },
            )
            .unwrap()
    );

    // Switch to preview entry 1 (Cockpit · Light) and back: all live model mutations MUST survive!
    session.select_entry(1).expect("switch to light entry");
    session.select_entry(0).expect("switch back to dark entry");

    // Modify UI source on disk (V1 -> V2) and hot-reload: live model state MUST survive!
    let v2_src = RICH_STUDIO_MODELS_V1.replace("COCKPIT V1", "COCKPIT V2 · HOT RELOADED");
    std::fs::write(&src, &v2_src).unwrap();
    let (_, _, px_before_reload) = session.guest_rgba_pixels();
    let px_before_reload = px_before_reload.to_vec();
    session.reload().expect("state-preserving hot reload");
    let (_, _, px_after_reload) = session.guest_rgba_pixels();
    assert_ne!(
        px_before_reload, px_after_reload,
        "Guest UI must re-render new V2 layout after hot reload"
    );

    let after = session.inspect_models();
    assert_eq!(after.len(), 1);
    assert_eq!(
        after[0].fields[0].value,
        InspectedValue::String("Grace Hopper".to_string())
    );
    assert!(matches!(
        after[0].fields[2].value,
        InspectedValue::Signed { value: 7200, .. }
    ));
    assert_eq!(
        after[0].fields[3].value,
        InspectedValue::Color {
            r: 0xff,
            g: 0x40,
            b: 0x80,
            a: 0xff
        }
    );
    assert!(matches!(
        &after[0].fields[4].value,
        InspectedValue::Option { is_some: true, .. }
    ));
    assert!(matches!(
        &after[0].fields[5].value,
        InspectedValue::Enum { variant_name, .. } if variant_name == "Boost"
    ));
    assert!(
        matches!(&after[0].children[1], InspectedChild::List { items, .. } if items.len() == 1)
    );
    assert!(
        matches!(&after[0].children[2], InspectedChild::Map { entries, .. } if entries.len() == 1)
    );
    assert!(
        matches!(&after[0].children[3], InspectedChild::Set { entries, .. } if entries.len() == 1)
    );
}

#[test]
fn studio_model_inspector_renders_and_interactively_edits_all_types() {
    use mirvm::inspect::{FieldPathSeg, ModelEditOp, ModelEditTarget, ScalarInput};

    let dump_dir = std::env::var_os("MIRCC_STUDIO_DUMP_DIR").map(PathBuf::from);
    let temp = temp_dir("studio-models");
    let out_dir = match &dump_dir {
        Some(dir) => {
            std::fs::create_dir_all(dir).expect("create dump dir");
            dir.clone()
        }
        None => temp.path().to_path_buf(),
    };

    let src = temp.join("cockpit.rs");
    std::fs::write(&src, RICH_STUDIO_MODELS_V1).unwrap();

    let prepare_rich_session = || {
        let mut s = PreviewSession::open(PreviewConfig::new(&src)).expect("open rich session");
        let slot = s.inspect_models()[0].slot;
        let _ = s.edit_model(
            &ModelEditTarget::field(slot, None, 4),
            ModelEditOp::SetOptionSome(true),
        );
        let _ = s.edit_model(
            &ModelEditTarget {
                slot,
                generation: None,
                path: vec![FieldPathSeg::Field(4), FieldPathSeg::OptionPayload],
            },
            ModelEditOp::SetScalar(ScalarInput::Signed(6500)),
        );
        let _ = s.edit_model(
            &ModelEditTarget::field(slot, None, 5),
            ModelEditOp::SetEnumVariant { disc: 1 },
        );
        let _ = s.edit_model(
            &ModelEditTarget {
                slot,
                generation: None,
                path: vec![FieldPathSeg::Field(5), FieldPathSeg::VariantField(0)],
            },
            ModelEditOp::SetScalar(ScalarInput::Signed(42)),
        );
        let _ = s.edit_model(
            &ModelEditTarget::slot_only(slot, None),
            ModelEditOp::CollectionPushDefault {
                child_idx: 1,
                key: None,
            },
        );
        let _ = s.edit_model(
            &ModelEditTarget::slot_only(slot, None),
            ModelEditOp::CollectionPushDefault {
                child_idx: 2,
                key: Some("wing-1".to_string()),
            },
        );
        let _ = s.edit_model(
            &ModelEditTarget::slot_only(slot, None),
            ModelEditOp::CollectionPushDefault {
                child_idx: 3,
                key: Some("hdr".to_string()),
            },
        );
        s
    };

    // 8. Full Dark Studio with docked Live Models sidebar showing all types & collections
    let s_dark = prepare_rich_session();
    let dark_png = out_dir.join("08-studio-models-tree-dark-960x620.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        s_dark,
        960,
        620,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 2,
            models_open: true,
            inspector_open: true,
            ..Default::default()
        },
        &dark_png,
    )
    .expect("render dark studio models tree");
    assert_valid_png(&dark_png);

    // 9. Interactive UX simulation: click `pilot` String pill in the sidebar -> opens
    //    inline TextInput -> live-streams "Grace Hopper" into Guest canvas!
    let edit_png = out_dir.join("09-studio-models-inline-edit-960x620.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        PreviewSession::open(PreviewConfig::new(&src)).expect("open interactive edit session"),
        960,
        620,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 2,
            models_open: true,
            click_positions: &[(934, 122)],
            typed_text: Some("Grace Hopper"),
            submit_enter: false,
            ..Default::default()
        },
        &edit_png,
    )
    .expect("render active inline TextInput editing session");
    assert_valid_png(&edit_png);

    // 10. Scrolled bottom of Live Models sidebar showing expanded ModelList, ModelMap, and ModelSet items + `×` remove buttons
    let s_scrolled = prepare_rich_session();
    let scrolled_png = out_dir.join("10-studio-models-collections-scrolled-960x620.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        s_scrolled,
        960,
        620,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 2,
            models_open: true,
            inspector_open: true,
            wheel_scroll: Some((820, 300, -280)),
            ..Default::default()
        },
        &scrolled_png,
    )
    .expect("render scrolled collections in studio models tree");
    assert_valid_png(&scrolled_png);

    // 11. Full Light Studio theme (`studio_light: true` + Guest Light theme)
    let mut s_light = prepare_rich_session();
    s_light.select_entry(1).expect("light preview");
    let light_png = out_dir.join("11-studio-models-light-960x620.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        s_light,
        960,
        620,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 2,
            models_open: true,
            inspector_open: true,
            studio_light: true,
            ..Default::default()
        },
        &light_png,
    )
    .expect("render light studio models tree");
    assert_valid_png(&light_png);

    // 12. Narrow window (680×440) with BOTH Live Models sidebar AND Inspector strip open
    let s_narrow = prepare_rich_session();
    let narrow_png = out_dir.join("12-studio-models-narrow-680x440.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        s_narrow,
        680,
        440,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 1,
            models_open: true,
            inspector_open: true,
            ..Default::default()
        },
        &narrow_png,
    )
    .expect("render narrow studio models tree");
    assert_valid_png(&narrow_png);

    // 13. Hover unified child-model card (`sub SubCfg #0`) in Dark theme
    let hover_child_png = out_dir.join("13-studio-models-hover-child-dark-960x620.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        prepare_rich_session(),
        960,
        620,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 2,
            models_open: true,
            inspector_open: true,
            hover_pos: Some((800, 514)),
            ..Default::default()
        },
        &hover_child_png,
    )
    .expect("render hover child section card (dark)");
    assert_valid_png(&hover_child_png);

    // 14. Press unified child-model card (`sub SubCfg #0`) in Dark theme
    let press_child_png = out_dir.join("14-studio-models-press-child-dark-960x620.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        prepare_rich_session(),
        960,
        620,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 2,
            models_open: true,
            inspector_open: true,
            press_pos: Some((800, 514)),
            ..Default::default()
        },
        &press_child_png,
    )
    .expect("render press child section card (dark)");
    assert_valid_png(&press_child_png);

    // 15. Hover split collection header (`tasks List<TaskRow> [1]`) with concentric RowGhost
    let hover_coll_png = out_dir.join("15-studio-models-hover-collection-dark-960x620.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        prepare_rich_session(),
        960,
        620,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 2,
            models_open: true,
            inspector_open: true,
            wheel_scroll: Some((820, 300, -280)),
            hover_pos: Some((780, 370)),
            ..Default::default()
        },
        &hover_coll_png,
    )
    .expect("render hover split collection section (dark)");
    assert_valid_png(&hover_coll_png);

    // 16. Hover expandable value row caret label (`limit Option<i32>`)
    let hover_caret_png = out_dir.join("16-studio-models-hover-caret-dark-960x620.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        prepare_rich_session(),
        960,
        620,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 2,
            models_open: true,
            inspector_open: true,
            hover_pos: Some((760, 220)),
            ..Default::default()
        },
        &hover_caret_png,
    )
    .expect("render hover expandable value row (dark)");
    assert_valid_png(&hover_caret_png);

    // 17. Hover unified child-model card (`sub SubCfg #0`) in Light theme
    let mut s_light_hover = prepare_rich_session();
    s_light_hover.select_entry(1).expect("light preview");
    let hover_light_png = out_dir.join("17-studio-models-hover-child-light-960x620.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        s_light_hover,
        960,
        620,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 2,
            models_open: true,
            inspector_open: true,
            studio_light: true,
            hover_pos: Some((800, 514)),
            ..Default::default()
        },
        &hover_light_png,
    )
    .expect("render hover child section card (light)");
    assert_valid_png(&hover_light_png);
}

fn decode_stored_png_rgba(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    mirui_test_support::png::assert_valid_png_bytes(bytes);
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    let mut pos = 8usize;
    let mut zlib = Vec::new();
    while pos + 12 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        let kind = &bytes[pos + 4..pos + 8];
        let payload = &bytes[pos + 8..pos + 8 + len];
        if kind == b"IDAT" {
            zlib.extend_from_slice(payload);
        }
        pos += 12 + len;
    }
    assert!(zlib.len() >= 6, "IDAT zlib stream too short");
    let mut zpos = 2usize;
    let mut raw = Vec::new();
    loop {
        assert!(zpos + 5 <= zlib.len(), "truncated stored deflate block");
        let bfinal = zlib[zpos] & 1;
        let btype = (zlib[zpos] >> 1) & 3;
        assert_eq!(btype, 0, "expected uncompressed stored deflate block");
        let blen = u16::from_le_bytes([zlib[zpos + 1], zlib[zpos + 2]]) as usize;
        zpos += 5;
        raw.extend_from_slice(&zlib[zpos..zpos + blen]);
        zpos += blen;
        if bfinal != 0 {
            break;
        }
    }
    let stride = 1 + (w as usize) * 4;
    assert_eq!(raw.len(), stride * (h as usize));
    let mut rgba = Vec::with_capacity((w as usize) * (h as usize) * 4);
    for row in 0..(h as usize) {
        assert_eq!(raw[row * stride], 0, "expected None PNG filter");
        rgba.extend_from_slice(&raw[row * stride + 1..(row + 1) * stride]);
    }
    (w, h, rgba)
}

const CURVED_PHYSICAL_PREVIEW_RS: &str = r#"
use mirui::prelude::*;

#[model]
pub struct Gauge {
    pub value: i32,
}

#[preview(
    name = "Curved HiDPI",
    size = (240, 240),
    theme = "dark",
    dpr = 2.0,
    radius = 34,
    screen_insets = 1,
    format = "rgb565"
)]
#[preview(
    name = "Explicit Safe Area",
    size = (320, 180),
    theme = "light",
    dpr = 1.5,
    radius = 20,
    screen_insets = (2, 2, 2, 2),
    safe_insets = (14, 10, 14, 10),
    format = "bgra8888"
)]
pub fn curved_preview(g: model!(Gauge)) -> Entity {
    ui! {
        Column (
            id: "root",
            width: Dimension::FULL,
            height: Dimension::FULL,
            padding: 12,
            gap: 8,
            bg_color: Color::rgb(28, 42, 72)
        ) [IgnoreSafeArea::all()] {
            Column (
                id: "safe_panel",
                width: Dimension::FULL,
                grow: 1,
                padding: 10,
                gap: 6,
                border_radius: 14,
                bg_color: Color::rgb(18, 26, 44)
            ) {
                Text (id: "title", "Physical Display", font_size: 16, text_color: Color::rgb(235, 242, 255))
                Text (id: "val", format!("Gauge {}", g.value), font_size: 13, text_color: Color::rgb(104, 214, 255))
                Row (id: "chips", gap: 6) {
                    Button ("Mode", padding: 6, border_radius: 8)
                    Button ("Sync", padding: 6, border_radius: 8)
                }
            }
        }
    }
}
"#;

#[test]
fn preview_physical_display_attrs_cli_flags_and_corner_mask_opt_in() {
    let dir = temp_dir("physical-display");
    let src = dir.join("curved.rs");
    std::fs::write(&src, CURVED_PHYSICAL_PREVIEW_RS).unwrap();

    // 1. `--list --json` exposes physical display attributes declared on `#[preview(...)]`
    let list_out = Command::new(mircc_bin())
        .args(["preview", "--list", "--json"])
        .arg(&src)
        .output()
        .expect("run mircc preview --list --json");
    assert!(
        list_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&list_out.stderr)
    );
    let parsed: serde_json::Value =
        serde_json::from_slice(&list_out.stdout).expect("valid preview list json");
    assert_eq!(parsed[0]["name"], "Curved HiDPI");
    assert_eq!(parsed[0]["scale_q8"], 512);
    assert_eq!(parsed[0]["radius"], 34);
    assert_eq!(parsed[0]["screen_insets"], serde_json::json!([1, 1, 1, 1]));
    assert!(parsed[0]["safe_insets"].is_null());
    assert_eq!(parsed[0]["format"], "rgb565");

    assert_eq!(parsed[1]["name"], "Explicit Safe Area");
    assert_eq!(parsed[1]["scale_q8"], 384);
    assert_eq!(parsed[1]["radius"], 20);
    assert_eq!(
        parsed[1]["safe_insets"],
        serde_json::json!([14, 10, 14, 10])
    );
    assert_eq!(parsed[1]["format"], "bgra8888");

    // 2. Default `--snapshot` renders 2x physical resolution (480x480) with OPAQUE corners
    //    because `--mask-corners` defaults to OFF!
    let unmasked_png = dir.join("curved-unmasked.png");
    let out_unmasked = Command::new(mircc_bin())
        .args(["preview"])
        .arg(&src)
        .args(["--snapshot"])
        .arg(&unmasked_png)
        .output()
        .expect("snapshot unmasked");
    assert!(
        out_unmasked.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out_unmasked.stderr)
    );
    let (uw, uh, urgba) = decode_stored_png_rgba(&std::fs::read(&unmasked_png).unwrap());
    assert_eq!((uw, uh), (480, 480));
    assert_eq!(
        urgba[3], 255,
        "default --snapshot without --mask-corners must keep corner alpha opaque"
    );

    // 3. Opt-in `--mask-corners` sets outside-glass corners transparent (alpha == 0) while
    //    keeping center pixels opaque (alpha == 255)
    let masked_png = dir.join("curved-masked.png");
    let out_masked = Command::new(mircc_bin())
        .args(["preview"])
        .arg(&src)
        .args(["--mask-corners", "--snapshot"])
        .arg(&masked_png)
        .output()
        .expect("snapshot masked");
    assert!(
        out_masked.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out_masked.stderr)
    );
    let (mw, mh, mrgba) = decode_stored_png_rgba(&std::fs::read(&masked_png).unwrap());
    assert_eq!((mw, mh), (480, 480));
    assert_eq!(
        mrgba[3], 0,
        "opt-in --mask-corners must mask corner (0,0) transparent"
    );
    let center_idx = ((240 * 480 + 240) * 4) as usize;
    assert_eq!(
        mrgba[center_idx + 3],
        255,
        "center pixel must remain opaque under --mask-corners"
    );

    // 4. All 5 `--format` values snapshot cleanly with explicit CLI physical overrides
    for fmt in ["rgba8888", "bgra8888", "rgb888", "rgb565", "rgb565-swapped"] {
        let out_fmt = dir.join(format!("fmt-{fmt}.png"));
        let res = Command::new(mircc_bin())
            .args(["preview"])
            .arg(&src)
            .args([
                "--size",
                "160x120",
                "--dpr",
                "1.5",
                "--radius",
                "16",
                "--screen-insets",
                "2",
                "--safe-insets",
                "8,8,8,8",
                "--format",
                fmt,
                "--snapshot",
            ])
            .arg(&out_fmt)
            .output()
            .expect("snapshot format");
        assert!(
            res.status.success(),
            "format `{fmt}` failed: {}",
            String::from_utf8_lossy(&res.stderr)
        );
        let (fw, fh, _) = decode_stored_png_rgba(&std::fs::read(&out_fmt).unwrap());
        assert_eq!((fw, fh), (240, 180), "160x120 @ 1.5x must render 240x180");
    }
}

#[test]
fn studio_physical_display_popover_safe_area_xray_and_explode_3d() {
    let dump_dir = std::env::var_os("MIRCC_STUDIO_DUMP_DIR").map(PathBuf::from);
    let temp = temp_dir("studio-physical-ux");
    let out_dir = match &dump_dir {
        Some(dir) => {
            std::fs::create_dir_all(dir).expect("create dump dir");
            dir.clone()
        }
        None => temp.path().to_path_buf(),
    };

    let src = temp.join("curved.rs");
    std::fs::write(&src, CURVED_PHYSICAL_PREVIEW_RS).unwrap();

    // 18. Device & Display Popover open (Dark Studio, 960x640)
    let pop_dark = out_dir.join("18-studio-device-popover-dark-960x640.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        PreviewSession::open(PreviewConfig::new(&src)).expect("open session"),
        960,
        640,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 1,
            device_popover_open: true,
            show_safe_area: true,
            frame_kind: Some(mircc::preview::hud::StageFrameKind::Squircle),
            ..Default::default()
        },
        &pop_dark,
    )
    .expect("render device popover dark");
    assert_valid_png(&pop_dark);

    // 19. Device & Display Popover open (Light Studio, 960x640)
    let pop_light = out_dir.join("19-studio-device-popover-light-960x640.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        PreviewSession::open(PreviewConfig::new(&src)).expect("open session"),
        960,
        640,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 1,
            studio_light: true,
            device_popover_open: true,
            show_safe_area: true,
            frame_kind: Some(mircc::preview::hud::StageFrameKind::Squircle),
            ..Default::default()
        },
        &pop_light,
    )
    .expect("render device popover light");
    assert_valid_png(&pop_light);

    // 20. Watch form factor with Safe-Area Guide + 2D X-Ray overlay active
    let watch_xray = out_dir.join("20-studio-watch-safe-xray-900x600.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        PreviewSession::open(PreviewConfig::new(&src)).expect("open session"),
        900,
        600,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 1,
            show_safe_area: true,
            xray_2d: true,
            frame_kind: Some(mircc::preview::hud::StageFrameKind::Watch),
            ..Default::default()
        },
        &watch_xray,
    )
    .expect("render watch safe-area + 2d xray");
    assert_valid_png(&watch_xray);

    // 21. VRunway & HRunway form factors with Safe-Area Guide
    for (fname, kind) in [
        (
            "21a-studio-vrunway-safe-900x600.png",
            mircc::preview::hud::StageFrameKind::VRunway,
        ),
        (
            "21b-studio-hrunway-safe-900x600.png",
            mircc::preview::hud::StageFrameKind::HRunway,
        ),
    ] {
        let png = out_dir.join(fname);
        mircc::preview::hud::render_studio_chrome_snapshot_with_options(
            PreviewSession::open(PreviewConfig::new(&src)).expect("open session"),
            900,
            600,
            mircc::preview::hud::StudioSnapshotOptions {
                scale: 1,
                show_safe_area: true,
                frame_kind: Some(kind),
                ..Default::default()
            },
            &png,
        )
        .expect("render runway form factor");
        assert_valid_png(&png);
    }

    // 22. Native 3D Exploded View (Dark Studio, 960x640)
    let explode_dark = out_dir.join("22-studio-explode3d-dark-960x640.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        PreviewSession::open(PreviewConfig::new(&src)).expect("open session"),
        960,
        640,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 1,
            explode_3d: true,
            ..Default::default()
        },
        &explode_dark,
    )
    .expect("render 3D exploded view dark");
    assert_valid_png(&explode_dark);

    // 23. Native 3D Exploded View (Light Studio, 960x640)
    let explode_light = out_dir.join("23-studio-explode3d-light-960x640.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        PreviewSession::open(PreviewConfig::new(&src)).expect("open session"),
        960,
        640,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 1,
            studio_light: true,
            explode_3d: true,
            ..Default::default()
        },
        &explode_light,
    )
    .expect("render 3D exploded view light");
    assert_valid_png(&explode_light);

    // 24. Narrow 680x440 window with Device Popover open (verify no clipping/overflow)
    let narrow_pop = out_dir.join("24-studio-narrow-popover-680x440.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        PreviewSession::open(PreviewConfig::new(&src)).expect("open session"),
        680,
        440,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 1,
            device_popover_open: true,
            frame_kind: Some(mircc::preview::hud::StageFrameKind::Squircle),
            ..Default::default()
        },
        &narrow_pop,
    )
    .expect("render narrow device popover");
    assert_valid_png(&narrow_pop);
}
