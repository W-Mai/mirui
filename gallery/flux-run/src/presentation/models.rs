use super::palette::{DAY, swatch};
use mirui::render::RenderError;
use mirui_sprite_stack::{PreparedSpriteStack, SolidStack, SparseLevel, StackSample};

mod crafts;
mod structures;

const EMPTY: StackSample = StackSample {
    x: 0,
    y: 0,
    color: 0,
};

pub(super) struct Cells<const SIZE: usize, const OFFSETS: usize> {
    pub cells: [StackSample; SIZE],
    pub offsets: [usize; OFFSETS],
    pub used: usize,
}

pub(super) const fn pack<
    const W: usize,
    const D: usize,
    const H: usize,
    const SIZE: usize,
    const OFFSETS: usize,
>(
    slices: [[[u8; W]; D]; H],
) -> Cells<SIZE, OFFSETS> {
    let mut data = Cells {
        cells: [EMPTY; SIZE],
        offsets: [0; OFFSETS],
        used: 0,
    };
    let mut y = 0;
    while y < H {
        let mut row = 0;
        while row < D {
            let mut x = 0;
            while x < W {
                let material = slices[y][row][x];
                if material != b'.' {
                    data.cells[data.used] = StackSample {
                        x: x as u8,
                        y: row as u8,
                        color: swatch(material) as u8,
                    };
                    data.used += 1;
                }
                x += 1;
            }
            row += 1;
        }
        data.offsets[y + 1] = data.used;
        y += 1;
    }
    data
}

macro_rules! voxel_asset {
    ($name:ident, $w:literal, $d:literal, $h:literal, $slices:expr) => {
        pub(super) static $name: mirui_sprite_stack::PreparedSpriteStack<'static> = {
            const SLICES: [[[u8; $w]; $d]; $h] = $slices;
            const DATA: super::Cells<{ $w * $d * $h }, { $h + 1 }> = super::pack(SLICES);
            const LEVELS: [mirui_sprite_stack::SparseLevel<'static>; 1] =
                [mirui_sprite_stack::SparseLevel::new(
                    1,
                    &DATA.offsets,
                    DATA.cells.split_at(DATA.used).0,
                )
                .unwrap()];
            mirui_sprite_stack::PreparedSpriteStack::new(
                [$w as u16, $d as u16, $h as u16],
                [$w * 128, $d * 128, 0],
                256,
                &crate::presentation::palette::DAY.normal,
                &LEVELS,
            )
            .expect("compile-time voxel model")
        };
    };
}
pub(super) use voxel_asset;

pub(super) const fn prepared_from_cells<const SIZE: usize, const OFFSETS: usize>(
    extent: [u16; 3],
    pivot_q8: [i32; 3],
    levels: &'static [SparseLevel<'static>],
) -> PreparedSpriteStack<'static> {
    PreparedSpriteStack::new(extent, pivot_q8, 256, &DAY.normal, levels)
        .expect("compile-time voxel model")
}

/// Pre-built occupancy bitsets for all closed voxel models (allocated once per viewport).
pub(crate) struct VoxelBank {
    pub ship: SolidStack<'static>,
    pub core: SolidStack<'static>,
    pub rammer: SolidStack<'static>,
    pub skimmer: SolidStack<'static>,
    pub disruptor: SolidStack<'static>,
    pub gate: SolidStack<'static>,
    pub portal: SolidStack<'static>,
    pub gantry: SolidStack<'static>,
    pub lighthouse: SolidStack<'static>,
    pub crane: SolidStack<'static>,
    pub container: SolidStack<'static>,
    pub coil: SolidStack<'static>,
    pub radar: SolidStack<'static>,
    pub beacon: SolidStack<'static>,
    pub buoy: SolidStack<'static>,
}

impl VoxelBank {
    pub(crate) fn new() -> Result<Self, RenderError> {
        let build = |src: &'static PreparedSpriteStack<'static>| SolidStack::new(src, 4096);
        Ok(Self {
            ship: build(&crafts::SHIP)?,
            core: build(&crafts::CORE)?,
            rammer: build(&crafts::GUARD_RAMMER)?,
            skimmer: build(&crafts::GUARD_SKIMMER)?,
            disruptor: build(&crafts::GUARD_DISRUPTOR)?,
            gate: build(&structures::GATE)?,
            portal: build(&structures::PORTAL)?,
            gantry: build(&structures::GANTRY)?,
            lighthouse: build(&structures::LIGHTHOUSE)?,
            crane: build(&structures::CRANE)?,
            container: build(&structures::CONTAINER)?,
            coil: build(&structures::COIL)?,
            radar: build(&structures::RADAR)?,
            beacon: build(&structures::BEACON)?,
            buoy: build(&structures::BUOY)?,
        })
    }
}
