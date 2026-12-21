use mirui::types::{Fixed, Fixed64};
use mirui_continuum::math::{HALF_PI, cos, fx, fxi, mul_wide, sin};
use mirui_continuum::presentation::models::{CarLivery, DEFAULT_PALETTE, ModelBank, mat};
use mirui_sprite_stack::raster::{
    Frame, FrameCamera, Projection, SceneCanvas, Workspace, sprites::StackTransform,
};

fn build_turntable_transform(
    cam: &FrameCamera,
    pos: [Fixed; 3],
    yaw: Fixed,
    pitch: Fixed,
    roll: Fixed,
    scale: Fixed,
) -> StackTransform {
    let (cy, sy) = (cos(yaw), sin(yaw));
    let (cp, sp) = (cos(pitch), sin(pitch));
    let (cr, sr) = (cos(roll), sin(roll));

    let rotate = |[lx, ly, lz]: [Fixed; 3]| -> [Fixed; 3] {
        let rx = mul_wide(lx, cr) - mul_wide(ly, sr);
        let ry = mul_wide(lx, sr) + mul_wide(ly, cr);
        let rz = lz;
        let px = rx;
        let py = mul_wide(ry, cp) + mul_wide(rz, sp);
        let pz = -mul_wide(ry, sp) + mul_wide(rz, cp);
        [
            mul_wide(px, cy) + mul_wide(pz, sy),
            py,
            -mul_wide(px, sy) + mul_wide(pz, cy),
        ]
    };

    let (c_cos, c_sin) = (cos(cam.yaw_rad), sin(cam.yaw_rad));
    let w2c = |[wx, wy, wz]: [Fixed; 3]| -> [Fixed; 3] {
        let right = mul_wide(wx, c_cos) - mul_wide(wz, c_sin);
        let depth = mul_wide(wx, c_sin) + mul_wide(wz, c_cos);
        [right, depth, wy]
    };

    let rel = [
        pos[0] - cam.position[0],
        pos[1] - cam.position[1],
        pos[2] - cam.position[2],
    ];

    StackTransform {
        origin: w2c(rel),
        axes: [
            w2c(rotate([Fixed::ONE, Fixed::ZERO, Fixed::ZERO])),
            w2c(rotate([Fixed::ZERO, Fixed::ZERO, Fixed::ONE])),
            w2c(rotate([Fixed::ZERO, Fixed::ONE, Fixed::ZERO])),
        ],
        scale,
        layer_spacing: Fixed::ONE,
        depth_radius: Fixed::ZERO,
    }
}

fn draw_gt_car(
    bank: &ModelBank,
    tile: &mut SceneCanvas<'_, '_>,
    cam: &FrameCamera,
    yaw: Fixed,
    hover_fold: Fixed,
    livery: CarLivery,
) {
    let mut palette = DEFAULT_PALETTE;
    let (main_c, shade_c, stripe_c) = livery.body_colors();
    palette[mat::BODY_MAIN as usize] = main_c;
    palette[mat::BODY_SHADE as usize] = shade_c;
    palette[mat::BODY_STRIPE as usize] = stripe_c;

    if hover_fold < fx(15, 100) {
        palette[mat::HOVER_RING as usize] = [118, 128, 142, 255];
    }

    let shade_fn = |_: [u8; 4], idx: usize, axis: usize, side: bool| -> u32 {
        let [r, g, b, _] = palette[idx];
        let emissive = matches!(
            idx as u8,
            mat::HEADLIGHT | mat::TAILLIGHT | mat::ENGINE_GLOW
        ) || (idx as u8 == mat::HOVER_RING && hover_fold >= fx(15, 100));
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

    let scale = fx(22, 100);
    let lift = mul_wide(hover_fold, fx(52, 100));

    let body_tf = build_turntable_transform(
        cam,
        [Fixed::ZERO, lift, Fixed::ZERO],
        yaw,
        Fixed::ZERO,
        Fixed::ZERO,
        scale,
    );
    bank.car_body
        .draw_faces(tile, &cam.projection, &body_tf, shade_fn);

    let (cy, sy) = (cos(yaw), sin(yaw));
    let wheel_specs = [
        (fx(-182, 100), fx(230, 100), -Fixed::ONE),
        (fx(182, 100), fx(230, 100), Fixed::ONE),
        (fx(-198, 100), fx(-250, 100), -Fixed::ONE),
        (fx(198, 100), fx(-250, 100), Fixed::ONE),
    ];
    for (lx, lz, side_sign) in wheel_specs {
        let out_x = lx - mul_wide(side_sign, mul_wide(hover_fold, fx(14, 100)));
        let wy = fx(62, 100) + mul_wide(lift, fx(48, 100)) - mul_wide(hover_fold, fx(28, 100));
        let wx = mul_wide(out_x, cy) + mul_wide(lz, sy);
        let wz = -mul_wide(out_x, sy) + mul_wide(lz, cy);
        let fold_roll = mul_wide(mul_wide(side_sign, hover_fold), HALF_PI);
        let pod_tf =
            build_turntable_transform(cam, [wx, wy, wz], yaw, Fixed::ZERO, fold_roll, scale);
        bank.wheel_pod
            .draw_faces(tile, &cam.projection, &pod_tf, shade_fn);
    }
}

#[test]
fn model_bank_builds_all_procedural_solid_stacks() {
    let bank = ModelBank::new().expect("model bank should build within occupancy budget");

    let w = 240usize;
    let h = 160usize;
    let mut frame = Frame::new(w, h).unwrap();
    let mut ws = Workspace::new(w, h).unwrap();
    let cam = FrameCamera {
        projection: Projection {
            perspective: Fixed64::from_ratio(1, 32),
            slope: fx(34, 100),
            scale: fxi(17),
            center: [fxi(w as i32 / 2), fxi(h as i32 / 2 + 18)],
        },
        position: [Fixed::ZERO, Fixed::ZERO, Fixed::ZERO],
        yaw_rad: Fixed::ZERO,
        pitch_rad: fx(34, 100),
        roll_rad: Fixed::ZERO,
    };

    ws.render_rows(&mut frame, |tile| {
        tile.clear_depth();
        for px in tile.color.bytes.chunks_exact_mut(4) {
            px.copy_from_slice(&[28, 34, 46, 255]);
        }
        draw_gt_car(
            &bank,
            tile,
            &cam,
            fx(65, 100),
            Fixed::ZERO,
            CarLivery::PearlIvory,
        );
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
}
