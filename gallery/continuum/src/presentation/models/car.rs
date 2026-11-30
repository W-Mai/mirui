//! Redesigned Stratos-GT Hover Tourer:
//! Low-slung, wide-stance retro-futuristic wedge grand tourer split into
//! a sculpted 24x44x13 body shell and 4 articulated 7x9x9 wheel/hover pods.
//!
//! Local coordinates (`SolidStack` convention: `y = 0` is `+forward` nose, `y = D-1` is rear tail):
//! - X: `0..24` (left to right, symmetric around 12)
//! - Y: `0..44` (front nose at `y = 0`, rear ducktail/lightbar at `y = 43`)
//! - Z: `0..13` (bottom floorpan to coupe roofline)

use super::{Cells, make_prepared, mat, pack_grid};
use mirui_sprite_stack::{PreparedSpriteStack, SparseLevel};

pub const BODY_W: usize = 24;
pub const BODY_D: usize = 44;
pub const BODY_H: usize = 13;

pub const POD_W: usize = 4;
pub const POD_D: usize = 8;
pub const POD_H: usize = 8;

/// Sculpted Stratos-GT body with carved wheel wells, wasp-waist side ducts,
/// wraparound smoked teardrop canopy, fastback engine louvers, ducktail spoiler,
/// continuous ruby LED lightbar, and sharp xenon DRL blades.
const fn build_car_body() -> [[[u8; BODY_W]; BODY_D]; BODY_H] {
    let mut g = [[[0xffu8; BODY_W]; BODY_D]; BODY_H];

    let mut y = 0;
    while y < BODY_D {
        // Longitudinal silhouette:
        // y=0..4   rear diffuser & lightbar overhang
        // y=4..14  muscular flared rear haunches (wheel well y=6..14)
        // y=14..29 sculpted wasp-waisted cabin & carbon side ducts
        // y=29..37 sculpted front fenders (wheel well y=29..37)
        // y=37..43 low tapered aero wedge nose & carbon splitter

        // Half-width profile at each longitudinal station y (in voxels from center 11.5).
        let half_w: usize = if y == 0 {
            9
        } else if y <= 2 {
            10
        } else if y <= 14 {
            12 // Wide muscular rear haunches!
        } else if y <= 25 {
            10 // Coke-bottle waist tuck
        } else if y <= 36 {
            11 // Front fender flare
        } else if y <= 39 {
            10
        } else if y <= 41 {
            9
        } else if y == 42 {
            7
        } else {
            5 // Pointed splitter tip
        };

        // Top deck height (beltline) along the car length — classic rising wedge from nose to ducktail!
        let deck_z: usize = if y <= 1 {
            8 // Integrated sculpted ducktail lip!
        } else if y <= 14 {
            7 // High rear haunches
        } else if y <= 35 {
            6 // Crisp beltline & sculpted front fender arches over front wheels
        } else if y <= 39 {
            4 // Diving wedge nose
        } else if y <= 41 {
            3
        } else {
            2 // Knife-edge front splitter
        };

        let in_rear_well = y >= 6 && y <= 14;
        let in_front_well = y >= 29 && y <= 37;

        let mut x = 0;
        while x < BODY_W {
            let dx = if x < 12 { 11 - x } else { x - 12 }; // 0 at center, 11 at outer edge
            if dx < half_w {
                let mut z = 1; // Ground clearance at z=0 so hover glow reads beneath
                while z <= deck_z {
                    // Sculpted Porsche/Stratos hood valley: center hood dips 1 voxel below outer front fenders!
                    let hood_dip = y >= 29 && y <= 35 && dx <= 5 && z == deck_z;
                    // Carve real wheel arches cleanly so articulated wheel pods nest inside!
                    let in_arch =
                        (in_rear_well && dx >= 8 && z <= 5) || (in_front_well && dx >= 7 && z <= 4);
                    if !in_arch && !hood_dip {
                        // Subtle lower tumblehome taper at z=1
                        let skip_chin = z == 1 && dx + 1 >= half_w && (y > 3 && y < 40);
                        if !skip_chin {
                            let mut c = mat::BODY_MAIN;

                            // Lower carbon aero floorpan, side skirts, front splitter, rear diffuser.
                            if z == 1 {
                                c = mat::CARBON;
                            } else if z == 2 && dx + 1 >= half_w {
                                c = mat::BODY_SHADE;
                            }

                            // Front nose splitter & recessed dark intake grille.
                            if y >= 41 {
                                c = if z == 1 || (y >= 42 && dx <= 4) {
                                    mat::CARBON
                                } else {
                                    mat::BODY_MAIN
                                };
                            }

                            // Sharp xenon DRL blade headlights tucked into front corners.
                            if (y == 39 || y == 40) && z == 3 && dx >= 5 && dx <= 8 {
                                c = mat::HEADLIGHT;
                            }

                            // Twin sculpted hood NACA intake vents.
                            if (y == 33 || y == 34 || y == 35)
                                && z == deck_z
                                && (dx == 3 || dx == 4)
                            {
                                c = mat::CARBON;
                            }

                            // Side aero intake duct carved behind doors feeding rear haunches.
                            if y >= 15 && y <= 20 && dx + 1 >= half_w && z >= 3 && z <= 5 {
                                c = mat::CARBON;
                            }

                            // Signature off-center / twin-pin racing stripe along centerline.
                            if z == deck_z && dx == 0 && y >= 5 && y <= 40 {
                                c = mat::BODY_STRIPE;
                            }

                            // Fastback rear engine deck louvers + warm reactor spine hint.
                            if y >= 5 && y <= 14 && z == deck_z && dx <= 4 {
                                if y % 2 == 0 {
                                    c = if dx <= 1 {
                                        mat::ENGINE_GLOW
                                    } else {
                                        mat::CARBON
                                    };
                                } else {
                                    c = mat::BODY_SHADE;
                                }
                            }

                            // Rear fascia: continuous ruby LED lightbar + recessed carbon diffuser + twin titanium exhausts!
                            if y <= 1 {
                                if z == 5 || z == 6 {
                                    c = if dx <= 8 {
                                        mat::TAILLIGHT
                                    } else {
                                        mat::BODY_SHADE
                                    };
                                } else if z <= 3 {
                                    if z == 2 && (dx == 3 || dx == 4) {
                                        c = mat::TITANIUM;
                                    } else {
                                        c = mat::CARBON;
                                    }
                                } else if z == 8 && dx <= 7 {
                                    // Ducktail lip underside/edge
                                    c = mat::BODY_MAIN;
                                }
                            }

                            // Rear fender side accent crease.
                            if y >= 3 && y <= 12 && z == 4 && dx + 1 == half_w {
                                c = mat::BODY_STRIPE;
                            }

                            g[z][y][x] = c;
                        }
                    }
                    z += 1;
                }
            }
            x += 1;
        }

        // Sculpted wraparound teardrop canopy (y = 12..31, z = 6..12)
        if y >= 12 && y <= 31 {
            // Canopy height rises steeply at rear fastback & rakes smoothly over front windshield.
            let roof_z: usize = if y >= 29 {
                7
            } else if y >= 27 {
                8
            } else if y >= 25 {
                9
            } else if y >= 23 {
                10
            } else if y >= 16 {
                11 // Sleek coupe crown
            } else if y >= 14 {
                10
            } else {
                8 // Fastback buttress blend
            };

            let mut z = 6;
            while z <= roof_z {
                // Canopy narrows cleanly as it rises for true sculptural tumblehome!
                let z_taper = (z - 6) / 2;
                let base_hw: usize = if y >= 28 {
                    6
                } else if y >= 15 {
                    7
                } else {
                    6
                };
                let canopy_hw = base_hw.saturating_sub(z_taper);

                let mut x = 0;
                while x < BODY_W {
                    let dx = if x < 12 { 11 - x } else { x - 12 };
                    if dx < canopy_hw {
                        let is_roof = z == roof_z && y >= 16 && y <= 23 && dx + 1 < canopy_hw;
                        let is_buttress = y >= 12 && y <= 16 && dx + 1 >= canopy_hw && z < roof_z;
                        let is_seat_hint =
                            z == 7 && y >= 18 && y <= 21 && (dx == 2 || dx == 3) && canopy_hw >= 5;
                        let is_glint = (y == 25 || y == 26) && z == roof_z && dx <= 3
                            || (dx + 1 == canopy_hw && z == 8 && y >= 19 && y <= 24);

                        let c = if is_roof {
                            if dx == 0 {
                                mat::BODY_STRIPE
                            } else {
                                mat::BODY_MAIN
                            }
                        } else if is_buttress {
                            mat::BODY_MAIN
                        } else if is_glint {
                            mat::GLASS_GLINT
                        } else if is_seat_hint {
                            mat::CABIN_SEAT
                        } else {
                            mat::GLASS_DARK
                        };
                        g[z][y][x] = c;
                    }
                    x += 1;
                }
                z += 1;
            }
        }

        y += 1;
    }

    // Flip Y so `y = 0` is the front nose (`+forward` in `SolidStack`) and `y = BODY_D - 1` is rear.
    let mut out = [[[0xffu8; BODY_W]; BODY_D]; BODY_H];
    let mut z = 0;
    while z < BODY_H {
        let mut yy = 0;
        while yy < BODY_D {
            out[z][BODY_D - 1 - yy] = g[z][yy];
            yy += 1;
        }
        z += 1;
    }
    out
}

/// Sleek articulated wheel/hover disc pod (`4 × 8 × 8`):
/// Low-profile wide-stance tire + brushed titanium aero rim + thin luminous cyan
/// repulsor ring that folds wafer-thin under the wheel wells at 40 km/h!
const fn build_wheel_pod() -> [[[u8; POD_W]; POD_D]; POD_H] {
    let mut g = [[[0xffu8; POD_W]; POD_D]; POD_H];

    let mut z = 0;
    while z < POD_H {
        let mut y = 0;
        while y < POD_D {
            // Centered around (3.5, 3.5) -> integer doubled coords: dy2 = 2*y - 7
            let dy2 = (y as i32) * 2 - 7;
            let dz2 = (z as i32) * 2 - 7;
            let r2 = dy2 * dy2 + dz2 * dz2;
            if r2 <= 50 {
                let mut x = 0;
                while x < POD_W {
                    let is_outer = x == 0 || x == POD_W - 1;
                    // Chamfer outer sidewall edge for crisp circular wheel look
                    if is_outer && r2 > 42 {
                        x += 1;
                        continue;
                    }
                    let c = if r2 >= 26 {
                        mat::TIRE
                    } else if is_outer {
                        if r2 >= 18 {
                            mat::HOVER_RING
                        } else if r2 >= 8 {
                            mat::TITANIUM
                        } else {
                            mat::CARBON
                        }
                    } else if r2 >= 14 {
                        mat::HOVER_RING
                    } else {
                        mat::CARBON
                    };
                    g[z][y][x] = c;
                    x += 1;
                }
            }
            y += 1;
        }
        z += 1;
    }

    g
}

pub static CAR_BODY: PreparedSpriteStack<'static> = {
    const GRID: [[[u8; BODY_W]; BODY_D]; BODY_H] = build_car_body();
    const DATA: Cells<{ BODY_W * BODY_D * BODY_H }, { BODY_H + 1 }> = pack_grid(GRID);
    const LEVELS: [SparseLevel<'static>; 1] =
        [SparseLevel::new(1, &DATA.offsets, DATA.cells.split_at(DATA.used).0).unwrap()];
    make_prepared(
        [BODY_W as u16, BODY_D as u16, BODY_H as u16],
        [BODY_W as i32 * 128, BODY_D as i32 * 128, 0],
        &LEVELS,
    )
};

pub static WHEEL_POD: PreparedSpriteStack<'static> = {
    const GRID: [[[u8; POD_W]; POD_D]; POD_H] = build_wheel_pod();
    const DATA: Cells<{ POD_W * POD_D * POD_H }, { POD_H + 1 }> = pack_grid(GRID);
    const LEVELS: [SparseLevel<'static>; 1] =
        [SparseLevel::new(1, &DATA.offsets, DATA.cells.split_at(DATA.used).0).unwrap()];
    // Pivot right at wheel hub center so roll ±90° folds cleanly under the fender!
    make_prepared(
        [POD_W as u16, POD_D as u16, POD_H as u16],
        [POD_W as i32 * 128, POD_D as i32 * 128, POD_H as i32 * 128],
        &LEVELS,
    )
};
