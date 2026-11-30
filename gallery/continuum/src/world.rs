use crate::math::{fx, fxi, lerp, lerp_color, noise2, smoothstep};
use mirui::types::{Color, Fixed};

pub mod corridor;
pub mod props;
pub mod road;
pub mod terrain;

pub use corridor::shaped_ground_height;
pub use props::{PropKind, WorldProp, collect_visible_props};
pub use road::{
    ROAD_HALF_WIDTH, ROAD_RING_CAP, ROAD_STEP_M, RoadNetwork, RoadSample, RoadStructure,
    SurveyorPin,
};
pub use terrain::{TerrainMaterial, blended_terrain_height, classify_material, raw_terrain_height};

/// Twelve worlds forming a seamless loop by mileage.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
#[repr(u8)]
pub enum WorldId {
    Alpine = 0,
    Hills = 1,
    Valley = 2,
    Coast = 3,
    Desert = 4,
    City = 5,
    Cavern = 6,
    Inferno = 7,
    Abyss = 8,
    Heaven = 9,
    Space = 10,
    UpsideDown = 11,
}

impl WorldId {
    pub const ALL: [Self; 12] = [
        Self::Alpine,
        Self::Hills,
        Self::Valley,
        Self::Coast,
        Self::Desert,
        Self::City,
        Self::Cavern,
        Self::Inferno,
        Self::Abyss,
        Self::Heaven,
        Self::Space,
        Self::UpsideDown,
    ];

    /// Phase 1 curated six high-contrast worlds active in the default loop.
    pub const PHASE1_LOOP: [Self; 6] = [
        Self::Alpine,
        Self::Coast,
        Self::Desert,
        Self::City,
        Self::Heaven,
        Self::UpsideDown,
    ];

    pub const fn spec(self) -> &'static WorldSpec {
        &WORLD_SPECS[self as usize]
    }
}

/// Time-of-day sky mood for daytime worlds.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SkyMood {
    #[default]
    Noon,
    Golden,
    Grey,
}

impl SkyMood {
    pub const fn next(self) -> Self {
        match self {
            Self::Noon => Self::Golden,
            Self::Golden => Self::Grey,
            Self::Grey => Self::Noon,
        }
    }

    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::Noon => "正午",
            Self::Golden => "金暮",
            Self::Grey => "阴云",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LiquidKind {
    None,
    Water,
    Lava,
    CloudSea,
    OceanCeiling,
}

#[derive(Clone, Copy, Debug)]
pub struct WorldPalette {
    pub sky_zenith: Color,
    pub sky_mid: Color,
    pub sky_horizon: Color,
    pub fog: Color,
    pub sun: Color,
    pub shadow_tint: Color,
    pub ground_low: Color,
    pub ground_mid: Color,
    pub ground_high: Color,
    pub cliff: Color,
    pub cliff_dark: Color,
    pub sand: Color,
    pub liquid_surface: Color,
    pub liquid_deep: Color,
    pub road_deck: Color,
    pub road_shoulder: Color,
    pub road_edge: Color,
    pub road_stripe: Color,
    pub bridge_pier: Color,
    pub accent: Color,
}

impl WorldPalette {
    pub fn lerp(a: Self, b: Self, t: Fixed) -> Self {
        Self {
            sky_zenith: lerp_color(a.sky_zenith, b.sky_zenith, t),
            sky_mid: lerp_color(a.sky_mid, b.sky_mid, t),
            sky_horizon: lerp_color(a.sky_horizon, b.sky_horizon, t),
            fog: lerp_color(a.fog, b.fog, t),
            sun: lerp_color(a.sun, b.sun, t),
            shadow_tint: lerp_color(a.shadow_tint, b.shadow_tint, t),
            ground_low: lerp_color(a.ground_low, b.ground_low, t),
            ground_mid: lerp_color(a.ground_mid, b.ground_mid, t),
            ground_high: lerp_color(a.ground_high, b.ground_high, t),
            cliff: lerp_color(a.cliff, b.cliff, t),
            cliff_dark: lerp_color(a.cliff_dark, b.cliff_dark, t),
            sand: lerp_color(a.sand, b.sand, t),
            liquid_surface: lerp_color(a.liquid_surface, b.liquid_surface, t),
            liquid_deep: lerp_color(a.liquid_deep, b.liquid_deep, t),
            road_deck: lerp_color(a.road_deck, b.road_deck, t),
            road_shoulder: lerp_color(a.road_shoulder, b.road_shoulder, t),
            road_edge: lerp_color(a.road_edge, b.road_edge, t),
            road_stripe: lerp_color(a.road_stripe, b.road_stripe, t),
            bridge_pier: lerp_color(a.bridge_pier, b.bridge_pier, t),
            accent: lerp_color(a.accent, b.accent, t),
        }
    }

    pub fn apply_sky_mood(mut self, mood: SkyMood, daytime: bool) -> Self {
        if !daytime {
            return self;
        }
        match mood {
            SkyMood::Noon => self,
            SkyMood::Golden => {
                // Curated golden-hour recipe: violet-indigo zenith, peach-amber mid, molten horizon.
                self.sky_zenith = lerp_color(self.sky_zenith, Color::rgb(70, 82, 142), fx(58, 100));
                self.sky_mid = lerp_color(self.sky_mid, Color::rgb(218, 128, 86), fx(68, 100));
                self.sky_horizon =
                    lerp_color(self.sky_horizon, Color::rgb(252, 178, 104), fx(78, 100));
                self.fog = lerp_color(self.fog, Color::rgb(238, 172, 118), fx(64, 100));
                self.sun = Color::rgb(255, 204, 122);
                self.shadow_tint =
                    lerp_color(self.shadow_tint, Color::rgb(78, 72, 118), fx(60, 100));
                self
            }
            SkyMood::Grey => {
                self.sky_zenith =
                    lerp_color(self.sky_zenith, Color::rgb(130, 142, 156), fx(76, 100));
                self.sky_mid = lerp_color(self.sky_mid, Color::rgb(168, 176, 186), fx(76, 100));
                self.sky_horizon =
                    lerp_color(self.sky_horizon, Color::rgb(198, 204, 210), fx(78, 100));
                self.fog = lerp_color(self.fog, Color::rgb(186, 194, 200), fx(76, 100));
                self.sun = Color::rgb(226, 232, 238);
                self.shadow_tint =
                    lerp_color(self.shadow_tint, Color::rgb(108, 118, 130), fx(65, 100));
                self
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct WorldSpec {
    pub id: WorldId,
    pub slug: &'static str,
    pub name_zh: &'static str,
    pub name_en: &'static str,
    pub tagline_zh: &'static str,
    pub seal_zh: &'static str,
    pub daytime: bool,
    pub liquid: LiquidKind,
    pub liquid_y: Fixed,
    pub bridge_clearance: Fixed,
    pub ceiling_y: Option<Fixed>,
    pub has_corkscrew: bool,
    pub has_fields: bool,
    pub wetness: Fixed,
    pub target_speed_mps: Fixed,
    pub crest_intensity: Fixed,
    pub palette: WorldPalette,
}

const WORLD_SPECS: [WorldSpec; 12] = [
    // 0: Alpine — curated from original Continuum alpine look (olive moss, warm limestone, cool alpine snow)
    WorldSpec {
        id: WorldId::Alpine,
        slug: "alpine",
        name_zh: "山间",
        name_en: "Alpine",
        tagline_zh: "路从山里修出来",
        seal_zh: "山行",
        daytime: true,
        liquid: LiquidKind::Water,
        liquid_y: fxi(-14),
        bridge_clearance: fxi(7),
        ceiling_y: None,
        has_corkscrew: false,
        has_fields: false,
        wetness: Fixed::ZERO,
        target_speed_mps: fxi(26),
        crest_intensity: fx(3, 4),
        palette: WorldPalette {
            sky_zenith: Color::rgb(47, 99, 168),
            sky_mid: Color::rgb(98, 152, 206),
            sky_horizon: Color::rgb(196, 214, 230),
            fog: Color::rgb(184, 204, 222),
            sun: Color::rgb(255, 240, 220),
            shadow_tint: Color::rgb(70, 92, 128),
            ground_low: Color::rgb(82, 99, 47),
            ground_mid: Color::rgb(119, 116, 74),
            ground_high: Color::rgb(243, 246, 250),
            cliff: Color::rgb(138, 129, 115),
            cliff_dark: Color::rgb(78, 74, 68),
            sand: Color::rgb(149, 142, 130),
            liquid_surface: Color::rgb(63, 127, 134),
            liquid_deep: Color::rgb(18, 58, 70),
            road_deck: Color::rgb(64, 66, 72),
            road_shoulder: Color::rgb(119, 112, 95),
            road_edge: Color::rgb(228, 226, 216),
            road_stripe: Color::rgb(244, 224, 150),
            bridge_pier: Color::rgb(156, 152, 142),
            accent: Color::rgb(224, 74, 56),
        },
    },
    // 1: Hills — sunlit clover & golden wheat patchwork farmland
    WorldSpec {
        id: WorldId::Hills,
        slug: "hills",
        name_zh: "丘陵",
        name_en: "Hills",
        tagline_zh: "麦浪连阡石墙低",
        seal_zh: "丘原",
        daytime: true,
        liquid: LiquidKind::None,
        liquid_y: fxi(-40),
        bridge_clearance: fx(13, 2),
        ceiling_y: None,
        has_corkscrew: false,
        has_fields: true,
        wetness: Fixed::ZERO,
        target_speed_mps: fxi(29),
        crest_intensity: Fixed::ONE,
        palette: WorldPalette {
            sky_zenith: Color::rgb(58, 114, 180),
            sky_mid: Color::rgb(116, 166, 212),
            sky_horizon: Color::rgb(208, 224, 232),
            fog: Color::rgb(198, 214, 222),
            sun: Color::rgb(255, 240, 212),
            shadow_tint: Color::rgb(78, 102, 128),
            ground_low: Color::rgb(92, 115, 52),
            ground_mid: Color::rgb(127, 129, 71),
            ground_high: Color::rgb(188, 164, 96),
            cliff: Color::rgb(148, 138, 120),
            cliff_dark: Color::rgb(90, 83, 73),
            sand: Color::rgb(155, 147, 127),
            liquid_surface: Color::rgb(63, 127, 134),
            liquid_deep: Color::rgb(24, 68, 80),
            road_deck: Color::rgb(68, 70, 72),
            road_shoulder: Color::rgb(123, 115, 98),
            road_edge: Color::rgb(234, 230, 218),
            road_stripe: Color::rgb(242, 236, 206),
            bridge_pier: Color::rgb(156, 148, 134),
            accent: Color::rgb(232, 188, 72),
        },
    },
    // 2: Valley — damp green river valley with jade-emerald stream
    WorldSpec {
        id: WorldId::Valley,
        slug: "valley",
        name_zh: "河谷",
        name_en: "Valley",
        tagline_zh: "杨柳雾轻溪水长",
        seal_zh: "溪行",
        daytime: true,
        liquid: LiquidKind::Water,
        liquid_y: Fixed::ZERO,
        bridge_clearance: fx(13, 2),
        ceiling_y: None,
        has_corkscrew: false,
        has_fields: false,
        wetness: fx(25, 100),
        target_speed_mps: fxi(27),
        crest_intensity: fx(55, 100),
        palette: WorldPalette {
            sky_zenith: Color::rgb(65, 112, 159),
            sky_mid: Color::rgb(122, 166, 194),
            sky_horizon: Color::rgb(200, 216, 220),
            fog: Color::rgb(190, 208, 214),
            sun: Color::rgb(255, 242, 220),
            shadow_tint: Color::rgb(72, 96, 116),
            ground_low: Color::rgb(79, 107, 48),
            ground_mid: Color::rgb(112, 123, 69),
            ground_high: Color::rgb(127, 122, 110),
            cliff: Color::rgb(127, 122, 110),
            cliff_dark: Color::rgb(74, 71, 64),
            sand: Color::rgb(167, 156, 128),
            liquid_surface: Color::rgb(75, 111, 90),
            liquid_deep: Color::rgb(29, 58, 49),
            road_deck: Color::rgb(58, 62, 66),
            road_shoulder: Color::rgb(120, 113, 95),
            road_edge: Color::rgb(228, 226, 214),
            road_stripe: Color::rgb(242, 232, 190),
            bridge_pier: Color::rgb(148, 144, 134),
            accent: Color::rgb(138, 198, 142),
        },
    },
    // 3: Coast — Mediterranean limestone cliffs, warm beach sand, turquoise shelf
    WorldSpec {
        id: WorldId::Coast,
        slug: "coast",
        name_zh: "沿海",
        name_en: "Coast",
        tagline_zh: "浪拍湿滩帆在远",
        seal_zh: "观海",
        daytime: true,
        liquid: LiquidKind::Water,
        liquid_y: Fixed::ZERO,
        bridge_clearance: fx(13, 2),
        ceiling_y: None,
        has_corkscrew: false,
        has_fields: false,
        wetness: fx(15, 100),
        target_speed_mps: fxi(30),
        crest_intensity: fx(70, 100),
        palette: WorldPalette {
            sky_zenith: Color::rgb(44, 111, 176),
            sky_mid: Color::rgb(108, 168, 212),
            sky_horizon: Color::rgb(217, 232, 238),
            fog: Color::rgb(206, 224, 234),
            sun: Color::rgb(255, 246, 230),
            shadow_tint: Color::rgb(74, 104, 134),
            ground_low: Color::rgb(220, 202, 162),
            ground_mid: Color::rgb(123, 125, 69),
            ground_high: Color::rgb(143, 133, 82),
            cliff: Color::rgb(180, 167, 142),
            cliff_dark: Color::rgb(111, 103, 88),
            sand: Color::rgb(220, 202, 162),
            liquid_surface: Color::rgb(47, 142, 156),
            liquid_deep: Color::rgb(14, 61, 90),
            road_deck: Color::rgb(66, 70, 76),
            road_shoulder: Color::rgb(141, 132, 112),
            road_edge: Color::rgb(238, 234, 222),
            road_stripe: Color::rgb(248, 242, 218),
            bridge_pier: Color::rgb(182, 174, 158),
            accent: Color::rgb(244, 96, 72),
        },
    },
    // 4: Desert — Utah red sandstone mesas & sunlit ochre transverse dunes
    WorldSpec {
        id: WorldId::Desert,
        slug: "desert",
        name_zh: "沙漠",
        name_en: "Desert",
        tagline_zh: "风起沙丘路接天",
        seal_zh: "大漠",
        daytime: true,
        liquid: LiquidKind::None,
        liquid_y: fxi(-40),
        bridge_clearance: fxi(7),
        ceiling_y: None,
        has_corkscrew: false,
        has_fields: false,
        wetness: Fixed::ZERO,
        target_speed_mps: fxi(34),
        crest_intensity: fx(115, 100),
        palette: WorldPalette {
            sky_zenith: Color::rgb(59, 106, 166),
            sky_mid: Color::rgb(134, 168, 198),
            sky_horizon: Color::rgb(238, 219, 192),
            fog: Color::rgb(228, 204, 174),
            sun: Color::rgb(255, 231, 198),
            shadow_tint: Color::rgb(112, 82, 74),
            ground_low: Color::rgb(216, 181, 130),
            ground_mid: Color::rgb(201, 159, 109),
            ground_high: Color::rgb(194, 140, 95),
            cliff: Color::rgb(180, 116, 74),
            cliff_dark: Color::rgb(112, 65, 42),
            sand: Color::rgb(216, 181, 130),
            liquid_surface: Color::rgb(196, 158, 106),
            liquid_deep: Color::rgb(164, 122, 78),
            road_deck: Color::rgb(72, 68, 66),
            road_shoulder: Color::rgb(158, 129, 96),
            road_edge: Color::rgb(236, 224, 202),
            road_stripe: Color::rgb(248, 200, 92),
            bridge_pier: Color::rgb(172, 134, 98),
            accent: Color::rgb(242, 144, 54),
        },
    },
    // 5: City — cinematic Blue Hour twilight over rain-damp elevated expressway
    WorldSpec {
        id: WorldId::City,
        slug: "city",
        name_zh: "城市",
        name_en: "City",
        tagline_zh: "蓝调高架窗灯明",
        seal_zh: "夜驰",
        daytime: false,
        liquid: LiquidKind::Water,
        liquid_y: fxi(-8),
        bridge_clearance: fxi(11),
        ceiling_y: None,
        has_corkscrew: false,
        has_fields: false,
        wetness: fx(60, 100),
        target_speed_mps: fxi(31),
        crest_intensity: fx(1, 4),
        palette: WorldPalette {
            sky_zenith: Color::rgb(13, 24, 48),
            sky_mid: Color::rgb(46, 44, 78),
            sky_horizon: Color::rgb(168, 112, 96),
            fog: Color::rgb(42, 48, 72),
            sun: Color::rgb(255, 154, 98),
            shadow_tint: Color::rgb(16, 22, 42),
            ground_low: Color::rgb(52, 58, 50),
            ground_mid: Color::rgb(68, 72, 66),
            ground_high: Color::rgb(92, 90, 86),
            cliff: Color::rgb(98, 96, 92),
            cliff_dark: Color::rgb(48, 48, 52),
            sand: Color::rgb(93, 92, 88),
            liquid_surface: Color::rgb(28, 46, 76),
            liquid_deep: Color::rgb(12, 22, 44),
            road_deck: Color::rgb(36, 40, 48),
            road_shoulder: Color::rgb(88, 92, 102),
            road_edge: Color::rgb(206, 210, 220),
            road_stripe: Color::rgb(252, 206, 106),
            bridge_pier: Color::rgb(78, 82, 94),
            accent: Color::rgb(72, 224, 244),
        },
    },
    // 6: Cavern — subterranean vault starred with cyan glow-worms & floor crystals
    WorldSpec {
        id: WorldId::Cavern,
        slug: "cavern",
        name_zh: "地底",
        name_en: "Cavern",
        tagline_zh: "晶光映壁洞天深",
        seal_zh: "地脉",
        daytime: false,
        liquid: LiquidKind::Water,
        liquid_y: fxi(-10),
        bridge_clearance: fx(13, 2),
        ceiling_y: Some(fxi(68)),
        has_corkscrew: false,
        has_fields: false,
        wetness: fx(35, 100),
        target_speed_mps: fxi(25),
        crest_intensity: fx(4, 10),
        palette: WorldPalette {
            sky_zenith: Color::rgb(6, 8, 11),
            sky_mid: Color::rgb(16, 22, 26),
            sky_horizon: Color::rgb(42, 29, 20),
            fog: Color::rgb(22, 28, 30),
            sun: Color::rgb(112, 226, 220),
            shadow_tint: Color::rgb(12, 18, 22),
            ground_low: Color::rgb(59, 52, 45),
            ground_mid: Color::rgb(66, 58, 49),
            ground_high: Color::rgb(92, 82, 73),
            cliff: Color::rgb(92, 82, 73),
            cliff_dark: Color::rgb(34, 29, 26),
            sand: Color::rgb(75, 67, 57),
            liquid_surface: Color::rgb(36, 118, 128),
            liquid_deep: Color::rgb(14, 46, 54),
            road_deck: Color::rgb(48, 45, 42),
            road_shoulder: Color::rgb(82, 75, 68),
            road_edge: Color::rgb(196, 178, 146),
            road_stripe: Color::rgb(242, 202, 134),
            bridge_pier: Color::rgb(78, 72, 66),
            accent: Color::rgb(88, 242, 218),
        },
    },
    // 7: Inferno — black basalt plateaus lit from below by glowing magma rivers
    WorldSpec {
        id: WorldId::Inferno,
        slug: "inferno",
        name_zh: "地狱",
        name_en: "Inferno",
        tagline_zh: "熔流裂地火柱生",
        seal_zh: "熔途",
        daytime: false,
        liquid: LiquidKind::Lava,
        liquid_y: Fixed::ZERO,
        bridge_clearance: fxi(9),
        ceiling_y: None,
        has_corkscrew: false,
        has_fields: false,
        wetness: Fixed::ZERO,
        target_speed_mps: fxi(32),
        crest_intensity: fx(9, 10),
        palette: WorldPalette {
            sky_zenith: Color::rgb(23, 6, 3),
            sky_mid: Color::rgb(74, 18, 10),
            sky_horizon: Color::rgb(146, 46, 16),
            fog: Color::rgb(84, 24, 12),
            sun: Color::rgb(255, 106, 48),
            shadow_tint: Color::rgb(24, 8, 10),
            ground_low: Color::rgb(42, 33, 29),
            ground_mid: Color::rgb(51, 40, 34),
            ground_high: Color::rgb(70, 54, 48),
            cliff: Color::rgb(59, 43, 37),
            cliff_dark: Color::rgb(21, 15, 13),
            sand: Color::rgb(64, 41, 29),
            liquid_surface: Color::rgb(255, 106, 24),
            liquid_deep: Color::rgb(58, 12, 4),
            road_deck: Color::rgb(44, 38, 38),
            road_shoulder: Color::rgb(96, 62, 48),
            road_edge: Color::rgb(228, 138, 76),
            road_stripe: Color::rgb(255, 168, 66),
            bridge_pier: Color::rgb(52, 38, 34),
            accent: Color::rgb(255, 122, 36),
        },
    },
    // 8: Abyss — deep sea floor under glowing turquoise ocean ceiling & kelp beds
    WorldSpec {
        id: WorldId::Abyss,
        slug: "abyss",
        name_zh: "深海",
        name_en: "Abyss",
        tagline_zh: "鲸游波顶光柱垂",
        seal_zh: "潜渊",
        daytime: false,
        liquid: LiquidKind::OceanCeiling,
        liquid_y: fxi(62),
        bridge_clearance: fx(13, 2),
        ceiling_y: Some(fxi(62)),
        has_corkscrew: false,
        has_fields: false,
        wetness: fx(50, 100),
        target_speed_mps: fxi(25),
        crest_intensity: fx(45, 100),
        palette: WorldPalette {
            sky_zenith: Color::rgb(24, 112, 138),
            sky_mid: Color::rgb(11, 66, 88),
            sky_horizon: Color::rgb(13, 74, 86),
            fog: Color::rgb(10, 58, 72),
            sun: Color::rgb(143, 216, 230),
            shadow_tint: Color::rgb(6, 28, 38),
            ground_low: Color::rgb(60, 75, 73),
            ground_mid: Color::rgb(68, 84, 79),
            ground_high: Color::rgb(78, 91, 88),
            cliff: Color::rgb(66, 80, 79),
            cliff_dark: Color::rgb(31, 39, 41),
            sand: Color::rgb(91, 103, 96),
            liquid_surface: Color::rgb(42, 138, 150),
            liquid_deep: Color::rgb(6, 34, 46),
            road_deck: Color::rgb(44, 62, 68),
            road_shoulder: Color::rgb(90, 112, 112),
            road_edge: Color::rgb(152, 218, 224),
            road_stripe: Color::rgb(138, 236, 232),
            bridge_pier: Color::rgb(58, 82, 92),
            accent: Color::rgb(95, 224, 255),
        },
    },
    // 9: Heaven — granite peaks above a warm cream & lavender sea of cloud
    WorldSpec {
        id: WorldId::Heaven,
        slug: "heaven",
        name_zh: "天堂",
        name_en: "Heaven",
        tagline_zh: "云海之上鹤成行",
        seal_zh: "云游",
        daytime: true,
        liquid: LiquidKind::CloudSea,
        liquid_y: fxi(-18),
        bridge_clearance: fxi(24),
        ceiling_y: None,
        has_corkscrew: false,
        has_fields: false,
        wetness: Fixed::ZERO,
        target_speed_mps: fxi(30),
        crest_intensity: Fixed::HALF,
        palette: WorldPalette {
            sky_zenith: Color::rgb(47, 111, 196),
            sky_mid: Color::rgb(122, 174, 224),
            sky_horizon: Color::rgb(223, 230, 238),
            fog: Color::rgb(226, 232, 240),
            sun: Color::rgb(255, 233, 200),
            shadow_tint: Color::rgb(126, 138, 168),
            ground_low: Color::rgb(141, 152, 104),
            ground_mid: Color::rgb(160, 156, 118),
            ground_high: Color::rgb(214, 208, 196),
            cliff: Color::rgb(214, 208, 196),
            cliff_dark: Color::rgb(138, 133, 124),
            sand: Color::rgb(230, 224, 210),
            liquid_surface: Color::rgb(255, 244, 230),
            liquid_deep: Color::rgb(170, 178, 200),
            road_deck: Color::rgb(196, 192, 184),
            road_shoulder: Color::rgb(230, 218, 186),
            road_edge: Color::rgb(252, 248, 236),
            road_stripe: Color::rgb(232, 178, 72),
            bridge_pier: Color::rgb(212, 206, 196),
            accent: Color::rgb(246, 196, 88),
        },
    },
    // 10: Space — jet-black starfield, ringed planet, pier-less skyway over planetary clouds
    WorldSpec {
        id: WorldId::Space,
        slug: "space",
        name_zh: "太空",
        name_en: "Space",
        tagline_zh: "星河悬路环行星",
        seal_zh: "星渡",
        daytime: false,
        liquid: LiquidKind::CloudSea,
        liquid_y: fxi(-48),
        bridge_clearance: fxi(36),
        ceiling_y: None,
        has_corkscrew: false,
        has_fields: false,
        wetness: Fixed::ZERO,
        target_speed_mps: fxi(36),
        crest_intensity: fx(35, 100),
        palette: WorldPalette {
            sky_zenith: Color::rgb(2, 4, 10),
            sky_mid: Color::rgb(6, 14, 32),
            sky_horizon: Color::rgb(14, 30, 62),
            fog: Color::rgb(10, 16, 32),
            sun: Color::rgb(255, 255, 255),
            shadow_tint: Color::rgb(16, 22, 38),
            ground_low: Color::rgb(58, 60, 64),
            ground_mid: Color::rgb(74, 76, 80),
            ground_high: Color::rgb(96, 98, 106),
            cliff: Color::rgb(85, 87, 92),
            cliff_dark: Color::rgb(42, 43, 46),
            sand: Color::rgb(85, 87, 92),
            liquid_surface: Color::rgb(223, 230, 242),
            liquid_deep: Color::rgb(110, 126, 156),
            road_deck: Color::rgb(46, 50, 62),
            road_shoulder: Color::rgb(118, 134, 164),
            road_edge: Color::rgb(207, 226, 255),
            road_stripe: Color::rgb(156, 220, 255),
            bridge_pier: Color::rgb(74, 84, 108),
            accent: Color::rgb(144, 224, 255),
        },
    },
    // 11: UpsideDown — cold dead ash-slate ridges under crimson-violet lightning storm
    WorldSpec {
        id: WorldId::UpsideDown,
        slug: "upside",
        name_zh: "颠倒",
        name_en: "Upside Down",
        tagline_zh: "天旋地转回龙驭",
        seal_zh: "颠倒",
        daytime: false,
        liquid: LiquidKind::None,
        liquid_y: fxi(-40),
        bridge_clearance: fxi(8),
        ceiling_y: None,
        has_corkscrew: true,
        has_fields: false,
        wetness: fx(20, 100),
        target_speed_mps: fxi(29),
        crest_intensity: fx(85, 100),
        palette: WorldPalette {
            sky_zenith: Color::rgb(6, 8, 13),
            sky_mid: Color::rgb(44, 16, 30),
            sky_horizon: Color::rgb(96, 32, 38),
            fog: Color::rgb(46, 32, 38),
            sun: Color::rgb(208, 100, 62),
            shadow_tint: Color::rgb(16, 16, 22),
            ground_low: Color::rgb(43, 48, 54),
            ground_mid: Color::rgb(50, 58, 65),
            ground_high: Color::rgb(66, 75, 82),
            cliff: Color::rgb(58, 65, 72),
            cliff_dark: Color::rgb(18, 21, 24),
            sand: Color::rgb(61, 69, 75),
            liquid_surface: Color::rgb(148, 32, 42),
            liquid_deep: Color::rgb(52, 12, 18),
            road_deck: Color::rgb(38, 42, 48),
            road_shoulder: Color::rgb(74, 48, 54),
            road_edge: Color::rgb(196, 84, 82),
            road_stripe: Color::rgb(246, 92, 82),
            bridge_pier: Color::rgb(56, 46, 52),
            accent: Color::rgb(255, 68, 64),
        },
    },
];

/// Blended world lookup at a given station `s` and lateral coordinate `x`.
#[derive(Clone, Copy, Debug)]
pub struct WorldBlend {
    pub primary: WorldId,
    pub secondary: WorldId,
    /// `0` = purely `primary`, `1` = purely `secondary`.
    pub t: Fixed,
    pub segment_start_s: Fixed,
    pub segment_end_s: Fixed,
}

impl WorldBlend {
    pub fn palette(self, mood: SkyMood) -> WorldPalette {
        let a = self.primary.spec();
        let b = self.secondary.spec();
        let pa = a.palette.apply_sky_mood(mood, a.daytime);
        if self.t <= fx(1, 256) || self.primary == self.secondary {
            return pa;
        }
        let pb = b.palette.apply_sky_mood(mood, b.daytime);
        WorldPalette::lerp(pa, pb, self.t)
    }

    pub fn dominant(self) -> WorldId {
        if self.t >= Fixed::HALF {
            self.secondary
        } else {
            self.primary
        }
    }

    pub fn is_transition(self) -> bool {
        self.primary != self.secondary && self.t > fx(1, 64) && self.t < fx(63, 64)
    }

    pub fn blended_liquid(self) -> (LiquidKind, Fixed, Fixed) {
        let a = self.primary.spec();
        let b = self.secondary.spec();
        if self.t <= fx(1, 64) || self.primary == self.secondary {
            return (a.liquid, a.liquid_y, a.bridge_clearance);
        }
        if self.t >= fx(63, 64) {
            return (b.liquid, b.liquid_y, b.bridge_clearance);
        }
        let kind = if self.t < Fixed::HALF {
            a.liquid
        } else {
            b.liquid
        };
        let y = match (a.liquid, b.liquid) {
            (LiquidKind::None, LiquidKind::None) => fxi(-40),
            (LiquidKind::None, _) => lerp(b.liquid_y - fxi(24), b.liquid_y, self.t),
            (_, LiquidKind::None) => lerp(a.liquid_y, a.liquid_y - fxi(24), self.t),
            _ => lerp(a.liquid_y, b.liquid_y, self.t),
        };
        let clearance = lerp(a.bridge_clearance, b.bridge_clearance, self.t);
        (kind, y, clearance)
    }
}

#[derive(Clone, Copy, Debug)]
struct ScheduledSpan {
    start_s: Fixed,
    end_s: Fixed,
    world: WorldId,
}

const MAX_SPANS: usize = 16;

/// Schedules seamless mileage-based world spans with dynamic ahead-of-car world switching.
#[derive(Clone, Debug)]
pub struct WorldSchedule {
    pub seed: u32,
    pub world_len: Fixed,
    pub blend_len: Fixed,
    pub sky_mood: SkyMood,
    pinned_sky: [Option<SkyMood>; 12],
    enabled_mask: u16,
    spans: [ScheduledSpan; MAX_SPANS],
    span_count: usize,
    loop_cursor: usize,
}

impl WorldSchedule {
    pub fn new(seed: u32) -> Self {
        // Phase 2: all 12 worlds active in the default endless loop.
        let mut enabled_mask = 0u16;
        for w in WorldId::ALL {
            enabled_mask |= 1u16 << (w as u8);
        }
        let mut sched = Self {
            seed,
            world_len: fxi(2_200),
            blend_len: fxi(360),
            sky_mood: SkyMood::Noon,
            pinned_sky: [None; 12],
            enabled_mask,
            spans: [ScheduledSpan {
                start_s: Fixed::ZERO,
                end_s: fxi(2_200),
                world: WorldId::Alpine,
            }; MAX_SPANS],
            span_count: 1,
            loop_cursor: 1,
        };
        sched.ensure_ahead(Fixed::ZERO);
        sched
    }

    pub fn is_enabled(&self, id: WorldId) -> bool {
        (self.enabled_mask & (1u16 << (id as u8))) != 0
    }

    pub fn enabled_mask(&self) -> u16 {
        self.enabled_mask
    }

    pub fn sky_for(&self, id: WorldId) -> SkyMood {
        self.pinned_sky[id as usize].unwrap_or(self.sky_mood)
    }

    pub fn world_sky_pin(&self, id: WorldId) -> Option<SkyMood> {
        self.pinned_sky[id as usize]
    }

    pub fn cycle_world_sky_pin(&mut self, id: WorldId) {
        let slot = &mut self.pinned_sky[id as usize];
        *slot = match *slot {
            None => Some(SkyMood::Noon),
            Some(SkyMood::Noon) => Some(SkyMood::Golden),
            Some(SkyMood::Golden) => Some(SkyMood::Grey),
            Some(SkyMood::Grey) => None,
        };
    }

    pub fn toggle_world(&mut self, id: WorldId) {
        let bit = 1u16 << (id as u8);
        let next = self.enabled_mask ^ bit;
        if next != 0 {
            self.enabled_mask = next;
        }
    }

    fn next_loop_world(&mut self, avoid: WorldId) -> WorldId {
        for _ in 0..12 {
            let candidate = WorldId::ALL[self.loop_cursor % 12];
            self.loop_cursor = (self.loop_cursor + 1) % 12;
            if self.is_enabled(candidate) && candidate != avoid {
                return candidate;
            }
        }
        avoid
    }

    pub fn ensure_ahead(&mut self, current_s: Fixed) {
        while self.span_count > 2 && self.spans[0].end_s < current_s - fxi(1_200) {
            for i in 0..self.span_count - 1 {
                self.spans[i] = self.spans[i + 1];
            }
            self.span_count -= 1;
        }
        while self.span_count < MAX_SPANS
            && self.spans[self.span_count - 1].end_s < current_s + fxi(5_000)
        {
            let prev = self.spans[self.span_count - 1];
            let next_world = self.next_loop_world(prev.world);
            self.spans[self.span_count] = ScheduledSpan {
                start_s: prev.end_s,
                end_s: prev.end_s + self.world_len,
                world: next_world,
            };
            self.span_count += 1;
        }
    }

    pub fn request_world(&mut self, current_s: Fixed, target: WorldId) -> Fixed {
        let cut_s = current_s + fxi(260);
        let idx = self.span_index_at(cut_s);
        let current_world = self.spans[idx].world;
        if current_world == target && idx + 1 < self.span_count {
            return cut_s;
        }
        let switch_end = cut_s + self.blend_len;
        self.spans[idx].end_s = switch_end;
        let next_idx = idx + 1;
        if next_idx < MAX_SPANS {
            self.spans[next_idx] = ScheduledSpan {
                start_s: switch_end,
                end_s: switch_end + self.world_len,
                world: target,
            };
            self.span_count = next_idx + 1;
            self.ensure_ahead(current_s);
        }
        cut_s
    }

    pub fn reset_at(&mut self, s: Fixed, world: WorldId) {
        self.spans[0] = ScheduledSpan {
            start_s: (s - fxi(600)).max(Fixed::ZERO),
            end_s: s + self.world_len,
            world,
        };
        self.span_count = 1;
        self.loop_cursor = (world as usize + 1) % 12;
        self.ensure_ahead(s);
    }

    fn span_index_at(&self, s: Fixed) -> usize {
        for i in 0..self.span_count {
            if s < self.spans[i].end_s {
                return i;
            }
        }
        self.span_count - 1
    }

    pub fn blend_at(&self, s: Fixed, lateral_x: Fixed) -> WorldBlend {
        let wobble = (noise2(self.seed ^ 0x51a7, lateral_x / 128, s / 512) - Fixed::HALF) * 90;
        let ws = (s + wobble).max(Fixed::ZERO);
        let idx = self.span_index_at(ws);
        let cur = self.spans[idx];
        let next = if idx + 1 < self.span_count {
            self.spans[idx + 1]
        } else {
            cur
        };

        let blend_start = (cur.end_s - self.blend_len).max(cur.start_s);
        if ws >= blend_start && cur.world != next.world {
            let t = smoothstep(blend_start, cur.end_s, ws);
            WorldBlend {
                primary: cur.world,
                secondary: next.world,
                t,
                segment_start_s: cur.start_s,
                segment_end_s: cur.end_s,
            }
        } else {
            WorldBlend {
                primary: cur.world,
                secondary: cur.world,
                t: Fixed::ZERO,
                segment_start_s: cur.start_s,
                segment_end_s: cur.end_s,
            }
        }
    }

    pub fn next_world_boundary(&self, s: Fixed) -> Option<(Fixed, WorldId)> {
        let idx = self.span_index_at(s);
        if idx + 1 < self.span_count && self.spans[idx].world != self.spans[idx + 1].world {
            Some((self.spans[idx].end_s, self.spans[idx + 1].world))
        } else {
            None
        }
    }

    pub fn next_in_cycle(&self, current: WorldId) -> WorldId {
        for step in 1..=12 {
            let candidate = WorldId::ALL[(current as usize + step) % 12];
            if self.is_enabled(candidate) {
                return candidate;
            }
        }
        current
    }
}
