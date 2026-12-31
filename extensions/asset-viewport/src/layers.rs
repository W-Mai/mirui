//! Composable `Position::Absolute` leaf views used by [`AssetViewport`](crate::AssetViewport):
//! [`AssetBackdropView`], [`AssetSpriteView`], and [`AssetHighlightView`].

use mirui::core::cache::Handle;
use mirui::render::command::{CompositeMode, DrawCommand};
use mirui::render::texture::Texture;
use mirui::types::{Fixed, Point, Rect};
use mirui::ui::View;
use mirui::ui::theme::{ColorToken, Theme, ThemedColor};

use crate::backdrop::{
    AssetBackdrop, AssetViewportPalette, CachedCheckerTile, draw_backdrop, draw_pixel_grid,
};
use crate::projection::PIXEL_GRID_MIN_SCALE;

/// Halo padding around the sprite `dst` inside [`AssetSpriteView`] so its shadow
/// (`[-3, +1, +6, +5]`) and 1px hairline border (`[-1, -1, +2, +2]`) stay
/// strictly inside `AssetSpriteView`'s `ComputedRect` / `PaintedCoverage`.
pub const SPRITE_HALO_LEFT: i32 = 4;
pub const SPRITE_HALO_TOP: i32 = 2;
pub const SPRITE_HALO_RIGHT: i32 = 4;
pub const SPRITE_HALO_BOTTOM: i32 = 7;

/// Halo padding around a highlighted pixel cell inside [`AssetHighlightView`]
/// so the pulsing outer reticle stays strictly inside its `PaintedCoverage`.
pub const HIGHLIGHT_HALO_PAD: i32 = 2;

/// Static stage backdrop (`Checker` / `Dark` / `Light` / `Custom`), isolated
/// from sprite pan/zoom/hover/highlight updates so `PaintedCoverage` clips
/// redraws strictly to moved foreground regions.
#[mirui::component]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct AssetBackdropView {
    #[property]
    pub backdrop: AssetBackdrop,
    #[property]
    pub palette: AssetViewportPalette,
}

#[mirui::view(component = AssetBackdropView, name = "AssetBackdropView", priority = 40)]
fn asset_backdrop_render(
    comp: component!(),
    paint: paint!(),
    theme: res!(Theme),
    cache: res!(optional CachedCheckerTile),
) {
    draw_backdrop(
        paint,
        paint.rect(),
        comp.backdrop,
        &comp.palette,
        &theme,
        cache.as_deref(),
    );
}

/// Return the [`View`] for [`AssetBackdropView`].
pub fn backdrop_view() -> View {
    asset_backdrop_render::view()
}

/// Tight `Position::Absolute` sprite artboard rendering elevation shadow, 1px
/// hairline frame, crisp nearest-neighbor texture blit, and optional `>= 4×`
/// source-pixel grid strictly inside its `ComputedRect`.
#[mirui::component]
#[derive(Clone, Default)]
pub struct AssetSpriteView {
    #[property]
    pub texture: Option<Handle<Texture<'static>>>,
    #[property]
    pub backdrop: AssetBackdrop,
    #[property]
    pub pixel_grid: bool,
    #[property]
    pub effective_scale: Fixed,
    #[property]
    pub frame_rev: u64,
    #[property]
    pub palette: AssetViewportPalette,
}

#[mirui::view(component = AssetSpriteView, name = "AssetSpriteView", priority = 50)]
fn asset_sprite_render(comp: component!(), paint: paint!(), theme: res!(Theme)) {
    let _ = comp.frame_rev;
    let Some(tex) = comp.texture.as_ref() else {
        return;
    };
    let rect = paint.rect();
    let dst = Rect::new(
        rect.x + Fixed::from_int(SPRITE_HALO_LEFT),
        rect.y + Fixed::from_int(SPRITE_HALO_TOP),
        (rect.w - Fixed::from_int(SPRITE_HALO_LEFT + SPRITE_HALO_RIGHT)).max(Fixed::ZERO),
        (rect.h - Fixed::from_int(SPRITE_HALO_TOP + SPRITE_HALO_BOTTOM)).max(Fixed::ZERO),
    );
    if dst.w <= Fixed::ZERO || dst.h <= Fixed::ZERO {
        return;
    }

    let clip = paint.clip();
    let transform = paint.transform();
    let quad = paint.quad();
    let state = paint.state();
    let shadow = comp.palette.shadow.resolve_in(&theme, state);
    let border = comp.palette.border.resolve_in(&theme, state);
    let ink = comp.palette.ink.resolve_in(&theme, state);

    let shadow_rect = Rect::new(
        dst.x - Fixed::from_int(3),
        dst.y + Fixed::ONE,
        dst.w + Fixed::from_int(6),
        dst.h + Fixed::from_int(5),
    );
    let frame_outer = Rect::new(
        dst.x - Fixed::ONE,
        dst.y - Fixed::ONE,
        dst.w + Fixed::from_int(2),
        dst.h + Fixed::from_int(2),
    );
    if shadow_rect.intersect(&clip).is_some() {
        paint.draw(&DrawCommand::Fill {
            area: shadow_rect,
            transform,
            quad,
            color: shadow,
            radius: Fixed::from_int(4),
            opa: 72,
        });
    }
    if frame_outer.intersect(&clip).is_some() {
        paint.draw(&DrawCommand::Border {
            area: frame_outer,
            transform,
            quad,
            color: border.blend_with(ink, Fixed::from_f32(0.18)),
            width: Fixed::ONE,
            radius: Fixed::ZERO,
            opa: 170,
        });
    }

    if dst.intersect(&clip).is_some() {
        paint.draw(&DrawCommand::Blit {
            pos: Point::new(dst.x, dst.y),
            size: Point::new(dst.w, dst.h),
            transform,
            quad,
            texture: tex,
            src_rect: None,
            opa: 255,
            radius: Fixed::ZERO,
            composite: CompositeMode::SourceOver,
        });
    }

    if comp.pixel_grid && comp.effective_scale >= PIXEL_GRID_MIN_SCALE {
        let grid_color = match comp.backdrop {
            AssetBackdrop::Light => shadow,
            AssetBackdrop::Checker | AssetBackdrop::Dark | AssetBackdrop::Custom(_) => ink,
        };
        let grid_opa = if comp.effective_scale >= Fixed::from_int(8) {
            42
        } else {
            28
        };
        draw_pixel_grid(paint, dst, tex.width(), tex.height(), grid_color, grid_opa);
    }
}

/// Return the [`View`] for [`AssetSpriteView`].
pub fn sprite_view() -> View {
    asset_sprite_render::view()
}

/// Tight `Position::Absolute` pulsing highlight reticle for [`HighlightPixel`](crate::HighlightPixel).
#[mirui::component]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssetHighlightView {
    #[property]
    pub color: ThemedColor,
    #[property]
    pub shadow_color: ThemedColor,
    #[property]
    pub opacity: u8,
}

impl Default for AssetHighlightView {
    fn default() -> Self {
        Self {
            color: ThemedColor::Token(ColorToken::Primary),
            shadow_color: ThemedColor::Token(ColorToken::Shadow),
            opacity: 255,
        }
    }
}

#[mirui::view(component = AssetHighlightView, name = "AssetHighlightView", priority = 60)]
fn asset_highlight_render(comp: component!(), paint: paint!(), theme: res!(Theme)) {
    if comp.opacity == 0 {
        return;
    }
    let rect = paint.rect();
    let pad = Fixed::from_int(HIGHLIGHT_HALO_PAD);
    let inner_w = rect.w - pad * Fixed::from_int(2);
    let inner_h = rect.h - pad * Fixed::from_int(2);
    if inner_w <= Fixed::ZERO || inner_h <= Fixed::ZERO {
        return;
    }
    let clip = paint.clip();
    if rect.intersect(&clip).is_none() {
        return;
    }
    let transform = paint.transform();
    let quad = paint.quad();
    let state = paint.state();
    let accent = comp.color.resolve_in(&theme, state);
    let shadow = comp.shadow_color.resolve_in(&theme, state);

    let shadow_rect = Rect::new(
        rect.x + Fixed::ONE,
        rect.y + Fixed::ONE,
        (rect.w - Fixed::from_int(2)).max(Fixed::ONE),
        (rect.h - Fixed::from_int(2)).max(Fixed::ONE),
    );
    paint.draw(&DrawCommand::Border {
        area: shadow_rect,
        transform,
        quad,
        color: shadow,
        width: Fixed::ONE,
        radius: Fixed::ZERO,
        opa: comp.opacity / 2,
    });

    let stroke = if inner_w >= Fixed::from_int(6) && inner_h >= Fixed::from_int(6) {
        Fixed::from_int(2)
    } else {
        Fixed::ONE
    };
    paint.draw(&DrawCommand::Border {
        area: rect,
        transform,
        quad,
        color: accent,
        width: stroke,
        radius: Fixed::ZERO,
        opa: comp.opacity,
    });
}

/// Return the [`View`] for [`AssetHighlightView`].
pub fn highlight_view() -> View {
    asset_highlight_render::view()
}
