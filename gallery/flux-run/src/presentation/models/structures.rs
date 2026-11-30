use super::{Cells, pack, prepared_from_cells, voxel_asset};
use mirui_sprite_stack::{PreparedSpriteStack, SparseLevel};

// Recovery Gate (11x5x8): Industrial magnetic collector bay with glowing receiver coils.
voxel_asset!(
    GATE,
    11,
    5,
    8,
    [
        [
            *b"ddddddddddd",
            *b"dktttttttkd",
            *b"dktmmmmmktd",
            *b"dktttttttkd",
            *b"ddddddddddd"
        ],
        [
            *b"ll.......ll",
            *b"dd.......dd",
            *b"tm.......mt",
            *b"dd.......dd",
            *b"ll.......ll"
        ],
        [
            *b"dd.......dd",
            *b"ss.......ss",
            *b"tm.......mt",
            *b"ss.......ss",
            *b"dd.......dd"
        ],
        [
            *b"yy.......yy",
            *b"ss.......ss",
            *b"mi.......im",
            *b"ss.......ss",
            *b"yy.......yy"
        ],
        [
            *b"dd.......dd",
            *b"ss.......ss",
            *b"tm.......mt",
            *b"ss.......ss",
            *b"dd.......dd"
        ],
        [
            *b"ss.......ss",
            *b"ll.......ll",
            *b"mi.......im",
            *b"ll.......ll",
            *b"ss.......ss"
        ],
        [
            *b".ddddddddd.",
            *b"sssssssssss",
            *b"dtmmmmmmmtd",
            *b"sssssssssss",
            *b".ddddddddd."
        ],
        [
            *b"...........",
            *b".lyllillly.",
            *b".lllllllll.",
            *b".lyllillly.",
            *b"..........."
        ],
    ]
);

// Monumental Exit Warp Arch (15x6x12)
pub(super) static PORTAL: PreparedSpriteStack<'static> = {
    const W: usize = 15;
    const D: usize = 6;
    const H: usize = 12;
    const SLICES: [[[u8; W]; D]; H] = {
        let mut s = [[[b'.'; W]; D]; H];
        let mut y = 0;
        while y < H {
            let mut z = 0;
            while z < D {
                let mut x = 0;
                while x < W {
                    let pillar = x < 3 || x >= W - 3;
                    let inner_edge = x == 2 || x == W - 3;
                    let outer_edge = x == 0 || x == W - 1;
                    s[y][z][x] = if y == 0 && z > 0 && z < D - 1 {
                        if z == 2 || z == 3 { b't' } else { b'd' }
                    } else if pillar && y > 0 && y < H - 2 {
                        if z == 0 || z == D - 1 {
                            if y % 3 == 0 && !inner_edge {
                                b'y'
                            } else {
                                b'.'
                            }
                        } else if inner_edge && (z == 2 || z == 3) {
                            if y % 2 == 0 { b'm' } else { b'i' }
                        } else if outer_edge {
                            b'n'
                        } else {
                            b's'
                        }
                    } else if y == H - 2 && z > 0 && z < D - 1 {
                        if z == 2 || z == 3 {
                            if x % 3 == 0 { b'i' } else { b'm' }
                        } else {
                            b'l'
                        }
                    } else if y == H - 1 && z > 0 && z < D - 1 {
                        if x == W / 2 {
                            b'y'
                        } else if x % 4 == 0 {
                            b'i'
                        } else {
                            b'l'
                        }
                    } else {
                        b'.'
                    };
                    x += 1;
                }
                z += 1;
            }
            y += 1;
        }
        s
    };
    const DATA: Cells<{ W * D * H }, { H + 1 }> = pack(SLICES);
    const LEVELS: [SparseLevel<'static>; 1] =
        [SparseLevel::new(1, &DATA.offsets, DATA.cells.split_at(DATA.used).0).unwrap()];
    prepared_from_cells::<{ W * D * H }, { H + 1 }>(
        [W as u16, D as u16, H as u16],
        [W as i32 * 128, D as i32 * 128, 0],
        &LEVELS,
    )
};

// Bridge Crest Gantry Arch (18x3x9)
pub(super) static GANTRY: PreparedSpriteStack<'static> = {
    const W: usize = 18;
    const D: usize = 3;
    const H: usize = 9;
    const SLICES: [[[u8; W]; D]; H] = {
        let mut s = [[[b'.'; W]; D]; H];
        let mut y = 0;
        while y < H {
            let mut z = 0;
            while z < D {
                let mut x = 0;
                while x < W {
                    let leg = x < 2 || x >= W - 2;
                    s[y][z][x] = if leg && y < H - 1 {
                        if y % 2 == 0 { b'l' } else { b'o' }
                    } else if y == H - 2 && z == 1 {
                        if x % 4 < 2 { b'y' } else { b'k' }
                    } else if y == H - 1 {
                        if x == 0 || x == W - 1 || x == W / 2 || x == W / 2 - 1 {
                            b'a'
                        } else if z == 1 {
                            b'l'
                        } else {
                            b's'
                        }
                    } else if y == H - 3 && z == 1 && (x == 8 || x == 9) {
                        b'i'
                    } else {
                        b'.'
                    };
                    x += 1;
                }
                z += 1;
            }
            y += 1;
        }
        s
    };
    const DATA: Cells<{ W * D * H }, { H + 1 }> = pack(SLICES);
    const LEVELS: [SparseLevel<'static>; 1] =
        [SparseLevel::new(1, &DATA.offsets, DATA.cells.split_at(DATA.used).0).unwrap()];
    prepared_from_cells::<{ W * D * H }, { H + 1 }>(
        [W as u16, D as u16, H as u16],
        [W as i32 * 128, D as i32 * 128, 0],
        &LEVELS,
    )
};

// Coastal Red-and-White Striped Lighthouse (7x7x13)
voxel_asset!(
    LIGHTHOUSE,
    7,
    7,
    13,
    [
        [
            *b".ddddd.",
            *b"dsssssd",
            *b"dslllsd",
            *b"dslllsd",
            *b"dslllsd",
            *b"dsssssd",
            *b".ddddd."
        ],
        [
            *b"..lll..",
            *b".lllll.",
            *b"lllllll",
            *b"lllllll",
            *b"lllllll",
            *b".lllll.",
            *b"..lll.."
        ],
        [
            *b"..ooo..",
            *b".ooooo.",
            *b"ooooooo",
            *b"ooooooo",
            *b"ooooooo",
            *b".ooooo.",
            *b"..ooo.."
        ],
        [
            *b".......",
            *b"..lll..",
            *b".lllll.",
            *b".lllll.",
            *b".lllll.",
            *b"..lll..",
            *b"......."
        ],
        [
            *b".......",
            *b"..lll..",
            *b".lllll.",
            *b".lllll.",
            *b".lllll.",
            *b"..lll..",
            *b"......."
        ],
        [
            *b".......",
            *b"..ooo..",
            *b".ooooo.",
            *b".ooooo.",
            *b".ooooo.",
            *b"..ooo..",
            *b"......."
        ],
        [
            *b".......",
            *b"..ooo..",
            *b".ooooo.",
            *b".ooooo.",
            *b".ooooo.",
            *b"..ooo..",
            *b"......."
        ],
        [
            *b".......",
            *b"..lll..",
            *b".lllll.",
            *b".lllll.",
            *b".lllll.",
            *b"..lll..",
            *b"......."
        ],
        [
            *b".ddddd.",
            *b"dsssssd",
            *b"dslllsd",
            *b"dslllsd",
            *b"dslllsd",
            *b"dsssssd",
            *b".ddddd."
        ],
        [
            *b".......",
            *b"..bbb..",
            *b".byiyb.",
            *b".biiib.",
            *b".byiyb.",
            *b"..bbb..",
            *b"......."
        ],
        [
            *b".......",
            *b"..bbb..",
            *b".byiyb.",
            *b".biiib.",
            *b".byiyb.",
            *b"..bbb..",
            *b"......."
        ],
        [
            *b".......",
            *b"..ooo..",
            *b".ooooo.",
            *b".ooooo.",
            *b".ooooo.",
            *b"..ooo..",
            *b"......."
        ],
        [
            *b".......",
            *b".......",
            *b"...y...",
            *b"..yyy..",
            *b"...y...",
            *b".......",
            *b"......."
        ],
    ]
);

// Industrial Yellow Port Crane (7x11x11)
voxel_asset!(
    CRANE,
    7,
    11,
    11,
    [
        [
            *b".......",
            *b".......",
            *b".......",
            *b".d...d.",
            *b".......",
            *b".......",
            *b".d...d.",
            *b".......",
            *b".......",
            *b".......",
            *b"......."
        ],
        [
            *b".......",
            *b".......",
            *b".......",
            *b".y...y.",
            *b".......",
            *b".......",
            *b".y...y.",
            *b".......",
            *b".......",
            *b".......",
            *b"......."
        ],
        [
            *b".......",
            *b".......",
            *b".......",
            *b".yyyyy.",
            *b".y...y.",
            *b".y...y.",
            *b".yyyyy.",
            *b".......",
            *b".......",
            *b".......",
            *b"......."
        ],
        [
            *b".......",
            *b".......",
            *b".......",
            *b"..yyy..",
            *b"..yby..",
            *b"..yyy..",
            *b".......",
            *b".......",
            *b".......",
            *b".......",
            *b"......."
        ],
        [
            *b".......",
            *b".......",
            *b".......",
            *b"..yyy..",
            *b"..yky..",
            *b"..yyy..",
            *b".......",
            *b".......",
            *b".......",
            *b".......",
            *b"......."
        ],
        [
            *b".......",
            *b".......",
            *b".......",
            *b"..yyy..",
            *b"..yyy..",
            *b"..yyy..",
            *b".......",
            *b".......",
            *b".......",
            *b".......",
            *b"......."
        ],
        [
            *b".......",
            *b".......",
            *b".......",
            *b"...y...",
            *b"..yyy..",
            *b"...y...",
            *b".......",
            *b".......",
            *b".......",
            *b".......",
            *b"......."
        ],
        [
            *b"...k...",
            *b".......",
            *b".......",
            *b"..yyy..",
            *b"..yyy..",
            *b"..yyy..",
            *b".......",
            *b".......",
            *b".......",
            *b".......",
            *b"......."
        ],
        [
            *b"..yyy..",
            *b"..yyy..",
            *b"..yyy..",
            *b"..yyy..",
            *b"..yyy..",
            *b"..yyy..",
            *b"..yyy..",
            *b"..yyy..",
            *b"..ooo..",
            *b"..ooo..",
            *b"......."
        ],
        [
            *b"...a...",
            *b"...y...",
            *b"...y...",
            *b"...y...",
            *b"..lyi..",
            *b"...y...",
            *b"...y...",
            *b"...y...",
            *b"...a...",
            *b".......",
            *b"......."
        ],
        [
            *b".......",
            *b".......",
            *b".......",
            *b".......",
            *b"...a...",
            *b".......",
            *b".......",
            *b".......",
            *b".......",
            *b".......",
            *b"......."
        ],
    ]
);

// Stacked Maritime Shipping Containers (6x8x5)
voxel_asset!(
    CONTAINER,
    6,
    8,
    5,
    [
        [
            *b"k....k", *b"......", *b"......", *b"......", *b"......", *b"......", *b"......",
            *b"k....k"
        ],
        [
            *b"cccccc", *b"cooooc", *b"cooooc", *b"cooooc", *b"cooooc", *b"cooooc", *b"cooooc",
            *b"cccccc"
        ],
        [
            *b"lcoocl", *b"hooooh", *b"cooooc", *b"hooooh", *b"cooooc", *b"hooooh", *b"cooooc",
            *b"lcoocl"
        ],
        [
            *b"......", *b".tttt.", *b".tbbt.", *b".tttt.", *b".tbbt.", *b".tttt.", *b"......",
            *b"......"
        ],
        [
            *b"......", *b".lttl.", *b".bbbb.", *b".tttt.", *b".bbbb.", *b".lttl.", *b"......",
            *b"......"
        ],
    ]
);

// Tesla Storm Coil Tower (7x7x10)
voxel_asset!(
    COIL,
    7,
    7,
    10,
    [
        [
            *b".ddddd.",
            *b"dnnnnnd",
            *b"dnwwwnd",
            *b"dnwwwnd",
            *b"dnwwwnd",
            *b"dnnnnnd",
            *b".ddddd."
        ],
        [
            *b".......",
            *b"..www..",
            *b".wwwww.",
            *b".wwsww.",
            *b".wwwww.",
            *b"..www..",
            *b"......."
        ],
        [
            *b".......",
            *b".......",
            *b"..www..",
            *b"..wsw..",
            *b"..www..",
            *b".......",
            *b"......."
        ],
        [
            *b".......",
            *b"..mmm..",
            *b".m...m.",
            *b".m.w.m.",
            *b".m...m.",
            *b"..mmm..",
            *b"......."
        ],
        [
            *b".......",
            *b".......",
            *b"..www..",
            *b"..wsw..",
            *b"..www..",
            *b".......",
            *b"......."
        ],
        [
            *b".......",
            *b"..ppp..",
            *b".p...p.",
            *b".p.w.p.",
            *b".p...p.",
            *b"..ppp..",
            *b"......."
        ],
        [
            *b".......",
            *b".......",
            *b"...s...",
            *b"..sws..",
            *b"...s...",
            *b".......",
            *b"......."
        ],
        [
            *b".......",
            *b"..mmm..",
            *b".mmiim.",
            *b".miiim.",
            *b".mmiim.",
            *b"..mmm..",
            *b"......."
        ],
        [
            *b".......",
            *b".......",
            *b"..mim..",
            *b"..iii..",
            *b"..mim..",
            *b".......",
            *b"......."
        ],
        [
            *b".......",
            *b".......",
            *b".......",
            *b"...i...",
            *b".......",
            *b".......",
            *b"......."
        ],
    ]
);

// Harbor Control Radar Station (6x6x7)
voxel_asset!(
    RADAR,
    6,
    6,
    7,
    [
        [
            *b"dddddd", *b"dssssd", *b"dssssd", *b"dssssd", *b"dssssd", *b"dddddd"
        ],
        [
            *b"llllll", *b"lbbbbl", *b"lssssl", *b"lssssl", *b"lbbbbl", *b"llllll"
        ],
        [
            *b".ssss.", *b"slllls", *b"slllls", *b"slllls", *b"slllls", *b".ssss."
        ],
        [
            *b"......", *b"......", *b"..dd..", *b"..dd..", *b"......", *b"......"
        ],
        [
            *b"......", *b"..ll..", *b".llsl.", *b".llsl.", *b"..ll..", *b"......"
        ],
        [
            *b"......", *b"..ll..", *b"..la..", *b"..ll..", *b"......", *b"......"
        ],
        [
            *b"......", *b"......", *b"...i..", *b"......", *b"......", *b"......"
        ],
    ]
);

// Dockside Mooring Beacon (3x3x7)
voxel_asset!(
    BEACON,
    3,
    3,
    7,
    [
        [*b"ddd", *b"dsd", *b"ddd"],
        [*b"...", *b".s.", *b"..."],
        [*b"...", *b".s.", *b"..."],
        [*b"...", *b".l.", *b"..."],
        [*b".l.", *b"lsl", *b".l."],
        [*b".y.", *b"yiy", *b".y."],
        [*b"...", *b".i.", *b"..."],
    ]
);

// Floating Ocean Channel Buoy (5x5x6)
voxel_asset!(
    BUOY,
    5,
    5,
    6,
    [
        [*b".ooo.", *b"ooooo", *b"ooooo", *b"ooooo", *b".ooo."],
        [*b".lll.", *b"loool", *b"loool", *b"loool", *b".lll."],
        [*b".....", *b"..o..", *b".ooo.", *b"..o..", *b"....."],
        [*b".....", *b".....", *b"..l..", *b".....", *b"....."],
        [*b".....", *b"..a..", *b".aia.", *b"..a..", *b"....."],
        [*b".....", *b".....", *b"..i..", *b".....", *b"....."],
    ]
);
