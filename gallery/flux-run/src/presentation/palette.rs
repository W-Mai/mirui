use mirui::{
    types::Color,
    ui::theme::{ColorToken, Theme},
};

pub(crate) const SWATCHES: usize = 16;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum SceneTone {
    Day,
    Night,
}

impl SceneTone {
    pub(crate) fn from_theme(theme: &Theme) -> Self {
        let Color { r, g, b, .. } = theme.resolve(ColorToken::Surface);
        let luminance = 54 * u16::from(r) + 183 * u16::from(g) + 19 * u16::from(b);
        if luminance >= 128 * 256 {
            Self::Day
        } else {
            Self::Night
        }
    }

    pub(crate) fn palette(self) -> &'static ScenePalette {
        match self {
            Self::Day => &DAY,
            Self::Night => &NIGHT,
        }
    }

    pub(crate) fn passage_cover(self, alpha: u8) -> Color {
        match self {
            Self::Day => Color::rgba(227, 245, 255, alpha),
            Self::Night => Color::rgba(10, 18, 34, alpha),
        }
    }
}

const fn rgba(r: u8, g: u8, b: u8) -> [u8; 4] {
    [r, g, b, 255]
}

const fn pack_u32(r: u8, g: u8, b: u8) -> u32 {
    u32::from_le_bytes([r, g, b, 255])
}

/// Maps single-byte ASCII voxel legend marks to palette indices.
/// Emissive swatches (`m`, `i`, `y`, `a`, `p`) stay self-lit under directional shading.
pub(crate) const fn swatch(mark: u8) -> usize {
    match mark {
        b'k' => 0,  // Charcoal hull / chassis dark
        b'd' => 1,  // Deep steel / shadow trim
        b's' => 2,  // Mid steel / industrial grey
        b'l' => 3,  // Bright painted metal / ivory-white
        b'c' => 4,  // Deep coral / hull shadow
        b'o' => 5,  // Vibrant vermilion / safety orange hull
        b'h' => 6,  // Sunlit coral-peach highlight
        b'b' => 7,  // Cockpit glass / coastal azure
        b't' => 8,  // Teal / deep emerald core body
        b'm' => 9,  // Emissive electric cyan / mint energy
        b'i' => 10, // Emissive pure warm white / lamp core
        b'y' => 11, // Safety yellow / golden beacon / crane
        b'a' => 12, // Emissive signal crimson / danger eye
        b'p' => 13, // Emissive plasma magenta / violet EMP
        b'w' => 14, // Terracotta / wood / copper coil
        b'n' => 15, // Deep navy / armor plate
        _ => panic!("unknown voxel swatch"),
    }
}

pub(crate) const fn is_emissive(index: usize) -> bool {
    matches!(index, 9..=13)
}

#[derive(Clone, Copy)]
pub(crate) struct EnvironmentPalette {
    pub sky_top: u32,
    pub sky_mid: u32,
    pub sky_horizon: u32,
    pub haze: u32,
    pub water_deep: u32,
    pub water_mid: u32,
    pub water_shallow: u32,
    pub water_crest: u32,
    pub water_foam: u32,
    pub water_glint: u32,
    pub water_shadow: u32,
    pub concrete_a: u32,
    pub concrete_b: u32,
    pub concrete_c: u32,
    pub joint: u32,
    pub curb_top: u32,
    pub seawall_top: u32,
    pub seawall_wet: u32,
    pub freight_a: u32,
    pub freight_stripe: u32,
    pub spawn_pad: u32,
    pub gate_open: u32,
    pub gate_closed: u32,
    pub exit_locked: u32,
    pub exit_ready: u32,
    pub pad_base: u32,
    pub pad_glow: u32,
    pub bridge_deck: u32,
    pub bridge_dash: u32,
    pub bridge_curb: u32,
    pub bridge_wall: u32,
    pub bridge_under: u32,
    pub roof_colors: [[u32; 3]; 3],
    pub shadow_tint: u32,
    pub ambient_shadow: u32,
}

pub(crate) struct ScenePalette {
    pub(crate) normal: [[u8; 4]; SWATCHES],
    pub(crate) warning: [[u8; 4]; SWATCHES],
    pub(crate) locked: [[u8; 4]; SWATCHES],
    pub(crate) volatile: [[u8; 4]; SWATCHES],
    pub(crate) heavy: [[u8; 4]; SWATCHES],
    pub(crate) env: EnvironmentPalette,
}

const fn make_palette(normal: [[u8; 4]; SWATCHES], env: EnvironmentPalette) -> ScenePalette {
    let mut warning = normal;
    warning[swatch(b't')] = normal[swatch(b'c')];
    warning[swatch(b'm')] = normal[swatch(b'a')];
    warning[swatch(b'y')] = normal[swatch(b'a')];

    let mut locked = normal;
    locked[swatch(b't')] = normal[swatch(b'd')];
    locked[swatch(b'm')] = normal[swatch(b's')];
    locked[swatch(b'y')] = normal[swatch(b's')];
    locked[swatch(b'p')] = normal[swatch(b'd')];

    let mut volatile = normal;
    volatile[swatch(b't')] = normal[swatch(b'o')];
    volatile[swatch(b'm')] = normal[swatch(b'y')];
    volatile[swatch(b'i')] = rgba(255, 252, 232);

    let mut heavy = normal;
    heavy[swatch(b't')] = normal[swatch(b'n')];
    heavy[swatch(b'm')] = normal[swatch(b'p')];
    heavy[swatch(b'l')] = rgba(186, 206, 255);

    ScenePalette {
        normal,
        warning,
        locked,
        volatile,
        heavy,
        env,
    }
}

/// Sunlit Pacific / Mediterranean industrial harbor.
pub(crate) static DAY: ScenePalette = make_palette(
    [
        rgba(38, 47, 62),    // k
        rgba(72, 86, 106),   // d
        rgba(146, 160, 178), // s
        rgba(244, 241, 234), // l
        rgba(176, 52, 38),   // c
        rgba(242, 88, 52),   // o
        rgba(255, 164, 114), // h
        rgba(64, 168, 224),  // b
        rgba(16, 148, 142),  // t
        rgba(56, 242, 228),  // m
        rgba(255, 252, 240), // i
        rgba(250, 198, 42),  // y
        rgba(244, 54, 76),   // a
        rgba(218, 72, 236),  // p
        rgba(196, 108, 66),  // w
        rgba(46, 78, 128),   // n
    ],
    EnvironmentPalette {
        sky_top: pack_u32(74, 162, 234),
        sky_mid: pack_u32(142, 206, 248),
        sky_horizon: pack_u32(216, 240, 252),
        haze: pack_u32(198, 232, 248),
        water_deep: pack_u32(18, 96, 146),
        water_mid: pack_u32(26, 134, 182),
        water_shallow: pack_u32(52, 188, 208),
        water_crest: pack_u32(84, 206, 224),
        water_foam: pack_u32(236, 250, 255),
        water_glint: pack_u32(255, 250, 224),
        water_shadow: pack_u32(12, 64, 102),
        concrete_a: pack_u32(236, 226, 208),
        concrete_b: pack_u32(226, 214, 194),
        concrete_c: pack_u32(242, 234, 218),
        joint: pack_u32(198, 186, 168),
        curb_top: pack_u32(248, 244, 234),
        seawall_top: pack_u32(142, 152, 164),
        seawall_wet: pack_u32(56, 98, 110),
        freight_a: pack_u32(202, 214, 214),
        freight_stripe: pack_u32(245, 186, 44),
        spawn_pad: pack_u32(88, 198, 224),
        gate_open: pack_u32(34, 208, 182),
        gate_closed: pack_u32(214, 72, 72),
        exit_locked: pack_u32(146, 156, 168),
        exit_ready: pack_u32(252, 206, 56),
        pad_base: pack_u32(38, 72, 114),
        pad_glow: pack_u32(46, 236, 252),
        bridge_deck: pack_u32(68, 78, 96),
        bridge_dash: pack_u32(242, 246, 252),
        bridge_curb: pack_u32(248, 192, 48),
        bridge_wall: pack_u32(98, 114, 136),
        bridge_under: pack_u32(38, 48, 66),
        roof_colors: [
            [
                pack_u32(214, 92, 68),
                pack_u32(236, 124, 96),
                pack_u32(148, 56, 46),
            ],
            [
                pack_u32(76, 124, 166),
                pack_u32(106, 156, 198),
                pack_u32(48, 82, 118),
            ],
            [
                pack_u32(224, 162, 66),
                pack_u32(244, 192, 98),
                pack_u32(162, 108, 42),
            ],
        ],
        shadow_tint: pack_u32(48, 66, 98),
        ambient_shadow: pack_u32(62, 86, 122),
    },
);

/// Stormy neon cyber-harbor.
pub(crate) static NIGHT: ScenePalette = make_palette(
    [
        rgba(20, 26, 40),    // k
        rgba(46, 58, 82),    // d
        rgba(104, 122, 152), // s
        rgba(222, 234, 248), // l
        rgba(166, 46, 48),   // c
        rgba(248, 96, 56),   // o
        rgba(255, 178, 126), // h
        rgba(88, 214, 255),  // b
        rgba(18, 162, 158),  // t
        rgba(56, 255, 240),  // m
        rgba(255, 252, 244), // i
        rgba(255, 214, 64),  // y
        rgba(255, 64, 96),   // a
        rgba(238, 92, 255),  // p
        rgba(184, 94, 62),   // w
        rgba(38, 64, 118),   // n
    ],
    EnvironmentPalette {
        sky_top: pack_u32(7, 12, 26),
        sky_mid: pack_u32(14, 26, 52),
        sky_horizon: pack_u32(26, 48, 86),
        haze: pack_u32(22, 42, 74),
        water_deep: pack_u32(8, 20, 42),
        water_mid: pack_u32(14, 34, 66),
        water_shallow: pack_u32(20, 62, 98),
        water_crest: pack_u32(34, 94, 138),
        water_foam: pack_u32(96, 214, 248),
        water_glint: pack_u32(148, 242, 255),
        water_shadow: pack_u32(5, 12, 26),
        concrete_a: pack_u32(44, 56, 78),
        concrete_b: pack_u32(38, 48, 68),
        concrete_c: pack_u32(52, 66, 92),
        joint: pack_u32(28, 36, 54),
        curb_top: pack_u32(88, 108, 138),
        seawall_top: pack_u32(32, 44, 66),
        seawall_wet: pack_u32(16, 36, 58),
        freight_a: pack_u32(34, 50, 68),
        freight_stripe: pack_u32(252, 186, 42),
        spawn_pad: pack_u32(38, 168, 216),
        gate_open: pack_u32(28, 224, 198),
        gate_closed: pack_u32(236, 58, 84),
        exit_locked: pack_u32(58, 72, 98),
        exit_ready: pack_u32(255, 212, 62),
        pad_base: pack_u32(22, 42, 78),
        pad_glow: pack_u32(56, 248, 255),
        bridge_deck: pack_u32(30, 38, 56),
        bridge_dash: pack_u32(156, 224, 255),
        bridge_curb: pack_u32(255, 192, 52),
        bridge_wall: pack_u32(54, 70, 98),
        bridge_under: pack_u32(14, 20, 34),
        roof_colors: [
            [
                pack_u32(128, 52, 58),
                pack_u32(182, 78, 76),
                pack_u32(66, 28, 42),
            ],
            [
                pack_u32(46, 78, 118),
                pack_u32(72, 116, 164),
                pack_u32(26, 44, 74),
            ],
            [
                pack_u32(128, 92, 46),
                pack_u32(188, 138, 62),
                pack_u32(72, 50, 32),
            ],
        ],
        shadow_tint: pack_u32(10, 14, 26),
        ambient_shadow: pack_u32(12, 18, 34),
    },
);

#[inline]
pub(crate) fn lerp_u32(a: u32, b: u32, t: i32) -> u32 {
    let [ar, ag, ab, _] = a.to_le_bytes();
    let [br, bg, bb, _] = b.to_le_bytes();
    let mix = |x: u8, y: u8| -> u8 {
        let v = i32::from(x) + (((i32::from(y) - i32::from(x)) * t) >> 8);
        v.clamp(0, 255) as u8
    };
    u32::from_le_bytes([mix(ar, br), mix(ag, bg), mix(ab, bb), 255])
}
