//! Static, indexed plates and separate moving parts. The basic rasterizer
//! sees axis-aligned blits and fills in local pixels, including on rotation.
use crate::gallery::play::art::{Backdrop, Tiles};
use crate::gallery::play::paint::PlayPainter;
use crate::gallery::play::plane::Vec2;
use crate::prelude::*;
use crate::ui::view::PaintCtx;

pub(super) const INK: Color = Color::rgb(5, 16, 53);
pub(super) const WHITE: Color = Color::rgb(255, 251, 234);
pub(super) const CYAN: Color = Color::rgb(70, 255, 237);
pub(super) const GOLD: Color = Color::rgb(255, 203, 50);
pub(super) const DIM: Color = Color::rgb(185, 215, 255);
pub(super) const RED: Color = Color::rgb(255, 83, 100);

pub(super) fn contract_icon(job: crate::gallery::play::shell_town::Job) -> u8 {
    use crate::gallery::play::shell_town::Job;
    match job {
        Job::Timber => WOOD,
        Job::Escort => URCHIN,
        Job::Guard => BOLT,
        Job::Rescue => BOAT,
    }
}

pub(super) const MAST: u8 = 6;
pub(super) const GEAR_BASE: u8 = 9;
pub(super) const WOOD: u8 = 14;
pub(super) const BOAT: u8 = 15;
pub(super) const CHEST: u8 = 16;
pub(super) const ROCK: u8 = 17;
pub(super) const URCHIN: u8 = 18;
pub(super) const HEART: u8 = 26;
pub(super) const LOCK: u8 = 27;
pub(super) const FIRE: u8 = 28;
pub(super) const BOLT: u8 = 29;
pub(super) const INCOMING: u8 = 30;
const SHADOW: u8 = 31;

// Atlas order, four nine-slice caps per row followed by the small marks.
#[repr(u8)]
#[derive(Clone, Copy)]
pub(super) enum Face {
    Inset,
    Blue,
    Launch,
    Muted,
    Selected,
    Panel,
    Gold,
    Violet,
    Coral,
    Navigation,
    Counter,
    Rail,
    BlueDown,
    LaunchDown,
    GoldDown,
    NavigationDown,
}

impl Face {
    pub(super) fn pressed(self) -> Self {
        match self {
            Self::Launch | Self::Selected => Self::LaunchDown,
            Self::Gold => Self::GoldDown,
            Self::Blue | Self::Violet => Self::BlueDown,
            Self::Navigation => Self::NavigationDown,
            _ => self,
        }
    }
}

pub(super) struct Artwork {
    pub(super) actors: Tiles,
    pub(super) tackle: Tiles,
    pub(super) pier: Tiles,
    pub(super) school: Tiles,
    pub(super) coasts: Tiles,
    pub(super) outcrops: Tiles,
    pub(super) strand: Tiles,
    pub(super) faces: Tiles,
    pub(super) marks: Tiles,
    pub(super) water: [Backdrop; 13],
    pub(super) boss: Backdrop,
    pub(super) haven: Backdrop,
}

impl Artwork {
    pub(super) fn open() -> Self {
        macro_rules! texture {
            ($name:literal) => {
                include_bytes!(concat!("../assets/shell_town/", $name, ".mirx"))
            };
        }
        Self {
            tackle: Tiles::open(texture!("tackle"), 16),
            pier: Tiles::open(texture!("pier"), 48),
            school: Tiles::open(texture!("pier"), 24),
            actors: Tiles::open(texture!("actors"), 64),
            coasts: Tiles::open(texture!("coasts"), 96),
            outcrops: Tiles::open(texture!("outcrops"), 64),
            strand: Tiles::open(texture!("strand"), 32),
            faces: Tiles::open(texture!("faces"), 32),
            marks: Tiles::open(texture!("faces"), 16),
            water: [
                Backdrop::open(texture!("water0")),
                Backdrop::open(texture!("water1")),
                Backdrop::open(texture!("water2")),
                Backdrop::open(texture!("water3")),
                Backdrop::open(texture!("water4")),
                Backdrop::open(texture!("water5")),
                Backdrop::open(texture!("water6")),
                Backdrop::open(texture!("water7")),
                Backdrop::open(texture!("water8")),
                Backdrop::open(texture!("water9")),
                Backdrop::open(texture!("water10")),
                Backdrop::open(texture!("water11")),
                Backdrop::open(texture!("water12")),
            ],
            boss: Backdrop::open(texture!("boss")),
            haven: Backdrop::open(texture!("harbor")),
        }
    }
}

pub(super) fn xy(p: Vec2) -> (i32, i32) {
    (p.x.round().to_int(), p.y.round().to_int())
}

pub(super) fn wobble(t: u32, period: u32, extent: i32) -> i32 {
    let a = Fixed::from_int(((t % period) * 360 / period) as i32);
    (Fixed::sin_deg(a) * extent).round().to_int()
}

pub(super) struct Frame<'a, 'b, 'f> {
    pub p: PlayPainter<'a, 'f>,
    pub art: &'b Artwork,
    area: Rect,
    pub w: i32,
    pub h: i32,
    pub t: u32,
}

impl<'a, 'b, 'f> Frame<'a, 'b, 'f> {
    pub fn new(paint: &'a mut PaintCtx<'f>, art: &'b Artwork, w: i32, h: i32, t: u32) -> Self {
        let transform = paint.transform();
        let area = paint.rect();
        Self {
            p: PlayPainter::new(paint, transform),
            art,
            area,
            w,
            h,
            t,
        }
    }

    pub fn bounds(&self, x: i32, y: i32, w: i32, h: i32) -> Rect {
        let map_x = |u: i32| (self.area.w * u / self.w).round() + self.area.x;
        let map_y = |v: i32| (self.area.h * v / self.h).round() + self.area.y;
        let left = map_x(x);
        let top = map_y(y);
        Rect::new(left, top, map_x(x + w) - left, map_y(y + h) - top)
    }
    pub fn center(&self, x: i32, y: i32, w: i32, h: i32) -> Rect {
        self.bounds(x - w / 2, y - h / 2, w, h)
    }

    pub fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, color: Color) {
        let r = self.bounds(x, y, w, h);
        if self.p.visible(r) {
            self.p.fill(r, color, Fixed::ZERO);
        }
    }

    pub fn dot(&mut self, x: i32, y: i32, size: i32, color: Color) {
        let r = self.center(x, y, size, size);
        if self.p.visible(r) {
            self.p.fill(r, color, r.w / 2);
        }
    }

    pub fn shade(&mut self, x: i32, y: i32, w: i32, h: i32, opacity: u8) {
        self.sprite(SHADOW, x, y, w, h, opacity);
    }

    pub fn glint(&mut self, x: i32, y: i32, r: i32, color: Color) {
        if r > 0 {
            self.fill(x - r, y, 2 * r + 1, 1, color);
            self.fill(x, y - r, 1, 2 * r + 1, color);
            self.fill(x - 1, y - 1, 3, 3, WHITE);
        }
    }

    pub fn ring(&mut self, x: i32, y: i32, r: i32, color: Color) {
        let area = self.center(x, y, r * 2, r * 2);
        if self.p.visible(area) {
            self.p.border(
                area,
                color,
                (self.area.w / self.w).max(Fixed::ONE),
                area.w / 2,
            );
        }
    }

    pub fn actor(&mut self, actor: u8, x: i32, y: i32, size: i32) {
        self.sprite(actor, x, y, size, size, 255);
    }

    pub fn sprite(&mut self, actor: u8, x: i32, y: i32, w: i32, h: i32, opacity: u8) {
        let rect = self.center(x, y, w, h);
        self.art.actors.overlay(&mut self.p, actor, rect, opacity);
    }

    pub fn coast(&mut self, id: u8, x: i32, y: i32, side: i32) {
        let area = self.center(x, y, side, side);
        self.art.coasts.draw(&mut self.p, id, area);
    }

    // Preserve the aspect ratio. The viewport crops the quiet outer sea.
    pub fn sea(&mut self, id: usize) {
        let span = self.w.max(self.h);
        let w = Fixed::from_ratio(256 * self.w, span);
        let h = Fixed::from_ratio(256 * self.h, span);
        let half = Fixed::from_int(128);
        let src = Rect::new(half - w / 2, half - h / 2, w, h);
        self.art.water[id].region(&mut self.p, src, self.area);
    }
}
