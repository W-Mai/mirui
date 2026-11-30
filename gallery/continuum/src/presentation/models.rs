use mirui::render::RenderError;
use mirui_sprite_stack::{PreparedSpriteStack, SolidStack, SparseLevel, StackSample};

pub mod car;
pub mod landmarks;

pub const EMPTY: StackSample = StackSample {
    x: 0,
    y: 0,
    color: 0,
};

/// Shared 28-color indexed material table for all procedural Continuum `SolidStack` models.
/// Colors are chosen so both native Voxel shading and Ink/Qianjiang/Blueprint post-passes read cleanly.
pub mod mat {
    pub const BODY_MAIN: u8 = 0; // Pearl ivory GT paint
    pub const BODY_SHADE: u8 = 1; // Cool silver-ivory lower contour
    pub const BODY_STRIPE: u8 = 2; // Racing vermilion stripe / accent
    pub const CARBON: u8 = 3; // Matte carbon splitter / diffuser / vents
    pub const GLASS_DARK: u8 = 4; // Smoked wraparound canopy
    pub const GLASS_GLINT: u8 = 5; // Cyan-silver canopy highlight
    pub const TITANIUM: u8 = 6; // Brushed alloy trim / exhaust / rim
    pub const TIRE: u8 = 7; // Deep charcoal rubber tire
    pub const HEADLIGHT: u8 = 8; // Warm xenon DRL blade
    pub const TAILLIGHT: u8 = 9; // Continuous ruby LED lightbar
    pub const HOVER_RING: u8 = 10; // Luminous cyan-aqua hover thruster ring
    pub const ENGINE_GLOW: u8 = 11; // Subtle amber-gold louver spine glow

    // World landmark materials
    pub const WOOD: u8 = 12; // Bark / hulls / poles
    pub const FOLIAGE_DARK: u8 = 13; // Deep conifer / cactus shade
    pub const FOLIAGE_MID: u8 = 14; // Pine / desert sage green
    pub const SNOW_WHITE: u8 = 15; // Snow cap / sails / crane wings
    pub const STONE_DARK: u8 = 16; // Basalt / asphalt / shadow concrete
    pub const STONE_LIGHT: u8 = 17; // Architectural concrete / pier / pagoda stone
    pub const GOLD_ACCENT: u8 = 18; // Pagoda roof gold / desert brass / window warm
    pub const TOWER_BODY: u8 = 19; // Blue-hour dark slate skyscraper facade
    pub const TOWER_WIN_WARM: u8 = 20; // Lit apartment amber window
    pub const TOWER_WIN_CYAN: u8 = 21; // Lit cyan office / metro window
    pub const RED_BEACON: u8 = 22; // Lighthouse stripe / snow pole / corkscrew beacon
    pub const DARK_RIFT: u8 = 23; // Upside-Down obsidian vine / tentacle
    pub const RIFT_GLOW: u8 = 24; // Upside-Down crimson vein / spore glow
    pub const RUST_SIGN: u8 = 25; // Desert weathered signboard
    pub const VERMILION: u8 = 26; // Heaven pavilion pillar red
    pub const CABIN_SEAT: u8 = 27; // Interior saddle-tan seat hint
}

pub const DEFAULT_PALETTE: [[u8; 4]; 28] = [
    [242, 238, 228, 255], // 0  BODY_MAIN (Pearl Alabaster)
    [194, 198, 208, 255], // 1  BODY_SHADE
    [224, 58, 46, 255],   // 2  BODY_STRIPE (Stratos Vermilion)
    [32, 36, 44, 255],    // 3  CARBON
    [24, 34, 48, 255],    // 4  GLASS_DARK
    [136, 186, 218, 255], // 5  GLASS_GLINT
    [154, 162, 174, 255], // 6  TITANIUM
    [22, 24, 28, 255],    // 7  TIRE
    [255, 246, 206, 255], // 8  HEADLIGHT
    [248, 46, 52, 255],   // 9  TAILLIGHT
    [72, 234, 252, 255],  // 10 HOVER_RING
    [252, 178, 66, 255],  // 11 ENGINE_GLOW
    [104, 68, 44, 255],   // 12 WOOD
    [38, 72, 52, 255],    // 13 FOLIAGE_DARK
    [66, 114, 74, 255],   // 14 FOLIAGE_MID
    [242, 246, 250, 255], // 15 SNOW_WHITE
    [68, 74, 84, 255],    // 16 STONE_DARK
    [176, 178, 182, 255], // 17 STONE_LIGHT
    [242, 196, 78, 255],  // 18 GOLD_ACCENT
    [36, 46, 68, 255],    // 19 TOWER_BODY
    [255, 206, 112, 255], // 20 TOWER_WIN_WARM
    [98, 224, 248, 255],  // 21 TOWER_WIN_CYAN
    [238, 62, 54, 255],   // 22 RED_BEACON
    [36, 22, 32, 255],    // 23 DARK_RIFT
    [255, 64, 76, 255],   // 24 RIFT_GLOW
    [186, 118, 68, 255],  // 25 RUST_SIGN
    [198, 52, 44, 255],   // 26 VERMILION
    [164, 98, 58, 255],   // 27 CABIN_SEAT
];

/// Alternate car livery palettes (same 28-entry layout, zero-alloc swap).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CarLivery {
    #[default]
    PearlIvory,
    RossoStratos,
    AlpineCobalt,
}

impl CarLivery {
    pub const fn next(self) -> Self {
        match self {
            Self::PearlIvory => Self::RossoStratos,
            Self::RossoStratos => Self::AlpineCobalt,
            Self::AlpineCobalt => Self::PearlIvory,
        }
    }

    pub const fn body_colors(self) -> ([u8; 4], [u8; 4], [u8; 4]) {
        match self {
            Self::PearlIvory => (
                [244, 240, 232, 255],
                [194, 198, 208, 255],
                [226, 56, 44, 255],
            ),
            Self::RossoStratos => ([214, 42, 38, 255], [146, 26, 28, 255], [244, 236, 214, 255]),
            Self::AlpineCobalt => ([42, 92, 168, 255], [28, 62, 118, 255], [244, 194, 82, 255]),
        }
    }
}

pub(crate) struct Cells<const SIZE: usize, const OFFSETS: usize> {
    pub cells: [StackSample; SIZE],
    pub offsets: [usize; OFFSETS],
    pub used: usize,
}

pub(crate) const fn pack_grid<
    const W: usize,
    const D: usize,
    const H: usize,
    const SIZE: usize,
    const OFFSETS: usize,
>(
    grid: [[[u8; W]; D]; H],
) -> Cells<SIZE, OFFSETS> {
    let mut data = Cells {
        cells: [EMPTY; SIZE],
        offsets: [0; OFFSETS],
        used: 0,
    };
    let mut z = 0;
    while z < H {
        let mut y = 0;
        while y < D {
            let mut x = 0;
            while x < W {
                let c = grid[z][y][x];
                if c != 0xff {
                    data.cells[data.used] = StackSample {
                        x: x as u8,
                        y: y as u8,
                        color: c,
                    };
                    data.used += 1;
                }
                x += 1;
            }
            y += 1;
        }
        data.offsets[z + 1] = data.used;
        z += 1;
    }
    data
}

pub(crate) const fn make_prepared(
    extent: [u16; 3],
    pivot_q8: [i32; 3],
    levels: &'static [SparseLevel<'static>],
) -> PreparedSpriteStack<'static> {
    PreparedSpriteStack::new(extent, pivot_q8, 256, &DEFAULT_PALETTE, levels)
        .expect("compile-time procedural voxel stack")
}

/// Pre-built closed-face `SolidStack` occupancy bank allocated once at startup.
pub struct ModelBank {
    pub car_body: SolidStack<'static>,
    pub wheel_pod: SolidStack<'static>,
    pub pine_tree: SolidStack<'static>,
    pub snow_pole: SolidStack<'static>,
    pub sailboat: SolidStack<'static>,
    pub sea_rock: SolidStack<'static>,
    pub lighthouse: SolidStack<'static>,
    pub cactus: SolidStack<'static>,
    pub road_sign: SolidStack<'static>,
    pub tumbleweed: SolidStack<'static>,
    pub city_tower: SolidStack<'static>,
    pub metro_car: SolidStack<'static>,
    pub heaven_pagoda: SolidStack<'static>,
    pub crane: SolidStack<'static>,
    pub corkscrew_arch: SolidStack<'static>,
    pub tentacle: SolidStack<'static>,
    pub spore_pod: SolidStack<'static>,
    pub bridge_pier: SolidStack<'static>,
    pub tunnel_portal: SolidStack<'static>,
}

impl ModelBank {
    pub fn new() -> Result<Self, RenderError> {
        let build = |src: &'static PreparedSpriteStack<'static>| SolidStack::new(src, 16 * 1024);
        Ok(Self {
            car_body: build(&car::CAR_BODY)?,
            wheel_pod: build(&car::WHEEL_POD)?,
            pine_tree: build(&landmarks::PINE_TREE)?,
            snow_pole: build(&landmarks::SNOW_POLE)?,
            sailboat: build(&landmarks::SAILBOAT)?,
            sea_rock: build(&landmarks::SEA_ROCK)?,
            lighthouse: build(&landmarks::LIGHTHOUSE)?,
            cactus: build(&landmarks::CACTUS)?,
            road_sign: build(&landmarks::ROAD_SIGN)?,
            tumbleweed: build(&landmarks::TUMBLEWEED)?,
            city_tower: build(&landmarks::CITY_TOWER)?,
            metro_car: build(&landmarks::METRO_CAR)?,
            heaven_pagoda: build(&landmarks::HEAVEN_PAGODA)?,
            crane: build(&landmarks::CRANE)?,
            corkscrew_arch: build(&landmarks::CORKSCREW_ARCH)?,
            tentacle: build(&landmarks::TENTACLE)?,
            spore_pod: build(&landmarks::SPORE_POD)?,
            bridge_pier: build(&landmarks::BRIDGE_PIER)?,
            tunnel_portal: build(&landmarks::TUNNEL_PORTAL)?,
        })
    }
}
