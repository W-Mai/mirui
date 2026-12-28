use super::opaque;

// MIRX material ranges start at 1, 17, 33 and 49. The engine glow keeps
// the same colors at every light level.
const fn lighting(ramps: [&[u32]; 4]) -> [[u32; 96]; 3] {
    let mut palettes = [[0; 96]; 3];
    let mut material = 0;
    while material < ramps.len() {
        let ramp = ramps[material];
        let first = 1 + material * 16;
        let mut shade = 0;
        while shade < ramp.len() {
            let bright = if material == 3 || shade + 1 == ramp.len() {
                shade
            } else {
                shade + 1
            };
            let dark = if material == 3 {
                shade
            } else {
                shade.saturating_sub(1)
            };
            palettes[0][first + shade] = opaque(ramp[shade]);
            palettes[1][first + shade] = opaque(ramp[bright]);
            palettes[2][first + shade] = opaque(ramp[dark]);
            shade += 1;
        }
        material += 1;
    }
    palettes
}

#[rustfmt::skip]
pub(super) static DAY: [[u32; 96]; 3] = lighting([
    &[0x223563, 0x4860A0, 0x808DB8, 0xB3BCE2, 0xD0DEFF, 0xEDF4FF, 0xF6F9FF, 0xFFFBF5, 0xFFFFFF], // Enamel
    &[0x7B163E, 0xB12046, 0xDE1F40, 0xFB394B, 0xFF5A60, 0xFF9282], // Signal red
    &[0x071D54, 0x0B2F80, 0x174095, 0x2357C3, 0x6EAEFF, 0xCDEEFF], // Canopy
    &[0x052984, 0x0D65CE, 0x11C7FF, 0x61FBFF, 0xE6FFFF], // Engine glow
]);

#[rustfmt::skip]
pub(super) static SUNSET: [[u32; 96]; 3] = lighting([
    &[0x211F4B, 0x4C4479, 0x8D749E, 0xAC97B7, 0xCFB4CC, 0xF7D2CC, 0xFDDDD2, 0xFFE8CD, 0xFFFFE6],
    &[0x731234, 0xAC1439, 0xD82B42, 0xFF544B, 0xFF7963, 0xFFA078],
    &[0x19194F, 0x253271, 0x374D9A, 0x475ABE, 0x9584E3, 0xFFE1FB],
    &[0x0E2873, 0x176CED, 0x42BAFF, 0x9FF7FF, 0xEEFFFF],
]);

#[rustfmt::skip]
pub(super) static NIGHT: [[u32; 96]; 3] = lighting([
    &[0x111B40, 0x283876, 0x485997, 0x6871AC, 0x7687C5, 0x92A3D9, 0xA7BDF2, 0xC5D9FF, 0xE3F6FF],
    &[0x571038, 0x7A153E, 0xAC1C45, 0xDA2B49, 0xEC4457, 0xFF796C],
    &[0x071535, 0x0C2862, 0x0F356D, 0x1548A1, 0x578CE2, 0xB9DFFF],
    &[0x29278A, 0x3159F2, 0x11B9FF, 0x77FAFF, 0xE7FFFF],
]);
