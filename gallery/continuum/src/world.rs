use crate::math::{lerp, lerp_color, noise2, smoothstep};
use mirui::types::Color;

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
    pub sky_horizon: Color,
    pub fog: Color,
    pub sun: Color,
    pub ground_low: Color,
    pub ground_mid: Color,
    pub ground_high: Color,
    pub cliff: Color,
    pub liquid_surface: Color,
    pub liquid_deep: Color,
    pub road_deck: Color,
    pub road_shoulder: Color,
    pub road_stripe: Color,
    pub bridge_pier: Color,
    pub accent: Color,
}

impl WorldPalette {
    pub fn lerp(a: Self, b: Self, t: f32) -> Self {
        Self {
            sky_zenith: lerp_color(a.sky_zenith, b.sky_zenith, t),
            sky_horizon: lerp_color(a.sky_horizon, b.sky_horizon, t),
            fog: lerp_color(a.fog, b.fog, t),
            sun: lerp_color(a.sun, b.sun, t),
            ground_low: lerp_color(a.ground_low, b.ground_low, t),
            ground_mid: lerp_color(a.ground_mid, b.ground_mid, t),
            ground_high: lerp_color(a.ground_high, b.ground_high, t),
            cliff: lerp_color(a.cliff, b.cliff, t),
            liquid_surface: lerp_color(a.liquid_surface, b.liquid_surface, t),
            liquid_deep: lerp_color(a.liquid_deep, b.liquid_deep, t),
            road_deck: lerp_color(a.road_deck, b.road_deck, t),
            road_shoulder: lerp_color(a.road_shoulder, b.road_shoulder, t),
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
                self.sky_zenith = lerp_color(self.sky_zenith, Color::rgb(78, 86, 138), 0.45);
                self.sky_horizon = lerp_color(self.sky_horizon, Color::rgb(252, 168, 102), 0.65);
                self.fog = lerp_color(self.fog, Color::rgb(244, 186, 136), 0.55);
                self.sun = Color::rgb(255, 214, 138);
                self
            }
            SkyMood::Grey => {
                self.sky_zenith = lerp_color(self.sky_zenith, Color::rgb(132, 144, 156), 0.7);
                self.sky_horizon = lerp_color(self.sky_horizon, Color::rgb(196, 204, 210), 0.72);
                self.fog = lerp_color(self.fog, Color::rgb(184, 192, 200), 0.72);
                self.sun = Color::rgb(224, 230, 236);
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
    pub liquid_y: f32,
    pub bridge_clearance: f32,
    pub ceiling_y: Option<f32>,
    pub has_corkscrew: bool,
    pub target_speed_mps: f32,
    pub crest_intensity: f32,
    pub palette: WorldPalette,
}

const WORLD_SPECS: [WorldSpec; 12] = [
    // 0: Alpine
    WorldSpec {
        id: WorldId::Alpine,
        slug: "alpine",
        name_zh: "山间",
        name_en: "Alpine",
        tagline_zh: "路从山里修出来",
        seal_zh: "山行",
        daytime: true,
        liquid: LiquidKind::Water,
        liquid_y: -14.0,
        bridge_clearance: 7.0,
        ceiling_y: None,
        has_corkscrew: false,
        target_speed_mps: 26.0,
        crest_intensity: 0.75,
        palette: WorldPalette {
            sky_zenith: Color::rgb(52, 108, 178),
            sky_horizon: Color::rgb(188, 218, 238),
            fog: Color::rgb(178, 208, 228),
            sun: Color::rgb(255, 246, 216),
            ground_low: Color::rgb(78, 114, 72),
            ground_mid: Color::rgb(112, 134, 92),
            ground_high: Color::rgb(232, 238, 244),
            cliff: Color::rgb(110, 114, 122),
            liquid_surface: Color::rgb(46, 118, 152),
            liquid_deep: Color::rgb(24, 68, 96),
            road_deck: Color::rgb(68, 74, 82),
            road_shoulder: Color::rgb(156, 152, 144),
            road_stripe: Color::rgb(246, 224, 146),
            bridge_pier: Color::rgb(174, 170, 162),
            accent: Color::rgb(224, 74, 56),
        },
    },
    // 1: Hills
    WorldSpec {
        id: WorldId::Hills,
        slug: "hills",
        name_zh: "丘陵",
        name_en: "Hills",
        tagline_zh: "麦浪连阡石墙低",
        seal_zh: "丘原",
        daytime: true,
        liquid: LiquidKind::None,
        liquid_y: -40.0,
        bridge_clearance: 6.5,
        ceiling_y: None,
        has_corkscrew: false,
        target_speed_mps: 29.0,
        crest_intensity: 1.0,
        palette: WorldPalette {
            sky_zenith: Color::rgb(66, 126, 192),
            sky_horizon: Color::rgb(212, 226, 216),
            fog: Color::rgb(200, 216, 204),
            sun: Color::rgb(255, 244, 200),
            ground_low: Color::rgb(104, 138, 70),
            ground_mid: Color::rgb(198, 172, 92),
            ground_high: Color::rgb(138, 156, 86),
            cliff: Color::rgb(136, 122, 102),
            liquid_surface: Color::rgb(62, 128, 144),
            liquid_deep: Color::rgb(34, 82, 98),
            road_deck: Color::rgb(74, 76, 80),
            road_shoulder: Color::rgb(172, 158, 132),
            road_stripe: Color::rgb(244, 240, 222),
            bridge_pier: Color::rgb(166, 156, 140),
            accent: Color::rgb(232, 188, 72),
        },
    },
    // 2: Valley
    WorldSpec {
        id: WorldId::Valley,
        slug: "valley",
        name_zh: "河谷",
        name_en: "Valley",
        tagline_zh: "杨柳雾轻溪水长",
        seal_zh: "溪行",
        daytime: true,
        liquid: LiquidKind::Water,
        liquid_y: 0.0,
        bridge_clearance: 6.5,
        ceiling_y: None,
        has_corkscrew: false,
        target_speed_mps: 27.0,
        crest_intensity: 0.55,
        palette: WorldPalette {
            sky_zenith: Color::rgb(64, 122, 168),
            sky_horizon: Color::rgb(204, 224, 222),
            fog: Color::rgb(196, 218, 214),
            sun: Color::rgb(255, 246, 214),
            ground_low: Color::rgb(96, 128, 86),
            ground_mid: Color::rgb(78, 114, 76),
            ground_high: Color::rgb(114, 124, 112),
            cliff: Color::rgb(106, 112, 108),
            liquid_surface: Color::rgb(68, 142, 152),
            liquid_deep: Color::rgb(34, 86, 98),
            road_deck: Color::rgb(70, 76, 82),
            road_shoulder: Color::rgb(164, 158, 142),
            road_stripe: Color::rgb(244, 236, 200),
            bridge_pier: Color::rgb(164, 160, 152),
            accent: Color::rgb(138, 198, 142),
        },
    },
    // 3: Coast
    WorldSpec {
        id: WorldId::Coast,
        slug: "coast",
        name_zh: "沿海",
        name_en: "Coast",
        tagline_zh: "浪拍湿滩帆在远",
        seal_zh: "观海",
        daytime: true,
        liquid: LiquidKind::Water,
        liquid_y: 0.0,
        bridge_clearance: 6.5,
        ceiling_y: None,
        has_corkscrew: false,
        target_speed_mps: 30.0,
        crest_intensity: 0.7,
        palette: WorldPalette {
            sky_zenith: Color::rgb(38, 122, 198),
            sky_horizon: Color::rgb(184, 230, 246),
            fog: Color::rgb(176, 222, 240),
            sun: Color::rgb(255, 248, 216),
            ground_low: Color::rgb(218, 198, 154),
            ground_mid: Color::rgb(112, 148, 92),
            ground_high: Color::rgb(132, 138, 132),
            cliff: Color::rgb(92, 98, 104),
            liquid_surface: Color::rgb(36, 144, 184),
            liquid_deep: Color::rgb(18, 78, 122),
            road_deck: Color::rgb(72, 80, 88),
            road_shoulder: Color::rgb(226, 220, 206),
            road_stripe: Color::rgb(252, 246, 222),
            bridge_pier: Color::rgb(196, 194, 188),
            accent: Color::rgb(244, 96, 72),
        },
    },
    // 4: Desert
    WorldSpec {
        id: WorldId::Desert,
        slug: "desert",
        name_zh: "沙漠",
        name_en: "Desert",
        tagline_zh: "风起沙丘路接天",
        seal_zh: "大漠",
        daytime: true,
        liquid: LiquidKind::None,
        liquid_y: -40.0,
        bridge_clearance: 7.0,
        ceiling_y: None,
        has_corkscrew: false,
        target_speed_mps: 34.0,
        crest_intensity: 1.15,
        palette: WorldPalette {
            sky_zenith: Color::rgb(54, 114, 182),
            sky_horizon: Color::rgb(244, 212, 166),
            fog: Color::rgb(236, 198, 148),
            sun: Color::rgb(255, 234, 168),
            ground_low: Color::rgb(226, 178, 114),
            ground_mid: Color::rgb(212, 152, 92),
            ground_high: Color::rgb(176, 104, 72),
            cliff: Color::rgb(154, 88, 62),
            liquid_surface: Color::rgb(196, 158, 106),
            liquid_deep: Color::rgb(164, 122, 78),
            road_deck: Color::rgb(78, 72, 70),
            road_shoulder: Color::rgb(204, 164, 112),
            road_stripe: Color::rgb(252, 204, 88),
            bridge_pier: Color::rgb(184, 142, 104),
            accent: Color::rgb(242, 144, 54),
        },
    },
    // 5: City (Blue Hour)
    WorldSpec {
        id: WorldId::City,
        slug: "city",
        name_zh: "城市",
        name_en: "City",
        tagline_zh: "蓝调高架窗灯明",
        seal_zh: "夜驰",
        daytime: false,
        liquid: LiquidKind::Water,
        liquid_y: -8.0,
        bridge_clearance: 11.0,
        ceiling_y: None,
        has_corkscrew: false,
        target_speed_mps: 31.0,
        crest_intensity: 0.25,
        palette: WorldPalette {
            sky_zenith: Color::rgb(16, 26, 58),
            sky_horizon: Color::rgb(184, 114, 96),
            fog: Color::rgb(42, 54, 88),
            sun: Color::rgb(255, 168, 118),
            ground_low: Color::rgb(34, 42, 56),
            ground_mid: Color::rgb(46, 56, 74),
            ground_high: Color::rgb(62, 76, 98),
            cliff: Color::rgb(38, 48, 68),
            liquid_surface: Color::rgb(26, 44, 78),
            liquid_deep: Color::rgb(14, 24, 48),
            road_deck: Color::rgb(48, 54, 66),
            road_shoulder: Color::rgb(112, 122, 138),
            road_stripe: Color::rgb(252, 206, 98),
            bridge_pier: Color::rgb(76, 86, 102),
            accent: Color::rgb(72, 224, 244),
        },
    },
    // 6: Cavern
    WorldSpec {
        id: WorldId::Cavern,
        slug: "cavern",
        name_zh: "地底",
        name_en: "Cavern",
        tagline_zh: "晶光映壁洞天深",
        seal_zh: "地脉",
        daytime: false,
        liquid: LiquidKind::Water,
        liquid_y: -10.0,
        bridge_clearance: 6.5,
        ceiling_y: Some(68.0),
        has_corkscrew: false,
        target_speed_mps: 25.0,
        crest_intensity: 0.4,
        palette: WorldPalette {
            sky_zenith: Color::rgb(12, 18, 28),
            sky_horizon: Color::rgb(26, 46, 58),
            fog: Color::rgb(22, 38, 48),
            sun: Color::rgb(96, 232, 212),
            ground_low: Color::rgb(38, 44, 52),
            ground_mid: Color::rgb(56, 62, 70),
            ground_high: Color::rgb(78, 84, 92),
            cliff: Color::rgb(44, 48, 58),
            liquid_surface: Color::rgb(36, 118, 128),
            liquid_deep: Color::rgb(14, 48, 58),
            road_deck: Color::rgb(52, 58, 64),
            road_shoulder: Color::rgb(104, 116, 120),
            road_stripe: Color::rgb(116, 238, 218),
            bridge_pier: Color::rgb(82, 88, 96),
            accent: Color::rgb(88, 242, 218),
        },
    },
    // 7: Inferno
    WorldSpec {
        id: WorldId::Inferno,
        slug: "inferno",
        name_zh: "地狱",
        name_en: "Inferno",
        tagline_zh: "熔流裂地火柱生",
        seal_zh: "熔途",
        daytime: false,
        liquid: LiquidKind::Lava,
        liquid_y: -4.0,
        bridge_clearance: 9.0,
        ceiling_y: None,
        has_corkscrew: false,
        target_speed_mps: 32.0,
        crest_intensity: 0.9,
        palette: WorldPalette {
            sky_zenith: Color::rgb(26, 10, 12),
            sky_horizon: Color::rgb(148, 46, 24),
            fog: Color::rgb(92, 28, 18),
            sun: Color::rgb(255, 134, 48),
            ground_low: Color::rgb(46, 28, 26),
            ground_mid: Color::rgb(64, 36, 32),
            ground_high: Color::rgb(88, 48, 40),
            cliff: Color::rgb(34, 22, 22),
            liquid_surface: Color::rgb(252, 118, 32),
            liquid_deep: Color::rgb(176, 36, 14),
            road_deck: Color::rgb(48, 42, 44),
            road_shoulder: Color::rgb(112, 74, 58),
            road_stripe: Color::rgb(255, 166, 62),
            bridge_pier: Color::rgb(58, 44, 42),
            accent: Color::rgb(255, 122, 36),
        },
    },
    // 8: Abyss
    WorldSpec {
        id: WorldId::Abyss,
        slug: "abyss",
        name_zh: "深海",
        name_en: "Abyss",
        tagline_zh: "鲸游波顶光柱垂",
        seal_zh: "潜渊",
        daytime: false,
        liquid: LiquidKind::OceanCeiling,
        liquid_y: 62.0,
        bridge_clearance: 6.5,
        ceiling_y: Some(62.0),
        has_corkscrew: false,
        target_speed_mps: 25.0,
        crest_intensity: 0.45,
        palette: WorldPalette {
            sky_zenith: Color::rgb(24, 116, 152),
            sky_horizon: Color::rgb(12, 54, 86),
            fog: Color::rgb(14, 56, 84),
            sun: Color::rgb(146, 236, 248),
            ground_low: Color::rgb(36, 76, 88),
            ground_mid: Color::rgb(52, 98, 108),
            ground_high: Color::rgb(78, 124, 132),
            cliff: Color::rgb(28, 58, 72),
            liquid_surface: Color::rgb(94, 206, 232),
            liquid_deep: Color::rgb(16, 64, 96),
            road_deck: Color::rgb(46, 68, 82),
            road_shoulder: Color::rgb(108, 152, 164),
            road_stripe: Color::rgb(146, 242, 236),
            bridge_pier: Color::rgb(64, 96, 112),
            accent: Color::rgb(176, 138, 248),
        },
    },
    // 9: Heaven
    WorldSpec {
        id: WorldId::Heaven,
        slug: "heaven",
        name_zh: "天堂",
        name_en: "Heaven",
        tagline_zh: "云海之上鹤成行",
        seal_zh: "云游",
        daytime: true,
        liquid: LiquidKind::CloudSea,
        liquid_y: -18.0,
        bridge_clearance: 24.0,
        ceiling_y: None,
        has_corkscrew: false,
        target_speed_mps: 30.0,
        crest_intensity: 0.5,
        palette: WorldPalette {
            sky_zenith: Color::rgb(82, 148, 224),
            sky_horizon: Color::rgb(248, 238, 226),
            fog: Color::rgb(244, 238, 234),
            sun: Color::rgb(255, 248, 224),
            ground_low: Color::rgb(218, 212, 200),
            ground_mid: Color::rgb(156, 192, 146),
            ground_high: Color::rgb(242, 236, 224),
            cliff: Color::rgb(202, 194, 184),
            liquid_surface: Color::rgb(248, 246, 244),
            liquid_deep: Color::rgb(214, 224, 238),
            road_deck: Color::rgb(228, 222, 210),
            road_shoulder: Color::rgb(248, 234, 186),
            road_stripe: Color::rgb(238, 186, 86),
            bridge_pier: Color::rgb(232, 226, 216),
            accent: Color::rgb(246, 196, 88),
        },
    },
    // 10: Space
    WorldSpec {
        id: WorldId::Space,
        slug: "space",
        name_zh: "太空",
        name_en: "Space",
        tagline_zh: "星河悬路环行星",
        seal_zh: "星渡",
        daytime: false,
        liquid: LiquidKind::CloudSea,
        liquid_y: -48.0,
        bridge_clearance: 36.0,
        ceiling_y: None,
        has_corkscrew: false,
        target_speed_mps: 36.0,
        crest_intensity: 0.35,
        palette: WorldPalette {
            sky_zenith: Color::rgb(6, 8, 18),
            sky_horizon: Color::rgb(18, 24, 48),
            fog: Color::rgb(14, 18, 36),
            sun: Color::rgb(246, 240, 226),
            ground_low: Color::rgb(52, 58, 72),
            ground_mid: Color::rgb(74, 80, 96),
            ground_high: Color::rgb(112, 118, 134),
            cliff: Color::rgb(42, 46, 62),
            liquid_surface: Color::rgb(104, 132, 178),
            liquid_deep: Color::rgb(28, 38, 68),
            road_deck: Color::rgb(44, 50, 68),
            road_shoulder: Color::rgb(122, 146, 188),
            road_stripe: Color::rgb(114, 232, 252),
            bridge_pier: Color::rgb(82, 92, 116),
            accent: Color::rgb(114, 224, 255),
        },
    },
    // 11: UpsideDown
    WorldSpec {
        id: WorldId::UpsideDown,
        slug: "upside",
        name_zh: "颠倒",
        name_en: "Upside Down",
        tagline_zh: "天旋地转回龙驭",
        seal_zh: "颠倒",
        daytime: false,
        liquid: LiquidKind::None,
        liquid_y: -40.0,
        bridge_clearance: 8.0,
        ceiling_y: None,
        has_corkscrew: true,
        target_speed_mps: 29.0,
        crest_intensity: 0.85,
        palette: WorldPalette {
            sky_zenith: Color::rgb(34, 10, 18),
            sky_horizon: Color::rgb(126, 26, 36),
            fog: Color::rgb(78, 20, 28),
            sun: Color::rgb(255, 76, 72),
            ground_low: Color::rgb(40, 28, 34),
            ground_mid: Color::rgb(56, 38, 46),
            ground_high: Color::rgb(78, 52, 60),
            cliff: Color::rgb(30, 20, 26),
            liquid_surface: Color::rgb(148, 32, 42),
            liquid_deep: Color::rgb(52, 12, 18),
            road_deck: Color::rgb(42, 36, 44),
            road_shoulder: Color::rgb(128, 44, 52),
            road_stripe: Color::rgb(255, 86, 78),
            bridge_pier: Color::rgb(62, 40, 48),
            accent: Color::rgb(255, 68, 64),
        },
    },
];

/// Blended world lookup at a given station `s` and lateral coordinate `x`.
#[derive(Clone, Copy, Debug)]
pub struct WorldBlend {
    pub primary: WorldId,
    pub secondary: WorldId,
    /// `0.0` = purely `primary`, `1.0` = purely `secondary`.
    pub t: f32,
    pub segment_start_s: f32,
    pub segment_end_s: f32,
}

impl WorldBlend {
    pub fn palette(self, mood: SkyMood) -> WorldPalette {
        let a = self.primary.spec();
        let b = self.secondary.spec();
        let pa = a.palette.apply_sky_mood(mood, a.daytime);
        if self.t <= 0.001 || self.primary == self.secondary {
            return pa;
        }
        let pb = b.palette.apply_sky_mood(mood, b.daytime);
        WorldPalette::lerp(pa, pb, self.t)
    }

    pub fn dominant(self) -> WorldId {
        if self.t >= 0.5 {
            self.secondary
        } else {
            self.primary
        }
    }

    pub fn is_transition(self) -> bool {
        self.primary != self.secondary && self.t > 0.01 && self.t < 0.99
    }

    pub fn blended_liquid(self) -> (LiquidKind, f32, f32) {
        let a = self.primary.spec();
        let b = self.secondary.spec();
        if self.t <= 0.01 || self.primary == self.secondary {
            return (a.liquid, a.liquid_y, a.bridge_clearance);
        }
        if self.t >= 0.99 {
            return (b.liquid, b.liquid_y, b.bridge_clearance);
        }
        let kind = if self.t < 0.5 { a.liquid } else { b.liquid };
        let y = match (a.liquid, b.liquid) {
            (LiquidKind::None, LiquidKind::None) => -40.0,
            (LiquidKind::None, _) => lerp(b.liquid_y - 24.0, b.liquid_y, self.t),
            (_, LiquidKind::None) => lerp(a.liquid_y, a.liquid_y - 24.0, self.t),
            _ => lerp(a.liquid_y, b.liquid_y, self.t),
        };
        let clearance = lerp(a.bridge_clearance, b.bridge_clearance, self.t);
        (kind, y, clearance)
    }
}

#[derive(Clone, Copy, Debug)]
struct ScheduledSpan {
    start_s: f32,
    end_s: f32,
    world: WorldId,
}

const MAX_SPANS: usize = 16;

/// Schedules seamless mileage-based world spans with dynamic ahead-of-car world switching.
#[derive(Clone, Debug)]
pub struct WorldSchedule {
    pub seed: u32,
    pub world_len: f32,
    pub blend_len: f32,
    pub sky_mood: SkyMood,
    enabled_mask: u16,
    spans: [ScheduledSpan; MAX_SPANS],
    span_count: usize,
    loop_cursor: usize,
}

impl WorldSchedule {
    pub fn new(seed: u32) -> Self {
        let mut enabled_mask = 0u16;
        for w in WorldId::PHASE1_LOOP {
            enabled_mask |= 1u16 << (w as u8);
        }
        let mut sched = Self {
            seed,
            world_len: 2_200.0,
            blend_len: 360.0,
            sky_mood: SkyMood::Noon,
            enabled_mask,
            spans: [ScheduledSpan {
                start_s: 0.0,
                end_s: 2_200.0,
                world: WorldId::Alpine,
            }; MAX_SPANS],
            span_count: 1,
            loop_cursor: 1,
        };
        sched.ensure_ahead(0.0);
        sched
    }

    pub fn is_enabled(&self, id: WorldId) -> bool {
        (self.enabled_mask & (1u16 << (id as u8))) != 0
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

    /// Ensures scheduled spans cover at least `current_s + 5000 m`.
    pub fn ensure_ahead(&mut self, current_s: f32) {
        // Retire old spans far behind the car.
        while self.span_count > 2 && self.spans[0].end_s < current_s - 1_200.0 {
            for i in 0..self.span_count - 1 {
                self.spans[i] = self.spans[i + 1];
            }
            self.span_count -= 1;
        }
        while self.span_count < MAX_SPANS
            && self.spans[self.span_count - 1].end_s < current_s + 5_000.0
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

    /// Schedules `target` starting cleanly ahead of `current_s` (cut point ~260 m ahead).
    /// Returns the cut station `s` so the road network can re-align beyond it.
    pub fn request_world(&mut self, current_s: f32, target: WorldId) -> f32 {
        let cut_s = current_s + 260.0;
        let idx = self.span_index_at(cut_s);
        let current_world = self.spans[idx].world;
        if current_world == target && idx + 1 < self.span_count {
            return cut_s;
        }
        // Keep everything up to idx, shorten idx to end cleanly at cut_s + blend_len,
        // and begin `target` immediately after.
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

    /// Jumps schedule directly to start `world` at station `s` (used for journal teleport).
    pub fn reset_at(&mut self, s: f32, world: WorldId) {
        self.spans[0] = ScheduledSpan {
            start_s: (s - 600.0).max(0.0),
            end_s: s + self.world_len,
            world,
        };
        self.span_count = 1;
        self.loop_cursor = (world as usize + 1) % 12;
        self.ensure_ahead(s);
    }

    fn span_index_at(&self, s: f32) -> usize {
        for i in 0..self.span_count {
            if s < self.spans[i].end_s {
                return i;
            }
        }
        self.span_count - 1
    }

    pub fn blend_at(&self, s: f32, lateral_x: f32) -> WorldBlend {
        // Gentle lateral wobble so world boundaries curve organically across hills.
        let wobble = (noise2(self.seed ^ 0x51a7, lateral_x * 0.008, s * 0.002) - 0.5) * 90.0;
        let ws = (s + wobble).max(0.0);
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
                t: 0.0,
                segment_start_s: cur.start_s,
                segment_end_s: cur.end_s,
            }
        }
    }

    pub fn next_world_boundary(&self, s: f32) -> Option<(f32, WorldId)> {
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
