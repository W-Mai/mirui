use mirui::types::Fixed;
use mirui_continuum::math::{fx, fxi};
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
    for (idx, world) in WorldId::ALL.into_iter().enumerate() {
        let mut sim = ContinuumSim::new(42 + idx as u32);
        sim.schedule.reset_at(fxi(420), world);
        sim.road
            .reset_at(fxi(420), Fixed::ZERO, fxi(420), &sim.schedule);
        let smp = sim.road.sample_at(fxi(420));
        sim.car.s = smp.s;
        sim.car.x = smp.x;
        sim.car.y = smp.y;
        sim.car.z = smp.z;
        sim.car.heading = smp.heading;
        sim.car.speed_mps = world.spec().target_speed_mps;
        for _ in 0..45 {
            sim.step(fx(1, 30), DriveInput::default());
        }
        let px = render_panel(&sim, &bank, pw, ph, false);
        assert_eq!(px.len(), pw * ph * 4);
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
        base_sim.step(fx(1, 30), DriveInput::default());
    }
    for style in StyleId::ALL {
        base_sim.style = style;
        base_sim.style_transition.progress = Fixed::ONE;
        let px = render_panel(&base_sim, &bank, pw, ph, false);
        style_panels.push(px);
    }
    assert_ne!(style_panels[0], style_panels[1]);
    assert_ne!(style_panels[0], style_panels[3]);

    // Render all 9 camera viewpoints (Chase, Director, Drone, SideScroll, Low, Front, Hood, Diorama, Surveyor).
    let mut cam_sim = ContinuumSim::new(51);
    cam_sim.schedule.reset_at(fxi(450), WorldId::Alpine);
    cam_sim
        .road
        .reset_at(fxi(450), Fixed::ZERO, fxi(450), &cam_sim.schedule);
    cam_sim.car.s = fxi(680);
    cam_sim.return_to_road();
    for _ in 0..45 {
        cam_sim.step(fx(1, 30), DriveInput::default());
    }
    let mut cam_panels = Vec::new();
    for mode in CameraMode::ALL {
        cam_sim.camera_mode = mode;
        let px = render_panel(&cam_sim, &bank, pw, ph, false);
        assert_eq!(px.len(), pw * ph * 4);
        cam_panels.push(px);
    }
    // Front and Chase must produce distinctly different views.
    assert_ne!(cam_panels[0], cam_panels[5]);

    base_sim.style = StyleId::Ink;
    base_sim.split_curtain = Some((StyleId::Blueprint, Fixed::HALF));
    base_sim.camera_mode = CameraMode::Diorama;
    let split_px = render_panel(&base_sim, &bank, pw, ph, false);
    assert_eq!(split_px.len(), pw * ph * 4);

    // Grounding comparison: row 1 = WheelsDown (upright tires), row 2 = Hovering (folded pods).
    let mut ground_panels = Vec::new();
    let compare_modes = [
        CameraMode::Chase,
        CameraMode::Low,
        CameraMode::SideScroll,
        CameraMode::Front,
    ];
    let mut wheel_sim = ContinuumSim::new(51);
    wheel_sim.schedule.reset_at(fxi(450), WorldId::Alpine);
    wheel_sim
        .road
        .reset_at(fxi(450), Fixed::ZERO, fxi(450), &wheel_sim.schedule);
    wheel_sim.car.s = fxi(680);
    wheel_sim.return_to_road();
    wheel_sim.autopilot = false;
    wheel_sim.car.speed_mps = fxi(3);
    for _ in 0..60 {
        wheel_sim.step(fx(1, 30), DriveInput::default());
    }
    assert_eq!(wheel_sim.car.hover.fold, Fixed::ZERO);
    for mode in compare_modes {
        wheel_sim.camera_mode = mode;
        ground_panels.push(render_panel(&wheel_sim, &bank, pw, ph, false));
    }
    for mode in compare_modes {
        cam_sim.camera_mode = mode;
        ground_panels.push(render_panel(&cam_sim, &bank, pw, ph, false));
    }

    // Living-world showcase (2x2): City night headlights+traffic, Alpine deer+traffic,
    // Cavern night headlights+crystals, UpsideDown scorch crater+tentacles.
    let mut eco_panels = Vec::new();
    for (world, seed) in [
        (WorldId::City, 81u32),
        (WorldId::Alpine, 82),
        (WorldId::Cavern, 83),
        (WorldId::UpsideDown, 84),
    ] {
        let mut s_eco = ContinuumSim::new(seed);
        s_eco.schedule.reset_at(fxi(450), world);
        s_eco
            .road
            .reset_at(fxi(450), Fixed::ZERO, fxi(450), &s_eco.schedule);
        s_eco.car.s = fxi(520);
        s_eco.return_to_road();
        s_eco.seed_living_world();
        if world == WorldId::UpsideDown {
            let strike = s_eco.road.sample_at(s_eco.car.s + fxi(24));
            s_eco.scorches[0] = mirui_continuum::sim::ScorchMark {
                active: true,
                x: strike.x,
                y: strike.y,
                z: strike.z,
                heading: strike.heading,
                age_s: fx(15, 10),
            };
        }
        for _ in 0..24 {
            s_eco.step(fx(1, 30), DriveInput::default());
        }
        eco_panels.push(render_panel(&s_eco, &bank, pw, ph, false));
    }

    if std::env::var_os("MIRUI_DUMP_SCENES").is_some() {
        save_sheet("worlds-12.png", 4, 3, pw, ph, &world_panels);
        save_sheet("styles-8.png", 4, 2, pw, ph, &style_panels);
        save_sheet("cameras-9.png", 3, 3, pw, ph, &cam_panels);
        save_sheet("diorama-split.png", 1, 1, pw, ph, &[split_px]);
        save_sheet("grounding-compare.png", 4, 2, pw, ph, &ground_panels);
        save_sheet("ecosystem-showcase.png", 2, 2, pw, ph, &eco_panels);
    }
}
