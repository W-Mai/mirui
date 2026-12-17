use std::path::{Path, PathBuf};
use std::process::Command;

use mircc::preview::{PreviewColorFormat, PreviewConfig, PreviewSession, PreviewTheme};

fn mircc_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_mircc"))
}

fn temp_dir(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("mircc-preview-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

fn assert_valid_png(path: &Path) -> Vec<u8> {
    let bytes = std::fs::read(path).expect("read PNG file");
    assert!(bytes.len() > 64, "PNG too small: {} bytes", bytes.len());
    assert_eq!(
        &bytes[..8],
        &[137, 80, 78, 71, 13, 10, 26, 10],
        "missing PNG signature"
    );
    bytes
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

    let _ = std::fs::remove_dir_all(&dir);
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

    let out_png = temp_dir("manifest-out").join("snap.png");
    let status = Command::new(mircc_bin())
        .args(["preview"])
        .arg(&dir)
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

    let _ = std::fs::remove_dir_all(&dir);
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
    let asset = mirx::image::ImageAsset::new(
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
    f_doc.push_frames(encoded_frames).unwrap();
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

    let _ = std::fs::remove_dir_all(&dir);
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

    let _ = std::fs::remove_dir_all(&dir);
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

    let _ = std::fs::remove_dir_all(&dir);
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
        None => temp.clone(),
    };

    let src = temp.join("counter.rs");
    std::fs::write(&src, SAMPLE_PREVIEW_RS).unwrap();

    // 1. Standard 800×480 Studio window in Locked 2× mode with simulated hover over Reload button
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
        Some((648, 460)),
        &locked_png,
    )
    .expect("render locked studio chrome with hover");
    assert_valid_png(&locked_png);

    // 1b. Hover over primary Snap CTA button (near right edge)
    let session_snap_hover = PreviewSession::open(cfg.clone()).expect("open snap hover session");
    let snap_hover_png = out_dir.join("01b-studio-snap-hover-800x480.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_hover(
        session_snap_hover,
        800,
        480,
        2,
        false,
        Some((756, 460)),
        &snap_hover_png,
    )
    .expect("render snap hover studio chrome");
    assert_valid_png(&snap_hover_png);

    // 2. Narrow 620×340 Studio window WITH hover on Lock button: floating top-left
    //    overlay must NEVER push or wrap any capsule in the bottom dock!
    let session_narrow = PreviewSession::open(cfg.clone()).expect("open narrow session");
    let narrow_png = out_dir.join("02-studio-narrow-hover-620x340.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_hover(
        session_narrow,
        620,
        340,
        1,
        false,
        Some((262, 320)),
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

    // 7. Declarative `mirui::anim::SNAPPY` spring transition mid-flight (160×80 -> 320×240 @ 80ms)
    let mut spring_session =
        PreviewSession::open(PreviewConfig::new(&src)).expect("open spring session");
    spring_session.set_locked_size(160, 80);
    let spring_png = out_dir.join("07-studio-spring-midflight-800x480.png");
    mircc::preview::hud::render_studio_chrome_snapshot_with_options(
        spring_session,
        800,
        480,
        mircc::preview::hud::StudioSnapshotOptions {
            scale: 1,
            inspector_open: true,
            spring_preset_to: Some((320, 240, 80)),
            ..Default::default()
        },
        &spring_png,
    )
    .expect("render studio SNAPPY spring mid-flight");
    assert_valid_png(&spring_png);

    let _ = std::fs::remove_dir_all(&temp);
}
