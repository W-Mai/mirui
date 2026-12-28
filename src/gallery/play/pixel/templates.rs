//! Four editable poses per pattern, packed once into the same four-bit
//! cells as a brush stroke. The thumbnails and canvas use these exact frames.
use super::types::{FRAME_COUNT, GRID_HEIGHT, GRID_WIDTH, PixelFrames, TEMPLATE_COUNT};

const STRIP: usize = (GRID_WIDTH as usize + 1) * FRAME_COUNT as usize - 1;
const fn pattern(rows: [&[u8; STRIP]; GRID_HEIGHT as usize]) -> PixelFrames {
    let mut pixels = PixelFrames::EMPTY;
    let mut y = 0;
    while y < GRID_HEIGHT {
        let mut frame = 0;
        while frame < FRAME_COUNT {
            let mut x = 0;
            while x < GRID_WIDTH {
                let i = frame as usize * (GRID_WIDTH as usize + 1) + x as usize;
                let color = match rows[y as usize][i] {
                    b'.' => 0,
                    digit @ b'1'..=b'9' => digit - b'0',
                    b'R' => 10,
                    b'P' => 11,
                    b'W' => 12,
                    _ => panic!("invalid thread colour"),
                };
                pixels.set(frame, x, y, color);
                x += 1;
            }
            frame += 1;
        }
        y += 1;
    }
    pixels
}

static PATTERNS: [PixelFrames; TEMPLATE_COUNT as usize] = [
    // Wave, reach, blink and step. The tip of the antenna trails the landing.
    pattern([
        b".....33..... ......3..... ....33...... ......33....",
        b"......1..... .....11..... .....1...... ......1.....",
        b"....1111.... ...111111... ...11111.... ....1111....",
        b"...111111... ..11111111.W ..1111111... ...111111...",
        b"..11WW1WW1.. ..1WW11WW1.1 ..11111111.. ..1WW1WW11..",
        b"..11W91W91.1 ..1W911W911. ..19911991.. ..1W91W911..",
        b".11P1111P11. .11P1111P1.. ..1P1111P11. .11P1111P11.",
        b".1.711117... 1..711117... .1.711117..1 .1.711117..1",
        b".W..7447.... W..174471... W..174471..W .W..7447...W",
        b"....1..1.... ....1..11... ...11..1.... ....1..1....",
        b"...66..66... ...66...66.. ..66...66... ...66..66...",
        b"............ ............ ............ ............",
    ]),
    // A gust first bends the stalk. The blades catch up, then overshoot.
    pattern([
        b"............ ............ ............ ............",
        b".......33... ............ ...33....... ....33......",
        b"......322... ..22....33.. ..322....22. ....22......",
        b"..222.22.... ...222.3222. ...22..222.. .22.22.22...",
        b"...2222..... .....2222... ....2222.... .2222222....",
        b".....2...3.. ......2..... .3...2...... ...222......",
        b".....2...... ......2..... .....2...... .....2...3..",
        b"..33333333.. ..33333333.. ..33333333.. ..33333333..",
        b"...4W4444... ...4W4444... ...4W4444... ...4W4444...",
        b"...44RR44... ...44RR44... ...44RR44... ...44RR44...",
        b"...444444... ...444444... ...444444... ...444444...",
        b"....4444.... ....4444.... ....4444.... ....4444....",
    ]),
    // Lift the note on the downstroke and fold its wings on the way back up.
    pattern([
        b"............ ............ ............ ............",
        b".....44..... ............ ............ ............",
        b"3....33....3 .....44..... ............ .....44.....",
        b"33WWWWWWWW33 .....33..... .....44..... .....33.....",
        b".3W6WWWW6W3. ..WWWWWWWW.. .....33..... ..WWWWWWWW..",
        b"..W56WW65W.. 33W6WWWW6W33 ..WWWWWWWW.. ..W6WWWW6W..",
        b"..W55RR55W.. .3W56WW65W3. ..W6WWWW6W.. ..W56WW65W..",
        b"..55555555.. ..W55RR55W.. ..W56WW65W.. .3W55RR55W3.",
        b"..88888888.. ..55555555.. .3W55RR55W3. 3.55555555.3",
        b"............ ..88888888.. 335555555533 ..88888888..",
        b"............ ............ 3.88888888.3 ............",
        b"............ ............ ............ ............",
    ]),
    // Footfall, compression, spring and extension. The red scarf follows the body.
    pattern([
        b"............ ............ .W...W...... ............",
        b".W...W...... ............ .PWWWP...... .W...W......",
        b".PWWWP...... .W...W...... WWWWWWW..... .PWWWP......",
        b"WWWWWWW..... .PWWWP...... W9WW9WW.RRR. WWWWWWW.....",
        b"W9WW9WW..... WWWWWWW..RR. WWPWWWWRR..W W9WW9WW.....",
        b"WWPWWWW...W. W9WW9WWRR..W .WWWWWR...WW WWPWWWW...RR",
        b".WWWWWRR..WP WWPWWWW...WW ..RRRRRWWWW. .WWWWWRRRR..",
        b"..RRRRRRR.W. .WWWWWR..WW. .WWWWWWWWW.. ..RRRRR...WP",
        b"..WWWWWWWW.. ..RRRRRW.W.. WWW555WWWWW. ..WWWWWWWWW.",
        b"...WW55WW... ...WWWWWWW.. .P....5...WW .WWW55WWWW..",
        b"..WW..5WW... ...WW55WW... ...........P WW..5..WW...",
        b"..WP...PWW.. ...PWP.WP... ............ P...W..WP...",
    ]),
];

impl PixelFrames {
    pub(crate) fn template(kind: u8) -> Option<Self> {
        PATTERNS.get(usize::from(kind)).copied()
    }
}
