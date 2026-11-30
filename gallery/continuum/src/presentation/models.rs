use mirui::render::RenderError;
use mirui_sprite_stack::{PreparedSpriteStack, SolidStack, SparseLevel, StackSample};

pub mod car;
pub mod landmarks;

pub const EMPTY: StackSample = StackSample {
    x: 0,
    y: 0,
    color: 0,
};

/// Shared 32-color indexed material table for all procedural Continuum `SolidStack` models.
/// Colors are tuned against the curated 12-world palettes so both native Voxel shading
/// and Ink/Qianjiang/Blueprint post-passes read with cohesive studio-miniature harmony.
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
    pub const FOLIAGE_DARK: u8 = 13; // Deep alpine spruce / oak shade
    pub const FOLIAGE_MID: u8 = 14; // Conifer / sage / kelp green
    pub const SNOW_WHITE: u8 = 15; // Snow cap / sails / crane wings
    pub const STONE_DARK: u8 = 16; // Basalt / shadow concrete / drystone
    pub const STONE_LIGHT: u8 = 17; // Architectural warm limestone / pier / pagoda stone
    pub const GOLD_ACCENT: u8 = 18; // Pagoda roof gold / brass / warm accent
    pub const TOWER_BODY: u8 = 19; // Blue-hour architectural slate skyscraper facade
    pub const TOWER_WIN_WARM: u8 = 20; // Lit apartment tungsten window / streetlamp
    pub const TOWER_WIN_CYAN: u8 = 21; // Lit cool office / metro window
    pub const RED_BEACON: u8 = 22; // Lighthouse stripe / snow pole / beacon
    pub const DARK_RIFT: u8 = 23; // Dead ash-slate / obsidian vine / tentacle
    pub const RIFT_GLOW: u8 = 24; // Upside-Down crimson vein / spore glow
    pub const RUST_SIGN: u8 = 25; // Desert weathered signboard
    pub const VERMILION: u8 = 26; // Heaven pavilion pillar red
    pub const CABIN_SEAT: u8 = 27; // Interior saddle-tan seat hint
    pub const FOLIAGE_LIGHT: u8 = 28; // Sunlit meadow broadleaf canopy
    pub const CRYSTAL_CYAN: u8 = 29; // Cavern crystal / abyss bioluminescence / space bollard
    pub const CRYSTAL_VIOLET: u8 = 30; // Cavern amethyst crystal prism
    pub const LAVA_CORE: u8 = 31; // Inferno magma fissure / cavern torch flame
}

pub const DEFAULT_PALETTE: [[u8; 4]; 32] = [
    [242, 238, 228, 255], // 0  BODY_MAIN (Pearl Alabaster)
    [194, 198, 206, 255], // 1  BODY_SHADE
    [218, 56, 44, 255],   // 2  BODY_STRIPE (Stratos Vermilion)
    [32, 35, 42, 255],    // 3  CARBON
    [24, 34, 48, 255],    // 4  GLASS_DARK
    [142, 188, 218, 255], // 5  GLASS_GLINT
    [158, 164, 174, 255], // 6  TITANIUM
    [22, 24, 28, 255],    // 7  TIRE
    [255, 244, 206, 255], // 8  HEADLIGHT
    [244, 48, 52, 255],   // 9  TAILLIGHT
    [76, 230, 248, 255],  // 10 HOVER_RING
    [250, 176, 68, 255],  // 11 ENGINE_GLOW
    [92, 66, 46, 255],    // 12 WOOD (weathered cedar)
    [34, 52, 27, 255],    // 13 FOLIAGE_DARK (deep alpine spruce)
    [56, 80, 42, 255],    // 14 FOLIAGE_MID (organic conifer / kelp)
    [240, 244, 248, 255], // 15 SNOW_WHITE
    [64, 62, 58, 255],    // 16 STONE_DARK (warm slate basalt)
    [168, 162, 150, 255], // 17 STONE_LIGHT (architectural limestone)
    [234, 190, 82, 255],  // 18 GOLD_ACCENT
    [34, 44, 64, 255],    // 19 TOWER_BODY (blue-hour slate)
    [255, 208, 128, 255], // 20 TOWER_WIN_WARM (tungsten amber)
    [122, 208, 232, 255], // 21 TOWER_WIN_CYAN (cool architectural glass)
    [224, 64, 52, 255],   // 22 RED_BEACON
    [34, 36, 42, 255],    // 23 DARK_RIFT (ash-obsidian)
    [244, 68, 72, 255],   // 24 RIFT_GLOW
    [176, 114, 68, 255],  // 25 RUST_SIGN
    [194, 56, 46, 255],   // 26 VERMILION
    [164, 98, 58, 255],   // 27 CABIN_SEAT
    [106, 126, 62, 255],  // 28 FOLIAGE_LIGHT (sunlit oak canopy)
    [96, 234, 236, 255],  // 29 CRYSTAL_CYAN
    [194, 120, 244, 255], // 30 CRYSTAL_VIOLET
    [255, 112, 34, 255],  // 31 LAVA_CORE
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
    pub traffic_car: SolidStack<'static>,
    pub deer: SolidStack<'static>,
    pub bird: SolidStack<'static>,
    pub pine_tree: SolidStack<'static>,
    pub broadleaf_tree: SolidStack<'static>,
    pub stone_wall: SolidStack<'static>,
    pub snow_pole: SolidStack<'static>,
    pub street_lamp: SolidStack<'static>,
    pub sailboat: SolidStack<'static>,
    pub sea_rock: SolidStack<'static>,
    pub lighthouse: SolidStack<'static>,
    pub cactus: SolidStack<'static>,
    pub road_sign: SolidStack<'static>,
    pub tumbleweed: SolidStack<'static>,
    pub city_tower: SolidStack<'static>,
    pub metro_car: SolidStack<'static>,
    pub crystal_cluster: SolidStack<'static>,
    pub road_torch: SolidStack<'static>,
    pub basalt_spire: SolidStack<'static>,
    pub kelp_stalk: SolidStack<'static>,
    pub glow_fish: SolidStack<'static>,
    pub heaven_pagoda: SolidStack<'static>,
    pub crane: SolidStack<'static>,
    pub space_bollard: SolidStack<'static>,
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
            traffic_car: build(&landmarks::TRAFFIC_CAR)?,
            deer: build(&landmarks::DEER)?,
            bird: build(&landmarks::BIRD)?,
            pine_tree: build(&landmarks::PINE_TREE)?,
            broadleaf_tree: build(&landmarks::BROADLEAF_TREE)?,
            stone_wall: build(&landmarks::STONE_WALL)?,
            snow_pole: build(&landmarks::SNOW_POLE)?,
            street_lamp: build(&landmarks::STREET_LAMP)?,
            sailboat: build(&landmarks::SAILBOAT)?,
            sea_rock: build(&landmarks::SEA_ROCK)?,
            lighthouse: build(&landmarks::LIGHTHOUSE)?,
            cactus: build(&landmarks::CACTUS)?,
            road_sign: build(&landmarks::ROAD_SIGN)?,
            tumbleweed: build(&landmarks::TUMBLEWEED)?,
            city_tower: build(&landmarks::CITY_TOWER)?,
            metro_car: build(&landmarks::METRO_CAR)?,
            crystal_cluster: build(&landmarks::CRYSTAL_CLUSTER)?,
            road_torch: build(&landmarks::ROAD_TORCH)?,
            basalt_spire: build(&landmarks::BASALT_SPIRE)?,
            kelp_stalk: build(&landmarks::KELP_STALK)?,
            glow_fish: build(&landmarks::GLOW_FISH)?,
            heaven_pagoda: build(&landmarks::HEAVEN_PAGODA)?,
            crane: build(&landmarks::CRANE)?,
            space_bollard: build(&landmarks::SPACE_BOLLARD)?,
            corkscrew_arch: build(&landmarks::CORKSCREW_ARCH)?,
            tentacle: build(&landmarks::TENTACLE)?,
            spore_pod: build(&landmarks::SPORE_POD)?,
            bridge_pier: build(&landmarks::BRIDGE_PIER)?,
            tunnel_portal: build(&landmarks::TUNNEL_PORTAL)?,
        })
    }
}
