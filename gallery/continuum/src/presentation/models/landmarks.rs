//! Compile-time procedural `PreparedSpriteStack` landmark & road-structure bank
//! covering all twelve worlds plus shared civil-engineering structures.

use super::{Cells, make_prepared, mat, pack_grid};
use mirui_sprite_stack::{PreparedSpriteStack, SparseLevel};

macro_rules! static_stack {
    ($name:ident, $w:expr, $d:expr, $h:expr, $pivot_z:expr, $builder:expr) => {
        pub static $name: PreparedSpriteStack<'static> = {
            const GRID: [[[u8; $w]; $d]; $h] = $builder;
            const DATA: Cells<{ $w * $d * $h }, { $h + 1 }> = pack_grid(GRID);
            const LEVELS: [SparseLevel<'static>; 1] =
                [SparseLevel::new(1, &DATA.offsets, DATA.cells.split_at(DATA.used).0).unwrap()];
            make_prepared(
                [$w as u16, $d as u16, $h as u16],
                [$w as i32 * 128, $d as i32 * 128, $pivot_z],
                &LEVELS,
            )
        };
    };
}

// 1. Gracefully tapered Alpine spruce with organic layered boughs (13x13x22)
const fn build_pine() -> [[[u8; 13]; 13]; 22] {
    let mut g = [[[0xffu8; 13]; 13]; 22];
    let c = 6i32;
    let mut z = 0;
    while z < 22 {
        let mut y = 0;
        while y < 13 {
            let mut x = 0;
            while x < 13 {
                let dx = (x as i32 - c).abs();
                let dy = (y as i32 - c).abs();
                let d2 = dx * dx + dy * dy;
                if z < 4 {
                    // Slender cedar trunk with subtle flared root at z=0
                    if (z == 0 && d2 <= 2) || (z > 0 && dx == 0 && dy == 0) {
                        g[z][y][x] = mat::WOOD;
                    }
                } else if z >= 20 {
                    // Sharp pointed spire crown
                    if dx == 0 && dy == 0 {
                        g[z][y][x] = mat::FOLIAGE_MID;
                    }
                } else {
                    // Five crisp overlapping bough tiers tapering cleanly from radius 5 down to 1
                    let rel = (z - 4) as i32; // 0..15
                    let tier = rel / 3; // 0..5
                    let local = rel % 3; // 0=wide skirt, 1=mid, 2=tuck
                    let base_r = 5 - (tier * 4) / 5;
                    let r = base_r - local;
                    if r >= 0 {
                        let notch = if local == 0 && ((x ^ y) & 1) == 1 && d2 > r * r - 2 {
                            1
                        } else {
                            0
                        };
                        if d2 <= r * r + 1 - notch && dx <= r && dy <= r {
                            g[z][y][x] = if local == 0 && d2 >= r * r - 1 {
                                mat::FOLIAGE_DARK
                            } else if local == 2 || (z >= 15 && d2 <= 2) {
                                mat::FOLIAGE_LIGHT
                            } else {
                                mat::FOLIAGE_MID
                            };
                        }
                    }
                }
                x += 1;
            }
            y += 1;
        }
        z += 1;
    }
    g
}

// 1b. Lush rounded broadleaf oak/willow tree for Hills & Valley (13x13x18)
const fn build_broadleaf() -> [[[u8; 13]; 13]; 18] {
    let mut g = [[[0xffu8; 13]; 13]; 18];
    let c = 6i32;
    let mut z = 0;
    while z < 18 {
        let mut y = 0;
        while y < 13 {
            let mut x = 0;
            while x < 13 {
                let dx = x as i32 - c;
                let dy = y as i32 - c;
                let d2 = dx * dx + dy * dy;
                if z < 6 && ((z == 0 && d2 <= 2) || (z > 0 && dx == 0 && dy == 0)) {
                    g[z][y][x] = mat::WOOD;
                }
                if z >= 5 {
                    // Three overlapping organic canopy lobes for picturesque silhouette
                    let dz0 = z as i32 - 11;
                    let l0 = dx * dx + dy * dy + dz0 * dz0 * 2 <= 30;
                    let dx1 = dx - 2;
                    let dy1 = dy + 1;
                    let dz1 = z as i32 - 9;
                    let l1 = dx1 * dx1 + dy1 * dy1 + dz1 * dz1 * 2 <= 16;
                    let dx2 = dx + 2;
                    let dy2 = dy - 1;
                    let dz2 = z as i32 - 10;
                    let l2 = dx2 * dx2 + dy2 * dy2 + dz2 * dz2 * 2 <= 16;
                    if l0 || l1 || l2 {
                        g[z][y][x] = if z >= 13 || (z >= 11 && dx + dy > 1) {
                            mat::FOLIAGE_LIGHT
                        } else if z <= 7 || dx + dy < -3 {
                            mat::FOLIAGE_DARK
                        } else {
                            mat::FOLIAGE_MID
                        };
                    }
                }
                x += 1;
            }
            y += 1;
        }
        z += 1;
    }
    g
}

// 1c. Dry-stacked countryside fieldstone wall for Hills (4x14x5)
const fn build_stone_wall() -> [[[u8; 4]; 14]; 5] {
    let mut g = [[[0xffu8; 4]; 14]; 5];
    let mut z = 0;
    while z < 5 {
        let mut y = 0;
        while y < 14 {
            let mut x = 0;
            while x < 4 {
                let is_cap = z == 4 && (x == 1 || x == 2);
                let is_body = z < 4 && (z < 3 || (x >= 1 && x <= 2));
                if is_body || is_cap {
                    let stone_var = (x * 3 + y * 5 + z * 7) % 5;
                    g[z][y][x] = if z == 4 || stone_var <= 2 {
                        mat::STONE_LIGHT
                    } else {
                        mat::STONE_DARK
                    };
                }
                x += 1;
            }
            y += 1;
        }
        z += 1;
    }
    g
}

// 1d. Sleek blue-hour cantilevered expressway streetlamp (7x3x18)
const fn build_street_lamp() -> [[[u8; 7]; 3]; 18] {
    let mut g = [[[0xffu8; 7]; 3]; 18];
    let mut z = 0;
    while z < 18 {
        if z < 2 {
            g[z][1][0] = mat::STONE_DARK;
            g[z][1][1] = mat::STONE_DARK;
        } else if z < 17 {
            g[z][1][1] = mat::TITANIUM;
        }
        if z == 16 || z == 17 {
            let mut x = 1;
            while x <= 5 {
                g[z][1][x] = mat::TITANIUM;
                x += 1;
            }
        }
        if z == 15 {
            g[z][1][4] = mat::TOWER_WIN_WARM;
            g[z][1][5] = mat::TOWER_WIN_WARM;
        }
        z += 1;
    }
    g
}

// 2. Alpine red-and-white highway snow pole (3x3x12)
const fn build_snow_pole() -> [[[u8; 3]; 3]; 12] {
    let mut g = [[[0xffu8; 3]; 3]; 12];
    let mut z = 0;
    while z < 12 {
        g[z][1][1] = if z >= 9 || (z >= 4 && z <= 5) {
            mat::RED_BEACON
        } else {
            mat::SNOW_WHITE
        };
        z += 1;
    }
    g
}

// 3. Coastal sailboat with timber hull & billowing white triangular sail (11x17x18)
const fn build_sailboat() -> [[[u8; 11]; 17]; 18] {
    let mut g = [[[0xffu8; 11]; 17]; 18];
    let mut z = 0;
    while z < 18 {
        let mut y = 0;
        while y < 17 {
            let mut x = 0;
            while x < 11 {
                let dx = (x as i32 - 5).abs();
                let dy = (y as i32 - 8).abs();
                // Tapered hull (z=0..3)
                if z <= 3 {
                    let hw = if dy > 6 {
                        1
                    } else if dy > 4 {
                        2
                    } else {
                        3
                    };
                    if dx <= hw && dy <= 7 && (z < 3 || dx == hw || dy == 7) {
                        g[z][y][x] = if z == 3 { mat::SNOW_WHITE } else { mat::WOOD };
                    }
                } else {
                    // Mast at (5, 9)
                    if x == 5 && y == 9 && z <= 16 {
                        g[z][y][x] = mat::WOOD;
                    }
                    // Billowing mainsail & jib
                    let sail_span = (17 - z as i32) / 2;
                    if z >= 5 && z <= 16 && y >= 3 && y <= 14 {
                        let curve = if y >= 6 && y <= 11 { 1 } else { 0 };
                        let sx = 5 + curve;
                        if x == sx && (y as i32 - 9).abs() <= sail_span {
                            g[z][y][x] = if z == 16 {
                                mat::RED_BEACON
                            } else {
                                mat::SNOW_WHITE
                            };
                        }
                    }
                }
                x += 1;
            }
            y += 1;
        }
        z += 1;
    }
    g
}

// 4. Faceted coastal basalt sea rock (11x11x10)
const fn build_sea_rock() -> [[[u8; 11]; 11]; 10] {
    let mut g = [[[0xffu8; 11]; 11]; 10];
    let mut z = 0;
    while z < 10 {
        let mut y = 0;
        while y < 11 {
            let mut x = 0;
            while x < 11 {
                let dx = (x as i32 - 5).abs();
                let dy = (y as i32 - 5).abs();
                let r = 5 - (z as i32) / 2;
                if dx * dx + dy * dy <= r * r + ((x ^ y) as i32 & 3) {
                    g[z][y][x] = if z >= 7 {
                        mat::STONE_LIGHT
                    } else {
                        mat::STONE_DARK
                    };
                }
                x += 1;
            }
            y += 1;
        }
        z += 1;
    }
    g
}

// 5. Coastal red-and-white striped lighthouse with glowing lantern room (11x11x24)
const fn build_lighthouse() -> [[[u8; 11]; 11]; 24] {
    let mut g = [[[0xffu8; 11]; 11]; 24];
    let mut z = 0;
    while z < 24 {
        let mut y = 0;
        while y < 11 {
            let mut x = 0;
            while x < 11 {
                let dx = (x as i32 - 5).abs();
                let dy = (y as i32 - 5).abs();
                let d2 = dx * dx + dy * dy;
                if z < 3 {
                    if d2 <= 20 {
                        g[z][y][x] = mat::STONE_DARK;
                    }
                } else if z < 18 {
                    let r2 = if z < 9 {
                        13
                    } else if z < 14 {
                        9
                    } else {
                        6
                    };
                    if d2 <= r2 {
                        g[z][y][x] = if ((z - 3) / 3) % 2 == 0 {
                            mat::SNOW_WHITE
                        } else {
                            mat::RED_BEACON
                        };
                    }
                } else if z == 18 {
                    if d2 <= 10 {
                        g[z][y][x] = mat::CARBON;
                    }
                } else if z <= 21 {
                    if d2 <= 5 {
                        g[z][y][x] = mat::HEADLIGHT;
                    }
                } else if d2 <= (24 - z as i32) * 2 {
                    g[z][y][x] = mat::RED_BEACON;
                }
                x += 1;
            }
            y += 1;
        }
        z += 1;
    }
    g
}

// 6. Desert saguaro cactus with asymmetric dual arms (11x5x18)
const fn build_cactus() -> [[[u8; 11]; 5]; 18] {
    let mut g = [[[0xffu8; 11]; 5]; 18];
    let mut z = 0;
    while z < 18 {
        // Central trunk (x=4..6, y=1..3)
        if z < 17 {
            g[z][2][4] = mat::FOLIAGE_DARK;
            g[z][2][5] = mat::FOLIAGE_MID;
            g[z][2][6] = mat::FOLIAGE_DARK;
            g[z][1][5] = mat::FOLIAGE_DARK;
            g[z][3][5] = mat::FOLIAGE_MID;
        } else {
            g[z][2][5] = mat::FOLIAGE_MID;
        }
        // Left arm (z=6..14)
        if z == 6 || z == 7 {
            g[z][2][2] = mat::FOLIAGE_MID;
            g[z][2][3] = mat::FOLIAGE_DARK;
        }
        if z >= 7 && z <= 13 {
            g[z][2][1] = mat::FOLIAGE_MID;
            g[z][2][2] = mat::FOLIAGE_DARK;
        }
        // Right arm (z=9..16)
        if z == 9 || z == 10 {
            g[z][2][7] = mat::FOLIAGE_DARK;
            g[z][2][8] = mat::FOLIAGE_MID;
        }
        if z >= 10 && z <= 15 {
            g[z][2][8] = mat::FOLIAGE_DARK;
            g[z][2][9] = mat::FOLIAGE_MID;
        }
        z += 1;
    }
    g
}

// 7. Desert weathered twin-post road sign (11x3x13)
const fn build_road_sign() -> [[[u8; 11]; 3]; 13] {
    let mut g = [[[0xffu8; 11]; 3]; 13];
    let mut z = 0;
    while z < 13 {
        if z < 11 {
            g[z][1][2] = mat::WOOD;
            g[z][1][8] = mat::WOOD;
        }
        if z >= 7 && z <= 12 {
            let mut x = 1;
            while x <= 9 {
                g[z][1][x] = if z == 7 || z == 12 || x == 1 || x == 9 {
                    mat::STONE_DARK
                } else if z == 9 && x >= 3 && x <= 7 {
                    mat::SNOW_WHITE
                } else {
                    mat::RUST_SIGN
                };
                x += 1;
            }
        }
        z += 1;
    }
    g
}

// 8. Desert rolling tumbleweed (7x7x7)
const fn build_tumbleweed() -> [[[u8; 7]; 7]; 7] {
    let mut g = [[[0xffu8; 7]; 7]; 7];
    let mut z = 0;
    while z < 7 {
        let mut y = 0;
        while y < 7 {
            let mut x = 0;
            while x < 7 {
                let dx = x as i32 - 3;
                let dy = y as i32 - 3;
                let dz = z as i32 - 3;
                let d2 = dx * dx + dy * dy + dz * dz;
                if d2 <= 10 && (d2 >= 4 || (x + y + z) % 2 == 0) {
                    g[z][y][x] = if (x ^ y ^ z) & 1 == 0 {
                        mat::RUST_SIGN
                    } else {
                        mat::WOOD
                    };
                }
                x += 1;
            }
            y += 1;
        }
        z += 1;
    }
    g
}

// 9. Blue-hour stepped skyline tower with lit amber & cyan windows + rooftop antenna (14x14x32)
const fn build_city_tower() -> [[[u8; 14]; 14]; 32] {
    let mut g = [[[0xffu8; 14]; 14]; 32];
    let mut z = 0;
    while z < 32 {
        let inset: usize = if z < 18 {
            0
        } else if z < 26 {
            2
        } else if z < 29 {
            4
        } else {
            6
        };
        let mut y = inset;
        while y < 14 - inset {
            let mut x = inset;
            while x < 14 - inset {
                if z >= 29 {
                    // Rooftop spire & beacon
                    if x == 6 && y == 6 {
                        g[z][y][x] = if z == 31 {
                            mat::RED_BEACON
                        } else {
                            mat::TITANIUM
                        };
                    }
                } else {
                    let on_edge =
                        x == inset || x + 1 == 14 - inset || y == inset || y + 1 == 14 - inset;
                    let is_window_row = z >= 2 && z < 26 && z % 3 != 0;
                    let is_window_col = (x + y).is_multiple_of(2);
                    if on_edge && is_window_row && is_window_col {
                        let pattern = (x * 7 + y * 13 + z * 5) % 11;
                        g[z][y][x] = if pattern < 4 {
                            mat::TOWER_WIN_WARM
                        } else if pattern < 7 {
                            mat::TOWER_WIN_CYAN
                        } else {
                            mat::TOWER_BODY
                        };
                    } else if on_edge || z == 17 || z == 25 || z == 28 {
                        g[z][y][x] = if z == 28 && x == 4 && y == 4 {
                            mat::TITANIUM
                        } else {
                            mat::TOWER_BODY
                        };
                    }
                }
                x += 1;
            }
            y += 1;
        }
        z += 1;
    }
    g
}

// 10. Elevated city metro carriage with illuminated panoramic windows (10x24x10)
const fn build_metro_car() -> [[[u8; 10]; 24]; 10] {
    let mut g = [[[0xffu8; 10]; 24]; 10];
    let mut z = 0;
    while z < 10 {
        let mut y = 0;
        while y < 24 {
            let mut x = 1;
            while x < 9 {
                let is_nose = y == 0 || y == 23;
                if z == 0 {
                    if x >= 2 && x <= 7 && y >= 2 && y <= 21 {
                        g[z][y][x] = mat::CARBON;
                    }
                } else if z <= 8 {
                    let is_side = x == 1 || x == 8;
                    if is_nose && z >= 3 && z <= 6 && x >= 3 && x <= 6 {
                        g[z][y][x] = if y == 0 {
                            mat::HEADLIGHT
                        } else {
                            mat::TAILLIGHT
                        };
                    } else if is_side && z >= 4 && z <= 6 && y % 4 != 0 {
                        g[z][y][x] = mat::TOWER_WIN_CYAN;
                    } else if z == 3 && is_side {
                        g[z][y][x] = mat::BODY_STRIPE;
                    } else if z == 8 || is_side || is_nose {
                        g[z][y][x] = mat::STONE_LIGHT;
                    }
                } else if x >= 2 && x <= 7 && y >= 2 && y <= 21 {
                    g[z][y][x] = mat::TITANIUM;
                }
                x += 1;
            }
            y += 1;
        }
        z += 1;
    }
    g
}

// 11. Heaven multi-tiered sanctuary pagoda with upturned golden eaves & vermilion pillars (16x16x24)
const fn build_heaven_pagoda() -> [[[u8; 16]; 16]; 24] {
    let mut g = [[[0xffu8; 16]; 16]; 24];
    let mut z = 0;
    while z < 24 {
        let mut y = 0;
        while y < 16 {
            let mut x = 0;
            while x < 16 {
                let dx = if x < 8 { 7 - x } else { x - 8 };
                let dy = if y < 8 { 7 - y } else { y - 8 };
                let m = if dx > dy { dx } else { dy };
                // Stone terrace base
                if z < 3 {
                    if m <= 6 {
                        g[z][y][x] = mat::STONE_LIGHT;
                    }
                } else if z < 8 {
                    // First floor vermilion pillars & pale walls
                    if (dx == 4 && dy == 4) || (m == 4 && z == 7) {
                        g[z][y][x] = mat::VERMILION;
                    } else if m <= 3 {
                        g[z][y][x] = mat::SNOW_WHITE;
                    }
                } else if z == 8 || z == 9 {
                    // First upturned golden eave
                    let r = if z == 8 { 7 } else { 5 };
                    if m <= r {
                        g[z][y][x] = if m == r {
                            mat::GOLD_ACCENT
                        } else {
                            mat::STONE_LIGHT
                        };
                    }
                } else if z < 15 {
                    // Second tier
                    if dx == 3 && dy == 3 {
                        g[z][y][x] = mat::VERMILION;
                    } else if m <= 2 {
                        g[z][y][x] = mat::SNOW_WHITE;
                    }
                } else if z <= 17 {
                    let r = 6 - (z - 15);
                    if m <= r {
                        g[z][y][x] = if m == r {
                            mat::GOLD_ACCENT
                        } else {
                            mat::STONE_LIGHT
                        };
                    }
                } else if z <= 23 && dx == 0 && dy == 0 {
                    g[z][y][x] = mat::GOLD_ACCENT;
                }
                x += 1;
            }
            y += 1;
        }
        z += 1;
    }
    g
}

// 12. Gliding cloud-sea white crane with black wingtips (15x11x5)
const fn build_crane() -> [[[u8; 15]; 11]; 5] {
    let mut g = [[[0xffu8; 15]; 11]; 5];
    // Long slender white neck & body along y=1..10, x=7
    let mut y = 1;
    while y <= 9 {
        g[2][y][7] = if y == 9 {
            mat::RED_BEACON
        } else {
            mat::SNOW_WHITE
        };
        y += 1;
    }
    // Outstretched sweeping wings
    let mut x = 0;
    while x < 15 {
        let dx = (x as i32 - 7).unsigned_abs() as usize;
        let z = if dx >= 5 { 3 } else { 2 };
        let y_wing = 5 - (dx / 3);
        g[z][y_wing][x] = if dx >= 5 {
            mat::CARBON
        } else {
            mat::SNOW_WHITE
        };
        if dx <= 4 {
            g[z][y_wing + 1][x] = mat::SNOW_WHITE;
        }
        x += 1;
    }
    g
}

// 13. Upside-Down corkscrew red-beacon gantry arch (24x4x18)
const fn build_corkscrew_arch() -> [[[u8; 24]; 4]; 18] {
    let mut g = [[[0xffu8; 24]; 4]; 18];
    let mut z = 0;
    while z < 18 {
        // Left and right industrial dark pillars framing the road
        let mut x = 0;
        while x < 24 {
            let is_pillar = x <= 1 || x >= 22;
            let is_beam = z >= 15 && z <= 16;
            if is_pillar && z < 17 {
                g[z][1][x] = if z % 4 == 2 && (x == 1 || x == 22) {
                    mat::RIFT_GLOW
                } else {
                    mat::DARK_RIFT
                };
                g[z][2][x] = mat::DARK_RIFT;
            }
            if is_beam {
                g[z][1][x] = if x == 4 || x == 11 || x == 12 || x == 19 {
                    mat::RIFT_GLOW
                } else {
                    mat::DARK_RIFT
                };
                g[z][2][x] = mat::DARK_RIFT;
            }
            x += 1;
        }
        z += 1;
    }
    g
}

// 14. Upside-Down sinuous obsidian tentacle with crimson veins (9x9x22)
const fn build_tentacle() -> [[[u8; 9]; 9]; 22] {
    let mut g = [[[0xffu8; 9]; 9]; 22];
    let mut z = 0;
    while z < 22 {
        let cx = 4 + if z > 12 {
            1
        } else if z > 6 {
            -1
        } else {
            0
        };
        let cy = 4 + if z > 15 { -1 } else { 0 };
        let r = if z < 6 {
            2
        } else if z < 15 {
            1
        } else {
            0
        };
        let mut y = 0;
        while y < 9 {
            let mut x = 0;
            while x < 9 {
                let dx = (x as i32 - cx).abs();
                let dy = (y as i32 - cy).abs();
                if dx + dy <= r {
                    g[z][y][x] = if z % 3 == 0 && dx == r {
                        mat::RIFT_GLOW
                    } else {
                        mat::DARK_RIFT
                    };
                }
                x += 1;
            }
            y += 1;
        }
        z += 1;
    }
    g
}

// 15. Upside-Down glowing spore pod (9x9x9)
const fn build_spore_pod() -> [[[u8; 9]; 9]; 9] {
    let mut g = [[[0xffu8; 9]; 9]; 9];
    let mut z = 0;
    while z < 9 {
        let mut y = 0;
        while y < 9 {
            let mut x = 0;
            while x < 9 {
                let dx = x as i32 - 4;
                let dy = y as i32 - 4;
                let dz = z as i32 - 4;
                let d2 = dx * dx + dy * dy + dz * dz;
                if d2 <= 12 {
                    g[z][y][x] = if z >= 5 && d2 <= 6 {
                        mat::RIFT_GLOW
                    } else {
                        mat::DARK_RIFT
                    };
                }
                x += 1;
            }
            y += 1;
        }
        z += 1;
    }
    g
}

// 16. Architectural Y-column highway viaduct pier (16x6x20)
const fn build_bridge_pier() -> [[[u8; 16]; 6]; 20] {
    let mut g = [[[0xffu8; 16]; 6]; 20];
    let mut z = 0;
    while z < 20 {
        let mut y = 1;
        while y <= 4 {
            let mut x = 0;
            while x < 16 {
                if z >= 17 {
                    // Wide hammerhead cap beam supporting the bridge deck
                    g[z][y][x] = mat::STONE_LIGHT;
                } else if z >= 13 {
                    let spread = (z - 12) + 2;
                    let dx = if x < 8 { 7 - x } else { x - 8 };
                    if dx <= spread {
                        g[z][y][x] = mat::STONE_LIGHT;
                    }
                } else if x >= 6 && x <= 9 && y >= 2 && y <= 3 {
                    g[z][y][x] = if x == 6 || x == 9 {
                        mat::STONE_DARK
                    } else {
                        mat::STONE_LIGHT
                    };
                }
                x += 1;
            }
            y += 1;
        }
        z += 1;
    }
    g
}

// 17. Monumental chamfered concrete tunnel portal (24x6x16)
const fn build_tunnel_portal() -> [[[u8; 24]; 6]; 16] {
    let mut g = [[[0xffu8; 24]; 6]; 16];
    let mut z = 0;
    while z < 16 {
        let mut y = 0;
        while y < 6 {
            let mut x = 0;
            while x < 24 {
                let dx = if x < 12 { 11 - x } else { x - 12 };
                // Hollow arched tunnel bore in the center (dx < 8, z < 10)
                let in_bore = dx < 8 && (z < 8 || (z < 11 && dx + (z - 7) < 8));
                if !in_bore {
                    let is_lamp = (y == 0 || y == 5) && z == 11 && (dx == 6 || dx == 7);
                    g[z][y][x] = if is_lamp {
                        mat::HEADLIGHT
                    } else if z >= 14 || dx >= 10 {
                        mat::STONE_DARK
                    } else {
                        mat::STONE_LIGHT
                    };
                }
                x += 1;
            }
            y += 1;
        }
        z += 1;
    }
    g
}

// 18. Subterranean glowing crystal cluster for Cavern (11x11x16)
const fn build_crystal_cluster() -> [[[u8; 11]; 11]; 16] {
    let mut g = [[[0xffu8; 11]; 11]; 16];
    let mut z = 0;
    while z < 16 {
        let mut y = 0;
        while y < 11 {
            let mut x = 0;
            while x < 11 {
                let dx = x as i32 - 5;
                let dy = y as i32 - 5;
                // Dark stone base
                if z < 3 && dx * dx + dy * dy <= 16 {
                    g[z][y][x] = mat::STONE_DARK;
                }
                // Tall central cyan prism (z=1..15)
                let cr = if z < 11 { 1 } else { 0 };
                if z >= 1 && (dx.abs() + dy.abs()) <= cr {
                    g[z][y][x] = mat::CRYSTAL_CYAN;
                }
                // Secondary leaning violet prism (z=1..11)
                let vx = dx - (2 + (z as i32) / 5);
                let vy = dy + 1;
                if z >= 1 && z <= 11 && (vx.abs() + vy.abs()) <= if z < 9 { 1 } else { 0 } {
                    g[z][y][x] = mat::CRYSTAL_VIOLET;
                }
                // Third low cyan shard (z=1..9)
                let sx = dx + 2 + (z as i32) / 5;
                let sy = dy - 2;
                if z >= 1 && z <= 9 && sx == 0 && sy == 0 {
                    g[z][y][x] = mat::CRYSTAL_CYAN;
                }
                x += 1;
            }
            y += 1;
        }
        z += 1;
    }
    g
}

// 19. Warm roadside iron brazier torch for Cavern & Inferno (3x3x11)
const fn build_road_torch() -> [[[u8; 3]; 3]; 11] {
    let mut g = [[[0xffu8; 3]; 3]; 11];
    let mut z = 0;
    while z < 11 {
        if z < 8 {
            g[z][1][1] = mat::CARBON;
        } else if z == 8 {
            g[z][1][0] = mat::STONE_DARK;
            g[z][1][1] = mat::STONE_DARK;
            g[z][1][2] = mat::STONE_DARK;
            g[z][0][1] = mat::STONE_DARK;
            g[z][2][1] = mat::STONE_DARK;
        } else if z == 9 {
            g[z][1][1] = mat::TOWER_WIN_WARM;
            g[z][1][0] = mat::LAVA_CORE;
            g[z][1][2] = mat::LAVA_CORE;
        } else {
            g[z][1][1] = mat::HEADLIGHT;
        }
        z += 1;
    }
    g
}

// 20. Jagged hexagonal volcanic basalt spire with glowing magma base for Inferno (11x11x22)
const fn build_basalt_spire() -> [[[u8; 11]; 11]; 22] {
    let mut g = [[[0xffu8; 11]; 11]; 22];
    let mut z = 0;
    while z < 22 {
        let mut y = 0;
        while y < 11 {
            let mut x = 0;
            while x < 11 {
                let dx = (x as i32 - 5).abs();
                let dy = (y as i32 - 5).abs();
                let dist = dx + dy;
                let max_r = 5 - (z as i32) / 4;
                if dist <= max_r && dx <= max_r && dy <= max_r {
                    g[z][y][x] = if z <= 2 && dist >= max_r - 1 {
                        mat::LAVA_CORE
                    } else if z >= 15 && dist == max_r {
                        mat::STONE_DARK
                    } else {
                        mat::DARK_RIFT
                    };
                }
                x += 1;
            }
            y += 1;
        }
        z += 1;
    }
    g
}

// 21. Sinuous underwater kelp stalk with swaying fronds for Abyss (7x7x20)
const fn build_kelp_stalk() -> [[[u8; 7]; 7]; 20] {
    let mut g = [[[0xffu8; 7]; 7]; 20];
    let mut z = 0;
    while z < 20 {
        let cx: usize = if z % 8 < 4 { 3 } else { 4 };
        let cy: usize = if (z + 2) % 8 < 4 { 3 } else { 2 };
        g[z][cy][cx] = mat::FOLIAGE_DARK;
        if z >= 3 && z % 3 == 0 {
            if cx + 1 < 7 {
                g[z][cy][cx + 1] = mat::FOLIAGE_MID;
            }
            if cx > 0 && z % 6 == 0 {
                g[z][cy][cx - 1] = mat::FOLIAGE_MID;
            }
        }
        if z >= 5 && z % 4 == 2 && cy + 1 < 7 {
            g[z][cy + 1][cx] = mat::FOLIAGE_LIGHT;
        }
        z += 1;
    }
    g
}

// 22. Bioluminescent deep-sea fish for Abyss schools (3x9x5)
const fn build_glow_fish() -> [[[u8; 3]; 9]; 5] {
    let mut g = [[[0xffu8; 3]; 9]; 5];
    let mut y = 1;
    while y <= 7 {
        g[2][y][1] = if y <= 2 || y >= 6 {
            mat::CRYSTAL_CYAN
        } else {
            mat::TOWER_WIN_CYAN
        };
        if y >= 2 && y <= 5 {
            g[3][y][1] = mat::CRYSTAL_CYAN;
            g[1][y][1] = mat::TOWER_BODY;
        }
        y += 1;
    }
    g[3][8][1] = mat::CRYSTAL_CYAN;
    g[1][8][1] = mat::CRYSTAL_CYAN;
    g[2][0][1] = mat::SNOW_WHITE;
    g
}

// 23. Luminous orbital skyway parapet bollard for Space (3x3x8)
const fn build_space_bollard() -> [[[u8; 3]; 3]; 8] {
    let mut g = [[[0xffu8; 3]; 3]; 8];
    let mut z = 0;
    while z < 8 {
        g[z][1][1] = if z >= 6 {
            mat::CRYSTAL_CYAN
        } else if z == 5 {
            mat::SNOW_WHITE
        } else {
            mat::TITANIUM
        };
        z += 1;
    }
    g
}

// 24. Sleek retro touring sedan for oncoming & highway traffic (14x26x9, y=0 is front nose)
const fn build_traffic_car() -> [[[u8; 14]; 26]; 9] {
    let mut g = [[[0xffu8; 14]; 26]; 9];
    let mut z = 0;
    while z < 9 {
        let mut y = 0;
        while y < 26 {
            let mut x = 0;
            while x < 14 {
                let dx = if x < 7 { 6 - x } else { x - 7 }; // 0..6
                let in_wheel_y = (y >= 4 && y <= 8) || (y >= 17 && y <= 21);
                if z <= 2 && in_wheel_y && dx >= 5 {
                    // Four dark tires tucked in the wheel wells
                    g[z][y][x] = if z == 1 && dx == 6 && (y == 6 || y == 19) {
                        mat::TITANIUM
                    } else {
                        mat::TIRE
                    };
                } else if z >= 1 && z <= 4 && dx <= 5 && y >= 1 && y <= 24 {
                    // Sculpted lower body shell
                    let taper = (y == 1 || y == 24) && dx == 5;
                    if !taper {
                        let c = if z == 1 {
                            mat::CARBON
                        } else if y == 1 && z == 3 && dx >= 3 && dx <= 4 {
                            mat::HEADLIGHT
                        } else if y == 24 && z == 3 && dx >= 2 && dx <= 4 {
                            mat::TAILLIGHT
                        } else if z == 2 && dx == 5 {
                            mat::BODY_SHADE
                        } else {
                            mat::BODY_MAIN
                        };
                        g[z][y][x] = c;
                    }
                } else if z >= 5 && z <= 8 && y >= 7 && y <= 19 {
                    // Wraparound cabin greenhouse tapering upward
                    let roof_inset = if z >= 7 { 2 } else { 1 };
                    let y_min = 7 + (z - 5);
                    let y_max = 19 - (z - 5) / 2;
                    if y >= y_min && y <= y_max && dx <= 5 - roof_inset {
                        let is_roof = z == 8 || (z == 7 && dx <= 2 && y >= 10 && y <= 16);
                        g[z][y][x] = if is_roof {
                            mat::BODY_MAIN
                        } else if y == y_min && z == 6 && dx <= 2 {
                            mat::GLASS_GLINT
                        } else {
                            mat::GLASS_DARK
                        };
                    }
                }
                x += 1;
            }
            y += 1;
        }
        z += 1;
    }
    g
}

// 25. Graceful antlered woodland deer (7x13x11, y=0 is front nose)
const fn build_deer() -> [[[u8; 7]; 13]; 11] {
    let mut g = [[[0xffu8; 7]; 13]; 11];
    // Four slender legs (z=0..4)
    let mut z = 0;
    while z < 5 {
        g[z][4][2] = mat::WOOD;
        g[z][4][4] = mat::WOOD;
        g[z][10][2] = mat::WOOD;
        g[z][10][4] = mat::WOOD;
        z += 1;
    }
    // Torso (z=4..7, y=3..11, x=2..5)
    let mut tz = 4;
    while tz <= 6 {
        let mut y = 3;
        while y <= 10 {
            let mut x = 2;
            while x <= 4 {
                g[tz][y][x] = if tz == 4 { mat::WOOD } else { mat::CABIN_SEAT };
                x += 1;
            }
            y += 1;
        }
        tz += 1;
    }
    // White tail flag
    g[6][11][3] = mat::SNOW_WHITE;
    // Neck & head (z=6..9, y=1..4)
    g[6][3][3] = mat::CABIN_SEAT;
    g[7][2][3] = mat::CABIN_SEAT;
    g[7][3][3] = mat::CABIN_SEAT;
    g[8][1][3] = mat::WOOD;
    g[8][2][3] = mat::CABIN_SEAT;
    // Branching antlers (z=9..10)
    g[9][2][2] = mat::STONE_LIGHT;
    g[9][2][4] = mat::STONE_LIGHT;
    g[10][2][1] = mat::STONE_LIGHT;
    g[10][2][5] = mat::STONE_LIGHT;
    g[10][3][2] = mat::STONE_LIGHT;
    g[10][3][4] = mat::STONE_LIGHT;
    g
}

// 26. Swept-wing gliding bird / bat silhouette (9x7x3)
const fn build_bird() -> [[[u8; 9]; 7]; 3] {
    let mut g = [[[0xffu8; 9]; 7]; 3];
    // Body along x=4, y=1..5
    let mut y = 1;
    while y <= 5 {
        g[1][y][4] = mat::SNOW_WHITE;
        y += 1;
    }
    // Swept wings
    g[1][2][3] = mat::SNOW_WHITE;
    g[1][2][5] = mat::SNOW_WHITE;
    g[1][3][2] = mat::SNOW_WHITE;
    g[1][3][6] = mat::SNOW_WHITE;
    g[2][3][1] = mat::CARBON;
    g[2][3][7] = mat::CARBON;
    g[2][4][0] = mat::CARBON;
    g[2][4][8] = mat::CARBON;
    g
}

static_stack!(TRAFFIC_CAR, 14, 26, 9, 0, build_traffic_car());
static_stack!(DEER, 7, 13, 11, 0, build_deer());
static_stack!(BIRD, 9, 7, 3, 3 * 128, build_bird());
static_stack!(PINE_TREE, 13, 13, 22, 0, build_pine());
static_stack!(BROADLEAF_TREE, 13, 13, 18, 0, build_broadleaf());
static_stack!(STONE_WALL, 4, 14, 5, 0, build_stone_wall());
static_stack!(SNOW_POLE, 3, 3, 12, 0, build_snow_pole());
static_stack!(STREET_LAMP, 7, 3, 18, 0, build_street_lamp());
static_stack!(SAILBOAT, 11, 17, 18, 0, build_sailboat());
static_stack!(SEA_ROCK, 11, 11, 10, 0, build_sea_rock());
static_stack!(LIGHTHOUSE, 11, 11, 24, 0, build_lighthouse());
static_stack!(CACTUS, 11, 5, 18, 0, build_cactus());
static_stack!(ROAD_SIGN, 11, 3, 13, 0, build_road_sign());
static_stack!(TUMBLEWEED, 7, 7, 7, 7 * 128, build_tumbleweed());
static_stack!(CITY_TOWER, 14, 14, 32, 0, build_city_tower());
static_stack!(METRO_CAR, 10, 24, 10, 0, build_metro_car());
static_stack!(CRYSTAL_CLUSTER, 11, 11, 16, 0, build_crystal_cluster());
static_stack!(ROAD_TORCH, 3, 3, 11, 0, build_road_torch());
static_stack!(BASALT_SPIRE, 11, 11, 22, 0, build_basalt_spire());
static_stack!(KELP_STALK, 7, 7, 20, 0, build_kelp_stalk());
static_stack!(GLOW_FISH, 3, 9, 5, 5 * 128, build_glow_fish());
static_stack!(HEAVEN_PAGODA, 16, 16, 24, 0, build_heaven_pagoda());
static_stack!(CRANE, 15, 11, 5, 5 * 128, build_crane());
static_stack!(SPACE_BOLLARD, 3, 3, 8, 0, build_space_bollard());
static_stack!(CORKSCREW_ARCH, 24, 4, 18, 0, build_corkscrew_arch());
static_stack!(TENTACLE, 9, 9, 22, 0, build_tentacle());
static_stack!(SPORE_POD, 9, 9, 9, 0, build_spore_pod());
static_stack!(BRIDGE_PIER, 16, 6, 20, 20 * 256, build_bridge_pier());
static_stack!(TUNNEL_PORTAL, 24, 6, 16, 0, build_tunnel_portal());
