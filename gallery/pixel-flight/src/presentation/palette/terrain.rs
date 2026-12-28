use super::channels;

// Surface order follows the height field. Roofs and plaster use
// the same occlusion and lighting as the cliffs under the village.
pub(crate) const TILE_SUN: u8 = 17;
pub(crate) const TILE_SHADE: u8 = 18;
pub(crate) const PLASTER: u8 = 19;
pub(crate) const LANTERN: u8 = 20;

#[rustfmt::skip]
pub const TOP: [[u8; 3]; 21] = swatches([
    0x1264BE, 0x0B8CD7, 0x19B9DD, 0x53E8DC, // Deep blue to surf
    0xFFEFCC, 0xFAD29D,                     // Sand
    0x95D74E, 0x55B159, 0xCDE959,           // Grass
    0x4BA85E, 0x268177, 0x155485,           // Trees
    0xDCBAD0, 0x8B88BE, 0xFFF3CF,           // Rock
    0xFFFBFD, 0xC7DAFF,                     // Snow
    0xFF6745, 0xCB3546, 0xFFF6E0, 0xFFDC6E, // Village
]);

#[rustfmt::skip]
pub const WALL: [[u8; 3]; TOP.len()] = swatches([
    0x1264BE, 0x0B8CD7, 0x19B9DD, 0x53E8DC,
    0xE7A689, 0xE7A689,
    0xAA94AA, 0x777DB1, 0xF6C9AC,
    0x186779, 0x165578, 0x133F68,
    0xA08DB7, 0x676DB0, 0xEAB69F,
    0xCCDBFF, 0x889CD4,
    0xFFEBDD, 0xC5CDF3, 0xF4F2FF, 0xFF6D46,
]);

const fn swatches<const N: usize>(rgb: [u32; N]) -> [[u8; 3]; N] {
    let mut colors = [[0; 3]; N];
    let mut index = 0;
    while index < N {
        colors[index] = channels(rgb[index]);
        index += 1;
    }
    colors
}
