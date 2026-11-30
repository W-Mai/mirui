use mirui::types::{Fixed, Fixed64};
use mirui_continuum::presentation::models::{CarLivery, DEFAULT_PALETTE, ModelBank, mat};
use mirui_sprite_stack::raster::{
    Frame, FrameCamera, Projection, SceneCanvas, Workspace, sprites::StackTransform,
};

fn build_turntable_transform(
    cam: &FrameCamera,
    pos: [f32; 3],
    yaw: f32,
    pitch: f32,
    roll: f32,
    scale: f32,
) -> StackTransform {
    // Rotate object axes (right, forward, up) by yaw, pitch, roll then transform into camera space.
    let cy = yaw.cos();
    let sy = yaw.sin();
    let cp = pitch.cos();
    let sp = pitch.sin();
    let cr = roll.cos();
    let sr = roll.sin();

    // Object local basis in world space (Y up):
    // Apply roll around forward (Z), pitch around right (X), yaw around up (Y).
    let rotate = |[lx, ly, lz]: [f32; 3]| -> [f32; 3] {
        // Roll around Z
        let rx = lx * cr - ly * sr;
        let ry = lx * sr + ly * cr;
        let rz = lz;
        // Pitch around X
        let px = rx;
        let py = ry * cp - rz * sp;
        let pz = ry * sp + rz * cp;
        // Yaw around Y
        [px * cy + pz * sy, py, -px * sy + pz * cy]
    };

    let c_yaw = cam.yaw.to_f32();
    // `StackTransform` uses camera-space `[right, depth, up]`!
    let w2c = |[wx, wy, wz]: [f32; 3]| -> [Fixed; 3] {
        let (cy, sy) = (c_yaw.cos(), c_yaw.sin());
        let right = wx * cy - wz * sy;
        let depth = wx * sy + wz * cy;
        let up = wy;
        [
            Fixed::from_f32(right),
            Fixed::from_f32(depth),
            Fixed::from_f32(up),
        ]
    };

    let rel = [
        pos[0] - cam.position[0].to_f32(),
        pos[1] - cam.position[1].to_f32(),
        pos[2] - cam.position[2].to_f32(),
    ];

    StackTransform {
        origin: w2c(rel),
        axes: [
            w2c(rotate([1.0, 0.0, 0.0])),
            w2c(rotate([0.0, 0.0, 1.0])),
            w2c(rotate([0.0, 1.0, 0.0])),
        ],
        scale: Fixed::from_f32(scale),
        layer_spacing: Fixed::ONE,
        depth_radius: Fixed::ZERO,
    }
}

fn draw_gt_car(
    bank: &ModelBank,
    tile: &mut SceneCanvas<'_, '_>,
    cam: &FrameCamera,
    yaw: f32,
    hover_fold: f32,
    livery: CarLivery,
) {
    let mut palette = DEFAULT_PALETTE;
    let (main_c, shade_c, stripe_c) = livery.body_colors();
    palette[mat::BODY_MAIN as usize] = main_c;
    palette[mat::BODY_SHADE as usize] = shade_c;
    palette[mat::BODY_STRIPE as usize] = stripe_c;

    // Dim hover ring to brushed gunmetal while wheels are down; ignite luminous cyan in hover mode.
    if hover_fold < 0.15 {
        palette[mat::HOVER_RING as usize] = [118, 128, 142, 255];
    }

    let shade_fn = |_: [u8; 4], idx: usize, axis: usize, side: bool| -> u32 {
        let [r, g, b, _] = palette[idx];
        let emissive = matches!(
            idx as u8,
            mat::HEADLIGHT | mat::TAILLIGHT | mat::ENGINE_GLOW
        ) || (idx as u8 == mat::HOVER_RING && hover_fold >= 0.15);
        if emissive {
            return u32::from_le_bytes([r, g, b, 255]);
        }
        let lit: i32 = match (axis, side) {
            (2, true) => 256,
            (2, false) => 126,
            (0, true) => 222,
            (0, false) => 172,
            (1, true) => 238,
            _ => 154,
        };
        let sr = ((i32::from(r) * lit) >> 8).min(255) as u8;
        let sg = ((i32::from(g) * lit) >> 8).min(255) as u8;
        let sb = ((i32::from(b) * lit) >> 8).min(255) as u8;
        u32::from_le_bytes([sr, sg, sb, 255])
    };

    let scale = 0.22;
    let lift = hover_fold * 0.52;

    // 1. Sculpted GT body
    let body_tf = build_turntable_transform(cam, [0.0, lift, 0.0], yaw, 0.0, 0.0, scale);
    bank.car_body
        .draw_faces(tile, &cam.projection, &body_tf, shade_fn);

    // 2. Four articulated sleek wheel/hover disc pods (FL, FR, RL, RR)
    let cy = yaw.cos();
    let sy = yaw.sin();
    let wheel_specs = [
        (-1.82_f32, 2.30_f32, -1.0_f32),  // FL
        (1.82_f32, 2.30_f32, 1.0_f32),    // FR
        (-1.98_f32, -2.50_f32, -1.0_f32), // RL
        (1.98_f32, -2.50_f32, 1.0_f32),   // RR
    ];
    for (lx, lz, side_sign) in wheel_specs {
        let out_x = lx - side_sign * hover_fold * 0.14;
        let wy = 0.62 + lift * 0.48 - hover_fold * 0.28;
        let wx = out_x * cy + lz * sy;
        let wz = -out_x * sy + lz * cy;
        let fold_roll = side_sign * hover_fold * core::f32::consts::FRAC_PI_2;
        let pod_tf = build_turntable_transform(cam, [wx, wy, wz], yaw, 0.0, fold_roll, scale);
        bank.wheel_pod
            .draw_faces(tile, &cam.projection, &pod_tf, shade_fn);
    }
}

#[test]
fn model_bank_builds_all_procedural_solid_stacks() {
    let bank = ModelBank::new().expect("model bank should build within occupancy budget");

    // Verify rendering the redesigned Stratos-GT produces crisp non-empty pixels.
    let w = 240usize;
    let h = 160usize;
    let mut frame = Frame::new(w, h).unwrap();
    let mut ws = Workspace::new(w, h).unwrap();
    let cam = FrameCamera {
        projection: Projection {
            perspective: Fixed64::from_ratio(1, 32),
            slope: Fixed::from_ratio(34, 100),
            scale: Fixed::from_int(17),
            center: [
                Fixed::from_int(w as i32 / 2),
                Fixed::from_int(h as i32 / 2 + 18),
            ],
        },
        position: [Fixed::ZERO, Fixed::ZERO, Fixed::ZERO],
        yaw: Fixed::ZERO,
        pitch: Fixed::from_f32(0.34),
        roll: Fixed::ZERO,
    };

    ws.render_rows(&mut frame, |tile| {
        tile.clear_depth();
        for px in tile.color.bytes.chunks_exact_mut(4) {
            px.copy_from_slice(&[28, 34, 46, 255]);
        }
        draw_gt_car(&bank, tile, &cam, 0.65, 0.0, CarLivery::PearlIvory);
        Ok(())
    })
    .unwrap();

    let pixels = frame.texture.read_pixels().unwrap();
    let drawn = pixels
        .bytes()
        .chunks_exact(4)
        .filter(|p| p != &[28, 34, 46, 255])
        .count();
    assert!(drawn > 900, "GT car should cover > 900 pixels, got {drawn}");

    // Optional visual turntable sheet dump (`MIRUI_DUMP_CAR=1 cargo test -p mirui-continuum --test models`)
    if std::env::var_os("MIRUI_DUMP_CAR").is_some() {
        let pw = 240usize;
        let ph = 160usize;
        let cols = 3usize;
        let rows = 2usize;
        let sheet_w = pw * cols;
        let sheet_h = ph * rows;
        let mut sheet = vec![0u8; sheet_w * sheet_h * 4];
        let panels = [
            // Row 0: Wheels Down (Front 3/4, Rear 3/4, Side)
            (2.35_f32, 0.0_f32, CarLivery::PearlIvory),
            (0.62_f32, 0.0_f32, CarLivery::PearlIvory),
            (1.57_f32, 0.0_f32, CarLivery::RossoStratos),
            // Row 1: Hover Mode 90° Folded (Front 3/4, Rear 3/4, Cobalt Rear 3/4)
            (2.35_f32, 1.0_f32, CarLivery::PearlIvory),
            (0.62_f32, 1.0_f32, CarLivery::PearlIvory),
            (0.62_f32, 1.0_f32, CarLivery::AlpineCobalt),
        ];

        for (idx, (yaw, fold, livery)) in panels.into_iter().enumerate() {
            let mut tile_frame = Frame::new(pw, ph).unwrap();
            let mut tile_ws = Workspace::new(pw, ph).unwrap();
            tile_ws
                .render_rows(&mut tile_frame, |tile| {
                    tile.clear_depth();
                    for y in 0..ph {
                        let bg = if y > ph * 58 / 100 {
                            [34, 38, 46, 255]
                        } else {
                            let t = y as f32 / (ph as f32 * 0.58);
                            [
                                (18.0 + t * 24.0) as u8,
                                (26.0 + t * 32.0) as u8,
                                (44.0 + t * 44.0) as u8,
                                255,
                            ]
                        };
                        let row_off = y * pw * 4;
                        for x in 0..pw {
                            tile.color.bytes[row_off + x * 4..row_off + x * 4 + 4]
                                .copy_from_slice(&bg);
                        }
                    }
                    draw_gt_car(&bank, tile, &cam, yaw, fold, livery);
                    Ok(())
                })
                .unwrap();

            let px = tile_frame.texture.read_pixels().unwrap();
            let gx = (idx % cols) * pw;
            let gy = (idx / cols) * ph;
            for y in 0..ph {
                let src = y * pw * 4;
                let dst = ((gy + y) * sheet_w + gx) * 4;
                sheet[dst..dst + pw * 4].copy_from_slice(&px.bytes()[src..src + pw * 4]);
            }
        }

        let dir = std::path::Path::new("/Users/xtu/w-mai/mirui/.local/screenshots/continuum");
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join("car-turntable.png");
        let file = std::fs::File::create(&path).unwrap();
        let mut enc = png::Encoder::new(file, sheet_w as u32, sheet_h as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        writer.write_image_data(&sheet).unwrap();
    }
}
