use super::camera::HarborCamera;
use crate::{
    gameplay::{FxTone, Game, GuardPhase},
    world::{District, GuardKind, PropKind, add, direction, length_squared, scaled},
};
use mirui::types::Fixed;
use mirui_sprite_stack::raster::SceneCanvas;

const CYAN: u32 = u32::from_le_bytes([56, 248, 255, 255]);
const WHITE: u32 = u32::from_le_bytes([255, 254, 244, 255]);
const GOLD: u32 = u32::from_le_bytes([255, 208, 64, 255]);
const CRIMSON: u32 = u32::from_le_bytes([255, 62, 92, 255]);
const MAGENTA: u32 = u32::from_le_bytes([236, 92, 255, 255]);

/// Renders all depth-tested 3D pixel VFX: crackling tether arcs, throw trajectories,
/// guard laser sights, EMP rings, storm fields, warp curtains, lighthouse beam, and sparks.
pub(crate) fn draw_vfx(
    tile: &mut SceneCanvas<'_, '_>,
    cam: &HarborCamera,
    game: &Game,
    tick: u32,
    foam: u32,
    compact: bool,
) {
    draw_tether_and_target(tile, cam, game, tick, compact);
    draw_guard_telegraphs(tile, cam, game, tick, compact);
    draw_harbor_energy(tile, cam, game, tick, compact);
    draw_fx_pool(tile, cam, game, tick, foam, compact);
}

fn draw_tether_and_target(
    tile: &mut SceneCanvas<'_, '_>,
    cam: &HarborCamera,
    game: &Game,
    tick: u32,
    compact: bool,
) {
    let harbor = &game.harbor;
    if let Some(slot) = game.tether
        && game.respawn == 0
    {
        let ship_pos = game.ship.location;
        let core_pos = game.cores[slot].body.location;
        let bow = add(ship_pos.point, scaled(game.heading, Fixed::from_int(4)));
        let a = [bow[0], harbor.height(ship_pos) + Fixed::from_int(2), bow[1]];
        let b = [
            core_pos.point[0],
            harbor.height(core_pos) + Fixed::from_int(3),
            core_pos.point[1],
        ];
        let beam_color = if game.boost_ticks > 0 || game.tether_charge >= 24 {
            GOLD
        } else {
            CYAN
        };
        let segs = 6;
        let mut prev = a;
        for i in 1..=segs {
            let t = Fixed::from_ratio(i, segs);
            let mut pt = [
                a[0] + (b[0] - a[0]) * t,
                a[1] + (b[1] - a[1]) * t,
                a[2] + (b[2] - a[2]) * t,
            ];
            if i < segs {
                let jitter = ((tick.wrapping_mul(17) + i as u32 * 53) % 7) as i32 - 3;
                let j = Fixed::from_ratio(jitter, 6);
                pt[0] += j;
                pt[1] += Fixed::from_ratio(1 + (jitter.abs() % 2), 3);
                pt[2] -= j;
            }
            draw_line_3d(
                tile,
                cam,
                prev,
                pt,
                beam_color,
                if compact { 1 } else { 2 },
                false,
            );
            if !compact {
                draw_line_3d(tile, cam, prev, pt, WHITE, 1, false);
            }
            prev = pt;
        }
        if !compact {
            let core = game.cores[slot].body;
            let dir = if length_squared(core.velocity) > Fixed::from_ratio(1, 10) {
                direction(add(
                    core.velocity,
                    scaled(game.ship.velocity, Fixed::from_ratio(6, 10)),
                ))
            } else {
                game.heading
            };
            let aim_end = [
                b[0] + dir[0] * Fixed::from_int(14),
                b[1],
                b[2] + dir[1] * Fixed::from_int(14),
            ];
            draw_line_3d(tile, cam, b, aim_end, GOLD, 1, true);
        }
    } else if let Some(slot) = game.target()
        && game.respawn == 0
        && !compact
    {
        let core_loc = game.cores[slot].body.location;
        let center = [
            core_loc.point[0],
            harbor.height(core_loc) + Fixed::from_int(2),
            core_loc.point[1],
        ];
        draw_ring_3d(
            tile,
            cam,
            center,
            Fixed::from_ratio(36, 10),
            CYAN,
            12,
            (tick * 4) as i32,
        );
    }
}

fn draw_guard_telegraphs(
    tile: &mut SceneCanvas<'_, '_>,
    cam: &HarborCamera,
    game: &Game,
    tick: u32,
    compact: bool,
) {
    let harbor = &game.harbor;
    for guard in &game.guards[..usize::from(harbor.guard_count)] {
        let loc = guard.body.location;
        let h = harbor.height(loc) + Fixed::from_int(2);
        let origin = [loc.point[0], h, loc.point[1]];
        match guard.phase {
            GuardPhase::Warning(t) => {
                if guard.kind == GuardKind::Disruptor {
                    let r = Fixed::from_int(9)
                        * Fixed::from_ratio(30u16.saturating_sub(t).max(4) as i32, 30);
                    draw_ring_3d(tile, cam, origin, r, MAGENTA, 16, (tick * 5) as i32);
                } else {
                    let end = [
                        origin[0] + guard.aim[0] * Fixed::from_int(22),
                        h,
                        origin[2] + guard.aim[1] * Fixed::from_int(22),
                    ];
                    draw_line_3d(
                        tile,
                        cam,
                        origin,
                        end,
                        CRIMSON,
                        1,
                        (tick / 2).is_multiple_of(2),
                    );
                }
            }
            GuardPhase::Pulse(_) => {
                draw_ring_3d(
                    tile,
                    cam,
                    origin,
                    Fixed::from_int(9),
                    MAGENTA,
                    18,
                    (tick * 8) as i32,
                );
            }
            GuardPhase::Stunned(_) if !compact => {
                for k in 0..3 {
                    let deg = Fixed::from_int(((tick * 7 + k * 120) % 360) as i32);
                    let p = [
                        origin[0] + Fixed::cos_deg(deg) * Fixed::from_int(3),
                        h + Fixed::from_int(4),
                        origin[2] + Fixed::sin_deg(deg) * Fixed::from_int(3),
                    ];
                    draw_blob_3d(tile, cam, p, 1, GOLD);
                }
            }
            _ => {}
        }
    }
}

fn draw_harbor_energy(
    tile: &mut SceneCanvas<'_, '_>,
    cam: &HarborCamera,
    game: &Game,
    tick: u32,
    compact: bool,
) {
    let harbor = &game.harbor;
    let (storm_active, storm_warn) = harbor.storm_state(game.result.ticks);
    if harbor.district == District::Storm && (storm_active || storm_warn > Fixed::ZERO) {
        let field = harbor.field();
        let center = [field.point[0], Fixed::from_int(2), field.point[1]];
        draw_ring_3d(
            tile,
            cam,
            center,
            Fixed::from_int(11),
            if storm_active { MAGENTA } else { CYAN },
            if compact { 12 } else { 20 },
            (tick * 6) as i32,
        );
    }
    if game.ready() {
        let ex = harbor.exit.point;
        let base_y = harbor.height(harbor.exit);
        for i in -3..=3 {
            let x = ex[0] + Fixed::from_int(i);
            let col = if ((tick / 4) as i32 + i).rem_euclid(2) == 0 {
                CYAN
            } else {
                GOLD
            };
            draw_line_3d(
                tile,
                cam,
                [x, base_y + Fixed::ONE, ex[1]],
                [x, base_y + Fixed::from_int(9), ex[1]],
                col,
                1,
                true,
            );
        }
    }
    if !compact
        && let Some(lh) = harbor
            .props
            .into_iter()
            .flatten()
            .find(|p| p.kind == PropKind::Lighthouse)
    {
        let lamp = [
            lh.position[0],
            lh.position[1] + Fixed::from_int(10),
            lh.position[2],
        ];
        let deg = Fixed::from_int(((tick * 2) % 360) as i32);
        let tip = [
            lamp[0] + Fixed::cos_deg(deg) * Fixed::from_int(22),
            lamp[1] - Fixed::from_int(4),
            lamp[2] + Fixed::sin_deg(deg) * Fixed::from_int(22),
        ];
        draw_line_3d(tile, cam, lamp, tip, GOLD, 1, true);
    }
}

fn draw_fx_pool(
    tile: &mut SceneCanvas<'_, '_>,
    cam: &HarborCamera,
    game: &Game,
    tick: u32,
    foam: u32,
    compact: bool,
) {
    for ring in &game.fx.rings {
        if !ring.active {
            continue;
        }
        draw_ring_3d(
            tile,
            cam,
            ring.pos,
            ring.radius,
            fx_color(ring.tone, foam),
            if compact { 10 } else { 16 },
            (tick * 5) as i32,
        );
    }
    for spark in &game.fx.sparks {
        if !spark.active {
            continue;
        }
        let r = if compact || spark.age > spark.life / 2 {
            0
        } else {
            1
        };
        draw_blob_3d(tile, cam, spark.pos, r, fx_color(spark.tone, foam));
    }
}

fn fx_color(tone: u8, foam: u32) -> u32 {
    match tone {
        x if x == FxTone::Cyan as u8 => CYAN,
        x if x == FxTone::Gold as u8 => GOLD,
        x if x == FxTone::Crimson as u8 => CRIMSON,
        x if x == FxTone::Magenta as u8 => MAGENTA,
        _ => foam,
    }
}

fn draw_line_3d(
    tile: &mut SceneCanvas<'_, '_>,
    cam: &HarborCamera,
    a: [Fixed; 3],
    b: [Fixed; 3],
    color: u32,
    thickness: i32,
    dashed: bool,
) {
    let (Some(pa), Some(pb)) = (cam.project_world(a), cam.project_world(b)) else {
        return;
    };
    let dx = pb[0] - pa[0];
    let dy = pb[1] - pa[1];
    let steps = dx.abs().max(dy.abs()).ceil().to_int().clamp(1, 220);
    for i in 0..=steps {
        if dashed && (i / 3) % 2 == 1 {
            continue;
        }
        let x = (pa[0] + dx * i / steps).to_int();
        let y = (pa[1] + dy * i / steps).to_int();
        let d = pa[3] + (pb[3] - pa[3]) * i / steps - Fixed::from_ratio(6, 10);
        for oy in 0..thickness {
            for ox in 0..thickness {
                tile.write_visible(x + ox, y + oy, d, color);
            }
        }
    }
}

fn draw_ring_3d(
    tile: &mut SceneCanvas<'_, '_>,
    cam: &HarborCamera,
    center: [Fixed; 3],
    radius: Fixed,
    color: u32,
    segments: usize,
    spin_deg: i32,
) {
    let mut prev: Option<[Fixed; 3]> = None;
    for i in 0..=segments {
        let deg = Fixed::from_int((spin_deg + (i * 360 / segments) as i32) % 360);
        let p = [
            center[0] + Fixed::cos_deg(deg) * radius,
            center[1],
            center[2] + Fixed::sin_deg(deg) * radius,
        ];
        if let Some(a) = prev {
            draw_line_3d(tile, cam, a, p, color, 1, false);
        }
        prev = Some(p);
    }
}

fn draw_blob_3d(
    tile: &mut SceneCanvas<'_, '_>,
    cam: &HarborCamera,
    world: [Fixed; 3],
    radius: i32,
    color: u32,
) {
    let Some([sx, sy, _, depth]) = cam.project_world(world) else {
        return;
    };
    let cx = sx.to_int();
    let cy = sy.to_int();
    let d = depth - Fixed::from_ratio(5, 10);
    for oy in -radius..=radius {
        for ox in -radius..=radius {
            if ox * ox + oy * oy <= radius * radius + 1 {
                tile.write_visible(cx + ox, cy + oy, d, color);
            }
        }
    }
}
