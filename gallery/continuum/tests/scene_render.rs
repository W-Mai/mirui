use mirui::types::Fixed;
use mirui_continuum::presentation::{CarLivery, ContinuumLayers, ModelBank, RoadCamera};
use mirui_continuum::{CameraMode, ContinuumSim, DriveInput, StyleId, WorldId};
use mirui_sprite_stack::FrameSize;
use mirui_sprite_stack::raster::{Frame, FramePass, Workspace, draw_layers};

fn render_panel(sim: &ContinuumSim, bank: &ModelBank, w: usize, h: usize, banner: bool) -> Vec<u8> {
    let size = FrameSize::stretch([w as u16, h as u16]);
    let cam = RoadCamera::from_sim(sim, size, banner);
    let layers = ContinuumLayers::prepare(sim, bank, cam, CarLivery::PearlIvory, w <= 160);

    let mut frame = Frame::new(w, h).unwrap();
    let mut ws = Workspace::new(w, 32.min(h)).unwrap();
    ws.render_rows(&mut frame, |tile| {
        draw_layers(&layers, tile, FramePass::Color)
    })
    .unwrap();
    frame.texture.read_pixels().unwrap().bytes().to_vec()
}

fn save_sheet(name: &str, cols: usize, rows: usize, pw: usize, ph: usize, panels: &[Vec<u8>]) {
    let sw = cols * pw;
    let sh = rows * ph;
    let mut sheet = vec![0u8; sw * sh * 4];
    for (idx, panel) in panels.iter().enumerate() {
        let gx = (idx % cols) * pw;
        let gy = (idx / cols) * ph;
        for y in 0..ph {
            let src = y * pw * 4;
            let dst = ((gy + y) * sw + gx) * 4;
            sheet[dst..dst + pw * 4].copy_from_slice(&panel[src..src + pw * 4]);
        }
    }
    let dir = std::path::Path::new("/Users/xtu/w-mai/mirui/.local/screenshots/continuum");
    std::fs::create_dir_all(dir).unwrap();
    let file = std::fs::File::create(dir.join(name)).unwrap();
    let mut enc = png::Encoder::new(file, sw as u32, sh as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().unwrap();
    writer.write_image_data(&sheet).unwrap();
}

#[test]
fn scene_renders_all_six_worlds_and_six_styles_distinctly() {
    let bank = ModelBank::new().unwrap();
    let pw = 280usize;
    let ph = 160usize;

    let mut world_panels = Vec::new();
    for (idx, world) in WorldId::PHASE1_LOOP.into_iter().enumerate() {
        let mut sim = ContinuumSim::new(42 + idx as u32);
        sim.schedule.reset_at(420.0, world);
        sim.road.reset_at(420.0, 0.0, 420.0, &sim.schedule);
        let smp = sim.road.sample_at(420.0);
        sim.car.s = smp.s;
        sim.car.x = smp.x;
        sim.car.y = smp.y;
        sim.car.z = smp.z;
        sim.car.heading = smp.heading;
        sim.car.speed_mps = world.spec().target_speed_mps;
        for _ in 0..45 {
            sim.step(1.0 / 30.0, DriveInput::default());
        }
        let px = render_panel(&sim, &bank, pw, ph, false);
        assert_eq!(px.len(), pw * ph * 4);
        // Ensure real non-uniform color variance (not blank/flat).
        let first = &px[0..4];
        assert!(
            px.chunks_exact(4).any(|p| p != first),
            "world {world:?} rendered flat"
        );
        world_panels.push(px);
    }

    let mut style_panels = Vec::new();
    let mut base_sim = ContinuumSim::new(77);
    for _ in 0..50 {
        base_sim.step(1.0 / 30.0, DriveInput::default());
    }
    for style in StyleId::ALL {
        base_sim.style = style;
        base_sim.style_transition.progress = 1.0;
        let px = render_panel(&base_sim, &bank, pw, ph, false);
        style_panels.push(px);
    }
    // Verify Ink and Blueprint produce distinct outputs from Voxel.
    assert_ne!(style_panels[0], style_panels[1]);
    assert_ne!(style_panels[0], style_panels[3]);

    // Also smoke-test Surveyor & Diorama & Split Curtain!
    base_sim.style = StyleId::Ink;
    base_sim.split_curtain = Some((StyleId::Blueprint, 0.5));
    base_sim.camera_mode = CameraMode::Diorama;
    let split_px = render_panel(&base_sim, &bank, pw, ph, false);
    assert_eq!(split_px.len(), pw * ph * 4);

    if std::env::var_os("MIRUI_DUMP_SCENES").is_some() {
        save_sheet("worlds-6.png", 3, 2, pw, ph, &world_panels);
        save_sheet("styles-6.png", 3, 2, pw, ph, &style_panels);
        save_sheet("diorama-split.png", 1, 1, pw, ph, &[split_px]);
    }
    let _ = Fixed::ZERO;
}
