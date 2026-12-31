//! Backdrop presets, semantic viewport palette, cached checkerboard tile, and
//! clipped source-pixel grid rendering.

use mirui::core::cache::Handle;
use mirui::render::command::{CompositeMode, DrawCommand};
use mirui::render::texture::{ColorFormat, Texture};
use mirui::types::{Color, Fixed, Point, Rect};
use mirui::ui::theme::{ColorToken, Theme, ThemedColor};
use mirui::ui::view::PaintCtx;

use crate::projection::mul_div_fixed;
use crate::sync::Gate;

/// Default checkerboard square size in logical pixels.
pub const CHECKER_CELL_PX: i32 = 14;
/// Number of checker squares per cached tile axis (even count guarantees seamless tiling).
pub const CHECKER_TILE_CELLS: i32 = 16;
/// Cached checkerboard tile side in logical pixels (`224×224`).
pub const CHECKER_TILE_PX: i32 = CHECKER_CELL_PX * CHECKER_TILE_CELLS;

/// Backdrop style behind transparent pixel assets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AssetBackdrop {
    #[default]
    Checker,
    Dark,
    Light,
    /// Solid straight-alpha RGBA backdrop color.
    Custom(Color),
}

impl AssetBackdrop {
    /// Cycle through the three built-in presets (`Checker -> Dark -> Light -> Checker`).
    #[inline]
    pub const fn next(self) -> Self {
        match self {
            Self::Checker => Self::Dark,
            Self::Dark => Self::Light,
            Self::Light | Self::Custom(_) => Self::Checker,
        }
    }

    #[inline]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Checker => "Checker",
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::Custom(_) => "Custom",
        }
    }
}

/// Semantic [`ThemedColor`] roles used to style [`AssetViewport`](crate::AssetViewport) and its
/// composable layers. Defaults exclusively to built-in semantic [`ColorToken`]s
/// with zero hardcoded RGB literals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssetViewportPalette {
    pub checker_a: ThemedColor,
    pub checker_b: ThemedColor,
    pub backdrop_dark: ThemedColor,
    pub backdrop_light: ThemedColor,
    pub border: ThemedColor,
    pub ink: ThemedColor,
    pub shadow: ThemedColor,
    pub hover_outline: ThemedColor,
    pub highlight_outline: ThemedColor,
    pub loupe_bg: ThemedColor,
}

impl Default for AssetViewportPalette {
    fn default() -> Self {
        Self {
            checker_a: ThemedColor::Token(ColorToken::Surface),
            checker_b: ThemedColor::Token(ColorToken::SurfaceVariant),
            backdrop_dark: ThemedColor::Token(ColorToken::Shadow),
            backdrop_light: ThemedColor::Token(ColorToken::OnPrimary),
            border: ThemedColor::Token(ColorToken::Outline),
            ink: ThemedColor::Token(ColorToken::OnSurface),
            shadow: ThemedColor::Token(ColorToken::Shadow),
            hover_outline: ThemedColor::Token(ColorToken::Focus),
            highlight_outline: ThemedColor::Token(ColorToken::Primary),
            loupe_bg: ThemedColor::Token(ColorToken::SurfaceVariant),
        }
    }
}

struct CheckerTileEntry {
    light: Color,
    dark: Color,
    cell_px: u16,
    tile_px: u16,
    texture: Handle<Texture<'static>>,
}

impl CheckerTileEntry {
    fn build(light: Color, dark: Color, cell_px: u16) -> Option<Self> {
        let cell = usize::from(cell_px.max(1));
        let side = cell.checked_mul(CHECKER_TILE_CELLS as usize)?;
        let tile_px = u16::try_from(side).ok()?;
        let mut tex = Texture::owned(tile_px, tile_px, ColorFormat::RGBA8888).ok()?;
        let light_c = Color::rgb(light.r, light.g, light.b);
        let dark_c = Color::rgb(dark.r, dark.g, dark.b);
        {
            let mut px = tex.pixels_mut().ok()?;
            for y in 0..side {
                let cy = y / cell;
                for x in 0..side {
                    let cx = x / cell;
                    let col = if (cx + cy) & 1 == 0 {
                        &light_c
                    } else {
                        &dark_c
                    };
                    px.set_pixel(x as i32, y as i32, col);
                }
            }
        }
        Some(Self {
            light,
            dark,
            cell_px: cell_px.max(1),
            tile_px,
            texture: Handle::new(tex),
        })
    }
}

/// World-stored (or caller-held) cached opaque RGBA checkerboard tile.
///
/// Rebuilds only when the resolved checker colors change (for example across a
/// theme switch), ensuring zero per-frame heap allocations across `no_std + alloc`,
/// `sync`, desktop, and `wasm32` targets without `thread_local!`.
pub struct CachedCheckerTile {
    cell_px: u16,
    entry: Gate<Option<CheckerTileEntry>>,
}

impl Default for CachedCheckerTile {
    fn default() -> Self {
        Self::new()
    }
}

impl CachedCheckerTile {
    /// Create an empty cache using [`CHECKER_CELL_PX`] (`14px`) squares.
    pub fn new() -> Self {
        Self::with_cell_px(CHECKER_CELL_PX as u16)
    }

    /// Create an empty cache with a custom checker cell size in logical pixels.
    pub fn with_cell_px(cell_px: u16) -> Self {
        Self {
            cell_px: cell_px.max(1),
            entry: Gate::new(None),
        }
    }

    /// Return the cached tile texture for `(light, dark)`, rebuilding once on mismatch.
    pub fn get_or_build(
        &self,
        light: Color,
        dark: Color,
    ) -> Option<(Handle<Texture<'static>>, i32)> {
        self.entry
            .with(|slot| {
                let matches = matches!(
                    slot.as_ref(),
                    Some(t) if t.light == light && t.dark == dark && t.cell_px == self.cell_px
                );
                if !matches {
                    *slot = CheckerTileEntry::build(light, dark, self.cell_px);
                }
                slot.as_ref()
                    .map(|t| (t.texture.clone(), i32::from(t.tile_px)))
            })
            .flatten()
    }

    /// Drop any cached tile texture to reclaim memory.
    pub fn clear(&self) {
        let _ = self.entry.with(|slot| *slot = None);
    }
}

/// Draw a clipped transparency backdrop (`Checker`, `Dark`, `Light`, or `Custom`).
///
/// When `cache` is provided, `Checker` blits a cached opaque `224×224` tile
/// anchored to `(rect.x, rect.y)` with zero steady-state allocations. When
/// `cache` is `None`, it falls back cleanly to clipped checker `Fill` rects.
pub fn draw_backdrop(
    paint: &mut PaintCtx<'_>,
    rect: Rect,
    backdrop: AssetBackdrop,
    palette: &AssetViewportPalette,
    theme: &Theme,
    cache: Option<&CachedCheckerTile>,
) {
    let Some(vis) = rect.intersect(&paint.clip()) else {
        return;
    };
    let transform = paint.transform();
    let quad = paint.quad();
    let state = paint.state();
    match backdrop {
        AssetBackdrop::Dark => {
            paint.draw(&DrawCommand::Fill {
                area: vis,
                transform,
                quad,
                color: palette.backdrop_dark.resolve_in(theme, state),
                radius: Fixed::ZERO,
                opa: 255,
            });
        }
        AssetBackdrop::Light => {
            paint.draw(&DrawCommand::Fill {
                area: vis,
                transform,
                quad,
                color: palette.backdrop_light.resolve_in(theme, state),
                radius: Fixed::ZERO,
                opa: 255,
            });
        }
        AssetBackdrop::Custom(color) => {
            paint.draw(&DrawCommand::Fill {
                area: vis,
                transform,
                quad,
                color,
                radius: Fixed::ZERO,
                opa: color.a,
            });
        }
        AssetBackdrop::Checker => {
            let light = palette.checker_a.resolve_in(theme, state);
            let dark = palette.checker_b.resolve_in(theme, state);
            let ox = rect.x.to_int();
            let oy = rect.y.to_int();
            let vx0 = vis.x.floor().to_int();
            let vy0 = vis.y.floor().to_int();
            let vx1 = (vis.x + vis.w).ceil().to_int();
            let vy1 = (vis.y + vis.h).ceil().to_int();
            if vx1 <= vx0 || vy1 <= vy0 {
                return;
            }
            if let Some((tile, tile_px)) = cache.and_then(|c| c.get_or_build(light, dark)) {
                let tx0 = (vx0 - ox).div_euclid(tile_px);
                let ty0 = (vy0 - oy).div_euclid(tile_px);
                let tx1 = (vx1 - ox - 1).div_euclid(tile_px);
                let ty1 = (vy1 - oy - 1).div_euclid(tile_px);
                let tile_size = Point::new(Fixed::from_int(tile_px), Fixed::from_int(tile_px));
                for ty in ty0..=ty1 {
                    let py = Fixed::from_int(oy + ty * tile_px);
                    for tx in tx0..=tx1 {
                        let px = Fixed::from_int(ox + tx * tile_px);
                        paint.draw(&DrawCommand::Blit {
                            pos: Point::new(px, py),
                            size: tile_size,
                            transform,
                            quad,
                            texture: &tile,
                            src_rect: None,
                            opa: 255,
                            radius: Fixed::ZERO,
                            composite: CompositeMode::SourceOver,
                        });
                    }
                }
                return;
            }
            paint.draw(&DrawCommand::Fill {
                area: vis,
                transform,
                quad,
                color: dark,
                radius: Fixed::ZERO,
                opa: 255,
            });
            let cell = CHECKER_CELL_PX;
            let cx0 = (vx0 - ox).div_euclid(cell);
            let cy0 = (vy0 - oy).div_euclid(cell);
            let cx1 = (vx1 - ox - 1).div_euclid(cell);
            let cy1 = (vy1 - oy - 1).div_euclid(cell);
            for cy in cy0..=cy1 {
                let py = Fixed::from_int(oy + cy * cell);
                for cx in cx0..=cx1 {
                    if (cx + cy) & 1 != 0 {
                        continue;
                    }
                    let px = Fixed::from_int(ox + cx * cell);
                    let cell_rect = Rect::new(px, py, Fixed::from_int(cell), Fixed::from_int(cell));
                    if let Some(clipped) = cell_rect.intersect(&vis) {
                        paint.draw(&DrawCommand::Fill {
                            area: clipped,
                            transform,
                            quad,
                            color: light,
                            radius: Fixed::ZERO,
                            opa: 255,
                        });
                    }
                }
            }
        }
    }
}

/// Draw a clipped 1px source-pixel boundary grid aligned strictly to
/// `src_w × src_h` inside `dst`, emitting only grid lines intersecting `paint.clip()`.
pub fn draw_pixel_grid(
    paint: &mut PaintCtx<'_>,
    dst: Rect,
    src_w: u16,
    src_h: u16,
    color: Color,
    opa: u8,
) {
    if opa == 0 || (src_w <= 1 && src_h <= 1) {
        return;
    }
    let Some(vis) = dst.intersect(&paint.clip()) else {
        return;
    };
    let sw = src_w.max(1);
    let sh = src_h.max(1);
    let sw_f = Fixed::from_int(i32::from(sw));
    let sh_f = Fixed::from_int(i32::from(sh));
    let px_w = dst.w / sw_f;
    let px_h = dst.h / sh_f;
    if px_w < Fixed::from_int(3) || px_h < Fixed::from_int(3) {
        return;
    }
    let start_col = ((vis.x - dst.x) / px_w)
        .floor()
        .to_int()
        .clamp(1, i32::from(sw)) as u16;
    let end_col = ((vis.x + vis.w - dst.x) / px_w)
        .ceil()
        .to_int()
        .clamp(0, i32::from(sw)) as u16;
    let start_row = ((vis.y - dst.y) / px_h)
        .floor()
        .to_int()
        .clamp(1, i32::from(sh)) as u16;
    let end_row = ((vis.y + vis.h - dst.y) / px_h)
        .ceil()
        .to_int()
        .clamp(0, i32::from(sh)) as u16;
    let transform = paint.transform();
    let quad = paint.quad();
    for gx in start_col..end_col {
        let x = dst.x + mul_div_fixed(Fixed::from_int(i32::from(gx)), dst.w, sw_f).round();
        paint.draw(&DrawCommand::Fill {
            area: Rect::new(x, vis.y, Fixed::ONE, vis.h),
            transform,
            quad,
            color,
            radius: Fixed::ZERO,
            opa,
        });
    }
    for gy in start_row..end_row {
        let y = dst.y + mul_div_fixed(Fixed::from_int(i32::from(gy)), dst.h, sh_f).round();
        paint.draw(&DrawCommand::Fill {
            area: Rect::new(vis.x, y, vis.w, Fixed::ONE),
            transform,
            quad,
            color,
            radius: Fixed::ZERO,
            opa,
        });
    }
}
