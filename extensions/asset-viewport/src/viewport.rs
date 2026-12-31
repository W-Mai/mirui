//! Declarative 5-layer [`AssetViewport`] widget, input handlers, `PreRender`
//! layer synchronization, and [`AssetViewportPlugin`].

use core::fmt;

use mirui::app::plugin::{Plugin, PluginContext};
use mirui::core::cache::Handle;
use mirui::ecs::time::MonoClock;
use mirui::ecs::{Component, Entity, World};
use mirui::input::event::PointerCursor;
use mirui::input::event::input::{
    Magnify, PointerButton, PointerCancel, PointerDown, PointerMove, PointerUp, Wheel,
};
use mirui::render::texture::Texture;
use mirui::surface::{CursorIcon, DisplayInfo};
use mirui::types::{Dimension, Fixed, Point, Rect};
use mirui::ui::dirty::Dirty;
use mirui::ui::layout::{AlignItems, JustifyContent, LayoutStyle, Position};
use mirui::ui::widgets::{Image, ImageSource};
use mirui::ui::{
    Children, ComputedRect, Hidden, HitTarget, HoverCursor, IgnoreHitTest, Parent, Style, View,
    Widget,
};

use crate::backdrop::{AssetBackdrop, AssetViewportPalette, CachedCheckerTile};
use crate::camera::SharedCanvasCamera;
use crate::layers::{
    AssetBackdropView, AssetHighlightView, AssetSpriteView, HIGHLIGHT_HALO_PAD, backdrop_view,
    highlight_view, sprite_view,
};
use crate::projection::{
    AssetPixelSample, DOUBLE_CLICK_MAX_DELTA, DOUBLE_CLICK_WINDOW_MS, HOVER_OUTLINE_MIN_SCALE,
    WheelBehavior, compute_loupe_origin, compute_sprite_bounds,
};

/// Texture source displayed by [`AssetViewport`].
#[derive(Clone, Default)]
pub enum AssetViewportSource {
    #[default]
    None,
    Texture(Handle<Texture<'static>>),
}

impl AssetViewportSource {
    #[inline]
    pub fn as_handle(&self) -> Option<&Handle<Texture<'static>>> {
        match self {
            Self::None => None,
            Self::Texture(h) => Some(h),
        }
    }

    #[inline]
    pub fn dimensions(&self) -> Option<(u16, u16)> {
        self.as_handle().map(|t| (t.width(), t.height()))
    }
}

impl PartialEq for AssetViewportSource {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::None, Self::None) => true,
            (Self::Texture(a), Self::Texture(b)) => a.ptr_eq(b),
            _ => false,
        }
    }
}

impl Eq for AssetViewportSource {}

impl fmt::Debug for AssetViewportSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => f.write_str("None"),
            Self::Texture(t) => f
                .debug_struct("Texture")
                .field("width", &t.width())
                .field("height", &t.height())
                .field("format", &t.format())
                .finish(),
        }
    }
}

impl From<Handle<Texture<'static>>> for AssetViewportSource {
    fn from(handle: Handle<Texture<'static>>) -> Self {
        Self::Texture(handle)
    }
}

impl From<Texture<'static>> for AssetViewportSource {
    fn from(tex: Texture<'static>) -> Self {
        Self::Texture(Handle::new(tex))
    }
}

impl From<Option<Handle<Texture<'static>>>> for AssetViewportSource {
    fn from(opt: Option<Handle<Texture<'static>>>) -> Self {
        match opt {
            Some(h) => Self::Texture(h),
            None => Self::None,
        }
    }
}

/// Declarative, `O(damage)` pixel-asset inspection viewport widget.
///
/// Internally composes five `Position::Absolute` + `IgnoreHitTest` child layers
/// (backdrop, sprite + pixel grid, hover outline, pulsing highlight reticle,
/// and 1:1 corner loupe) so pan, zoom, hover, and highlight animations dirty
/// only their minimal `PaintedCoverage` footprints with zero steady-state frame
/// allocations.
///
/// Multiple [`AssetViewport`] instances can share a single [`SharedCanvasCamera`]
/// for lockstep multi-view inspection (e.g. A / Diff / B comparison columns).
#[mirui::component]
#[derive(Clone, PartialEq, Eq)]
pub struct AssetViewport {
    #[property]
    pub source: AssetViewportSource,
    #[property]
    pub camera: SharedCanvasCamera,
    #[property]
    pub backdrop: AssetBackdrop,
    #[property]
    pub pixel_grid: bool,
    #[property]
    pub show_hover_outline: bool,
    #[property]
    pub show_loupe: bool,
    #[property]
    pub wheel_behavior: WheelBehavior,
    #[property]
    pub palette: AssetViewportPalette,
    #[property]
    pub frame_rev: u64,
}

impl Default for AssetViewport {
    fn default() -> Self {
        Self::new()
    }
}

impl AssetViewport {
    pub fn new() -> Self {
        Self {
            source: AssetViewportSource::None,
            camera: SharedCanvasCamera::new(),
            backdrop: AssetBackdrop::Checker,
            pixel_grid: true,
            show_hover_outline: true,
            show_loupe: true,
            wheel_behavior: WheelBehavior::Zoom,
            palette: AssetViewportPalette::default(),
            frame_rev: 0,
        }
    }

    pub fn with_source(mut self, source: impl Into<AssetViewportSource>) -> Self {
        self.source = source.into();
        self
    }

    pub fn with_camera(mut self, camera: SharedCanvasCamera) -> Self {
        self.camera = camera;
        self
    }

    pub fn with_backdrop(mut self, backdrop: AssetBackdrop) -> Self {
        self.backdrop = backdrop;
        self
    }

    pub const fn with_pixel_grid(mut self, enabled: bool) -> Self {
        self.pixel_grid = enabled;
        self
    }

    pub const fn with_hover_outline(mut self, enabled: bool) -> Self {
        self.show_hover_outline = enabled;
        self
    }

    pub const fn with_loupe(mut self, enabled: bool) -> Self {
        self.show_loupe = enabled;
        self
    }

    pub const fn with_wheel_behavior(mut self, behavior: WheelBehavior) -> Self {
        self.wheel_behavior = behavior;
        self
    }

    pub const fn with_palette(mut self, palette: AssetViewportPalette) -> Self {
        self.palette = palette;
        self
    }

    pub const fn with_frame_rev(mut self, rev: u64) -> Self {
        self.frame_rev = rev;
        self
    }
}

// ---------------------------------------------------------------------------
// Internal Layer Management, Pointer/Wheel/Magnify Input & PreRender Sync
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SyncedViewportKey {
    stage_rect: Rect,
    camera_rev: u64,
    backdrop: AssetBackdrop,
    pixel_grid: bool,
    show_hover_outline: bool,
    show_loupe: bool,
    palette: AssetViewportPalette,
    frame_rev: u64,
    tex_dims: Option<(u16, u16)>,
    highlight_opa: u8,
    local_hover: Option<AssetPixelSample>,
}

pub(crate) struct AssetViewportState {
    pub(crate) dragging: bool,
    drag_last: Point,
    last_click: Option<(u32, Point)>,
    local_hover: Option<AssetPixelSample>,
    last_synced: Option<SyncedViewportKey>,
    last_texture: Option<Handle<Texture<'static>>>,
}

impl Default for AssetViewportState {
    fn default() -> Self {
        Self {
            dragging: false,
            drag_last: Point::new(Fixed::ZERO, Fixed::ZERO),
            last_click: None,
            local_hover: None,
            last_synced: None,
            last_texture: None,
        }
    }
}

impl Component for AssetViewportState {}

#[derive(Clone, Copy)]
pub(crate) struct AssetViewportLayers {
    pub(crate) backdrop: Entity,
    pub(crate) sprite: Entity,
    pub(crate) hover: Entity,
    pub(crate) highlight: Entity,
    pub(crate) loupe: Entity,
    pub(crate) loupe_image: Entity,
}

impl Component for AssetViewportLayers {}

fn spawn_layer_child(world: &mut World, parent: Entity, style: Style) -> Entity {
    let child = world.spawn((
        Widget::default(),
        style,
        Parent(parent),
        IgnoreHitTest,
        Dirty,
    ));
    if let Some(children) = world.get_mut::<Children>(parent) {
        children.0.push(child);
    } else {
        world.insert(parent, Children(alloc::vec![child]));
    }
    child
}

fn ensure_viewport_layers(world: &mut World, entity: Entity) -> AssetViewportLayers {
    if let Some(&layers) = world.get::<AssetViewportLayers>(entity) {
        return layers;
    }
    if let Some(style) = world.get_mut::<Style>(entity) {
        style.clip_children = true;
    }
    world.insert(entity, HitTarget);
    if !world.has::<HoverCursor>(entity) {
        world.insert(entity, HoverCursor(CursorIcon::Grab));
    }
    if !world.has::<AssetViewportState>(entity) {
        world.insert(entity, AssetViewportState::default());
    }
    let (backdrop_kind, palette, tex) = match world.get::<AssetViewport>(entity) {
        Some(vp) => (vp.backdrop, vp.palette, vp.source.as_handle().cloned()),
        None => (
            AssetBackdrop::Checker,
            AssetViewportPalette::default(),
            None,
        ),
    };

    // 1. Static full-bleed backdrop layer.
    let backdrop = spawn_layer_child(
        world,
        entity,
        Style {
            layout: LayoutStyle {
                position: Position::Absolute,
                left: Dimension::Px(Fixed::ZERO),
                top: Dimension::Px(Fixed::ZERO),
                width: Dimension::FULL,
                height: Dimension::FULL,
                ..LayoutStyle::default()
            },
            ..Style::default()
        },
    );
    world.insert(
        backdrop,
        AssetBackdropView {
            backdrop: backdrop_kind,
            palette,
        },
    );

    // 2. Tightly-bounded Position::Absolute sprite artboard layer.
    let sprite = spawn_layer_child(world, entity, Style::absolute_at(Rect::ZERO));
    world.insert(
        sprite,
        AssetSpriteView {
            texture: tex.clone(),
            backdrop: backdrop_kind,
            pixel_grid: false,
            effective_scale: Fixed::ONE,
            frame_rev: 0,
            palette,
        },
    );

    // 3. Hover pixel outline box (hidden until hovering at >= 3×).
    let mut hover_style = Style::absolute_at(Rect::ZERO);
    hover_style.border_width = Fixed::ONE;
    hover_style.border_color = Some(palette.hover_outline);
    let hover = spawn_layer_child(world, entity, hover_style);
    world.insert(hover, Hidden);

    // 4. Pulsing highlight pixel reticle (hidden until HighlightPixel is active).
    let highlight = spawn_layer_child(world, entity, Style::absolute_at(Rect::ZERO));
    world.insert(
        highlight,
        AssetHighlightView {
            color: palette.highlight_outline,
            shadow_color: palette.shadow,
            opacity: 255,
        },
    );
    world.insert(highlight, Hidden);

    // 5. Optional 1:1 corner loupe container + native-size Image child.
    let mut loupe_style = Style::absolute_at(Rect::ZERO);
    loupe_style.bg_color = Some(palette.loupe_bg);
    loupe_style.border_radius = Fixed::from_int(7);
    loupe_style.border_width = Fixed::ONE;
    loupe_style.border_color = Some(palette.border);
    loupe_style.layout.align = AlignItems::Center;
    loupe_style.layout.justify = JustifyContent::Center;
    let loupe = spawn_layer_child(world, entity, loupe_style);
    let loupe_image = spawn_layer_child(world, loupe, Style::default());
    let img_src = tex.map_or_else(ImageSource::default, ImageSource::Handle);
    mirui::ui::view::insert_component(world, loupe_image, Image::new(img_src));
    world.insert(loupe, Hidden);

    let layers = AssetViewportLayers {
        backdrop,
        sprite,
        hover,
        highlight,
        loupe,
        loupe_image,
    };
    world.insert(entity, layers);
    layers
}

fn set_layer_visible(world: &mut World, entity: Entity, visible: bool) {
    let currently_visible = !world.has::<Hidden>(entity);
    if currently_visible == visible {
        return;
    }
    if visible {
        world.remove::<Hidden>(entity);
        world.mark_subtree_dirty(entity);
    } else {
        if let Some(cr) = world.get::<ComputedRect>(entity).copied() {
            world.invalidate_rect(cr.0);
        }
        world.insert(entity, Hidden);
        world.clear_subtree_dirty(entity);
    }
}

fn set_layer_rect(world: &mut World, entity: Entity, rect: Rect) {
    let next_left = Dimension::Px(rect.x);
    let next_top = Dimension::Px(rect.y);
    let next_w = Dimension::Px(rect.w);
    let next_h = Dimension::Px(rect.h);
    let changed = world.get::<Style>(entity).is_some_and(|s| {
        s.layout.left != next_left
            || s.layout.top != next_top
            || s.layout.width != next_w
            || s.layout.height != next_h
    });
    if !changed {
        return;
    }
    if let Some(style) = world.get_mut::<Style>(entity) {
        style.layout.position = Position::Absolute;
        style.layout.left = next_left;
        style.layout.top = next_top;
        style.layout.width = next_w;
        style.layout.height = next_h;
    }
    world.insert(entity, Dirty);
}

fn resolve_viewport_rect(world: &World, entity: Entity) -> Rect {
    if let Some(cr) = world.get::<ComputedRect>(entity)
        && cr.0.w > Fixed::ZERO
        && cr.0.h > Fixed::ZERO
    {
        return cr.0;
    }
    if let Some(style) = world.get::<Style>(entity)
        && let (Dimension::Px(w), Dimension::Px(h)) = (style.layout.width, style.layout.height)
        && w > Fixed::ZERO
        && h > Fixed::ZERO
    {
        return Rect::new(Fixed::ZERO, Fixed::ZERO, w, h);
    }
    if let Some(display) = world.resource::<DisplayInfo>() {
        let (lw, lh) = display.viewport().logical_size();
        return Rect::new(0, 0, i32::from(lw), i32::from(lh));
    }
    Rect::ZERO
}

fn sync_one_viewport(world: &mut World, entity: Entity, now_ms: u32) {
    let Some(vp) = world.get::<AssetViewport>(entity).cloned() else {
        return;
    };
    let layers = ensure_viewport_layers(world, entity);
    let stage_rect = resolve_viewport_rect(world, entity);
    if stage_rect.w <= Fixed::ZERO || stage_rect.h <= Fixed::ZERO {
        return;
    }

    // Clear stale local hover when pointer leaves the viewport bounds or surface.
    let pointer_left = world
        .get::<AssetViewportState>(entity)
        .is_some_and(|s| s.local_hover.is_some() && !s.dragging)
        && world.resource::<PointerCursor>().is_some_and(|cursor| {
            !cursor.present
                || cursor.x < stage_rect.x
                || cursor.x >= stage_rect.x + stage_rect.w
                || cursor.y < stage_rect.y
                || cursor.y >= stage_rect.y + stage_rect.h
        });
    if pointer_left {
        if let Some(st) = world.get_mut::<AssetViewportState>(entity) {
            st.local_hover = None;
        }
        vp.camera.set_hovered_pixel(None);
    }

    let cam_snap = vp.camera.snapshot();
    let tex_dims = vp.source.dimensions();
    let highlight_opa = cam_snap.highlight.map_or(0, |h| h.pulse_opacity(now_ms));
    let local_hover = world
        .get::<AssetViewportState>(entity)
        .and_then(|s| s.local_hover);
    let tex_changed = {
        let prev_tex = world
            .get::<AssetViewportState>(entity)
            .and_then(|s| s.last_texture.as_ref());
        match (prev_tex, vp.source.as_handle()) {
            (None, None) => false,
            (Some(a), Some(b)) => !a.ptr_eq(b),
            _ => true,
        }
    };

    let key = SyncedViewportKey {
        stage_rect,
        camera_rev: cam_snap.revision,
        backdrop: vp.backdrop,
        pixel_grid: vp.pixel_grid,
        show_hover_outline: vp.show_hover_outline,
        show_loupe: vp.show_loupe,
        palette: vp.palette,
        frame_rev: vp.frame_rev,
        tex_dims,
        highlight_opa,
        local_hover,
    };

    if !tex_changed
        && world
            .get::<AssetViewportState>(entity)
            .is_some_and(|s| s.last_synced == Some(key))
    {
        return;
    }

    // 1. Backdrop layer.
    let backdrop_changed = world
        .get::<AssetBackdropView>(layers.backdrop)
        .is_some_and(|b| b.backdrop != vp.backdrop || b.palette != vp.palette);
    if backdrop_changed {
        if let Some(b) = world.get_mut::<AssetBackdropView>(layers.backdrop) {
            b.backdrop = vp.backdrop;
            b.palette = vp.palette;
        }
        world.invalidate_visual(layers.backdrop);
    }

    // 2. Projection + sprite layer.
    let proj = tex_dims.map(|(w, h)| {
        vp.camera.projection(
            stage_rect,
            Fixed::from_int(i32::from(w.max(1))),
            Fixed::from_int(i32::from(h.max(1))),
        )
    });

    if let Some(proj) = proj {
        let dst_local = proj.asset_rect_local();
        let sprite_rect = compute_sprite_bounds(dst_local);
        set_layer_visible(world, layers.sprite, true);
        set_layer_rect(world, layers.sprite, sprite_rect);

        let sprite_visual_changed = world
            .get::<AssetSpriteView>(layers.sprite)
            .is_some_and(|s| {
                let same_tex = match (&s.texture, vp.source.as_handle()) {
                    (None, None) => true,
                    (Some(a), Some(b)) => a.ptr_eq(b),
                    _ => false,
                };
                !same_tex
                    || s.backdrop != vp.backdrop
                    || s.pixel_grid != vp.pixel_grid
                    || s.effective_scale != proj.scale
                    || s.frame_rev != vp.frame_rev
                    || s.palette != vp.palette
            });
        if sprite_visual_changed {
            if let Some(s) = world.get_mut::<AssetSpriteView>(layers.sprite) {
                s.texture = vp.source.as_handle().cloned();
                s.backdrop = vp.backdrop;
                s.pixel_grid = vp.pixel_grid;
                s.effective_scale = proj.scale;
                s.frame_rev = vp.frame_rev;
                s.palette = vp.palette;
            }
            world.invalidate_visual(layers.sprite);
        }

        // 3. Hover pixel outline layer (only active at >= 3×).
        let active_hover = local_hover.or(cam_snap.hovered_pixel);
        if vp.show_hover_outline
            && proj.scale >= HOVER_OUTLINE_MIN_SCALE
            && let Some(sample) = active_hover
            && let Some((w, h)) = tex_dims
            && sample.x < w
            && sample.y < h
        {
            let hover_rect = proj.pixel_rect_local(sample.x, sample.y);
            set_layer_visible(world, layers.hover, true);
            set_layer_rect(world, layers.hover, hover_rect);
            let color_changed = world
                .get::<Style>(layers.hover)
                .is_some_and(|s| s.border_color != Some(vp.palette.hover_outline));
            if color_changed {
                if let Some(s) = world.get_mut::<Style>(layers.hover) {
                    s.border_color = Some(vp.palette.hover_outline);
                }
                world.invalidate_visual(layers.hover);
            }
        } else {
            set_layer_visible(world, layers.hover, false);
        }

        // 4. Pulsing HighlightPixel reticle layer.
        if let Some(hl) = cam_snap.highlight
            && let Some((w, h)) = tex_dims
            && hl.x < w
            && hl.y < h
        {
            let cell = proj.pixel_rect_local(hl.x, hl.y);
            let pad = Fixed::from_int(HIGHLIGHT_HALO_PAD);
            let hl_rect = Rect::new(
                cell.x - pad,
                cell.y - pad,
                cell.w + pad * Fixed::from_int(2),
                cell.h + pad * Fixed::from_int(2),
            );
            let hl_color = hl.color.unwrap_or(vp.palette.highlight_outline);
            set_layer_visible(world, layers.highlight, true);
            set_layer_rect(world, layers.highlight, hl_rect);
            let hl_changed = world
                .get::<AssetHighlightView>(layers.highlight)
                .is_some_and(|h| {
                    h.color != hl_color
                        || h.shadow_color != vp.palette.shadow
                        || h.opacity != highlight_opa
                });
            if hl_changed {
                if let Some(h) = world.get_mut::<AssetHighlightView>(layers.highlight) {
                    h.color = hl_color;
                    h.shadow_color = vp.palette.shadow;
                    h.opacity = highlight_opa;
                }
                world.invalidate_visual(layers.highlight);
            }
        } else {
            set_layer_visible(world, layers.highlight, false);
        }

        // 5. Optional 1:1 corner loupe layer (<= 96×96 assets when zoomed >= 3×).
        if vp.show_loupe
            && let Some((src_w, src_h)) = tex_dims
            && let Some(origin) =
                compute_loupe_origin(stage_rect, src_w, src_h, proj.scale, Fixed::ZERO)
        {
            let box_w = Fixed::from_int(i32::from(src_w).max(24) + 16);
            let box_h = Fixed::from_int(i32::from(src_h).max(24) + 16);
            set_layer_visible(world, layers.loupe, true);
            set_layer_rect(
                world,
                layers.loupe,
                Rect::new(origin.x, origin.y, box_w, box_h),
            );
            let loupe_chrome_changed = world.get::<Style>(layers.loupe).is_some_and(|s| {
                s.bg_color != Some(vp.palette.loupe_bg) || s.border_color != Some(vp.palette.border)
            });
            if loupe_chrome_changed {
                if let Some(s) = world.get_mut::<Style>(layers.loupe) {
                    s.bg_color = Some(vp.palette.loupe_bg);
                    s.border_color = Some(vp.palette.border);
                }
                world.invalidate_visual(layers.loupe);
            }
            if let Some(img_style) = world.get_mut::<Style>(layers.loupe_image) {
                let iw = Dimension::Px(Fixed::from_int(i32::from(src_w)));
                let ih = Dimension::Px(Fixed::from_int(i32::from(src_h)));
                if img_style.layout.width != iw || img_style.layout.height != ih {
                    img_style.layout.width = iw;
                    img_style.layout.height = ih;
                    world.insert(layers.loupe_image, Dirty);
                }
            }
            if let Some(tex) = vp.source.as_handle() {
                let next_src = ImageSource::Handle(tex.clone());
                let prev_rev = world
                    .get::<AssetViewportState>(entity)
                    .and_then(|s| s.last_synced.map(|k| k.frame_rev));
                let src_changed = world
                    .get::<Image>(layers.loupe_image)
                    .is_some_and(|img| img.src != next_src);
                if src_changed {
                    if let Some(img) = world.get_mut::<Image>(layers.loupe_image) {
                        img.src = next_src;
                    }
                    world.invalidate_visual(layers.loupe_image);
                } else if prev_rev != Some(vp.frame_rev) {
                    world.invalidate_visual(layers.loupe_image);
                }
            }
        } else {
            set_layer_visible(world, layers.loupe, false);
        }
    } else {
        set_layer_visible(world, layers.sprite, false);
        set_layer_visible(world, layers.hover, false);
        set_layer_visible(world, layers.highlight, false);
        set_layer_visible(world, layers.loupe, false);
    }

    if let Some(state) = world.get_mut::<AssetViewportState>(entity) {
        state.last_synced = Some(key);
        if tex_changed {
            state.last_texture = vp.source.as_handle().cloned();
        }
    }
}

struct SyncAllViewports {
    now_ms: u32,
}

impl mirui::ecs::DeferredOperation for SyncAllViewports {
    fn apply(self, world: &mut World) -> Result<(), mirui::ecs::CommandCommitError> {
        world.for_each_stable::<AssetViewport>(|world, entity| {
            sync_one_viewport(world, entity, self.now_ms);
        });
        Ok(())
    }
}

#[mirui::system(order = PreRender, expect = [AssetViewport])]
fn asset_viewport_sync_system(clock: res!(optional MonoClock), commands: commands!()) {
    let now_ms = clock.as_deref().map_or(0, MonoClock::now_ms);
    commands.enqueue(SyncAllViewports { now_ms });
}

fn sample_viewport_local(
    vp: &AssetViewport,
    viewport_rect: Rect,
    local: Point,
) -> Option<AssetPixelSample> {
    let tex = vp.source.as_handle()?;
    let proj = vp.camera.projection(
        viewport_rect,
        Fixed::from_int(i32::from(tex.width().max(1))),
        Fixed::from_int(i32::from(tex.height().max(1))),
    );
    proj.sample_at_local(tex, local)
}

#[mirui::event]
fn viewport_attach(
    entity: entity!(),
    viewports: query!(AssetViewport, optional AssetViewportState),
    commands: commands!(),
) {
    if let Some((_, None)) = viewports.get(entity) {
        commands.insert(entity, HitTarget);
        commands.insert(entity, HoverCursor(CursorIcon::Grab));
        commands.insert(entity, AssetViewportState::default());
    }
}

#[mirui::event]
fn viewport_pointer_down(
    node: entity!(),
    ev: event!(PointerDown),
    viewports: query!(AssetViewport, ComputedRect, mut AssetViewportState),
    clock: res!(optional MonoClock),
    commands: commands!(),
) -> bool {
    if ev.button != PointerButton::Primary {
        return false;
    }
    let Some((vp, cr, mut state)) = viewports.get(node) else {
        return false;
    };
    let rect = cr.0;
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return false;
    }
    let local = Point::new(ev.local_x, ev.local_y);
    let now_ms = clock.as_deref().map_or(0, MonoClock::now_ms);
    if let Some((prev_ms, prev_pt)) = state.last_click
        && now_ms.wrapping_sub(prev_ms) <= DOUBLE_CLICK_WINDOW_MS
        && (local.x - prev_pt.x).abs() <= DOUBLE_CLICK_MAX_DELTA
        && (local.y - prev_pt.y).abs() <= DOUBLE_CLICK_MAX_DELTA
    {
        state.last_click = None;
        state.dragging = false;
        commands.insert(node, HoverCursor(CursorIcon::Grab));
        vp.camera.reset();
        let sample = sample_viewport_local(vp, rect, local);
        state.local_hover = sample;
        vp.camera.set_hovered_pixel(sample);
        return true;
    }
    state.last_click = Some((now_ms, local));
    state.dragging = true;
    state.drag_last = local;
    commands.insert(node, HoverCursor(CursorIcon::Grabbing));
    true
}

#[mirui::event]
fn viewport_pointer_move(
    node: entity!(),
    ev: event!(PointerMove),
    viewports: query!(AssetViewport, ComputedRect, mut AssetViewportState),
) -> bool {
    let Some((vp, cr, mut state)) = viewports.get(node) else {
        return false;
    };
    let rect = cr.0;
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return false;
    }
    let local = Point::new(ev.local_x, ev.local_y);
    if state.dragging {
        let dx = local.x - state.drag_last.x;
        let dy = local.y - state.drag_last.y;
        state.drag_last = local;
        if let Some((w, h)) = vp.source.dimensions() {
            vp.camera.pan_by(
                rect,
                Fixed::from_int(i32::from(w.max(1))),
                Fixed::from_int(i32::from(h.max(1))),
                dx,
                dy,
            );
        }
    }
    let sample = sample_viewport_local(vp, rect, local);
    state.local_hover = sample;
    vp.camera.set_hovered_pixel(sample);
    state.dragging
}

#[mirui::event]
fn viewport_pointer_up(
    node: entity!(),
    ev: event!(PointerUp),
    viewports: query!(mut AssetViewportState),
    commands: commands!(),
) -> bool {
    if ev.button != PointerButton::Primary {
        return false;
    }
    let Some(mut state) = viewports.get(node) else {
        return false;
    };
    let was = state.dragging;
    state.dragging = false;
    if was {
        commands.insert(node, HoverCursor(CursorIcon::Grab));
    }
    was
}

#[mirui::event]
fn viewport_pointer_cancel(
    node: entity!(),
    _ev: event!(PointerCancel),
    viewports: query!(mut AssetViewportState),
    commands: commands!(),
) -> bool {
    let Some(mut state) = viewports.get(node) else {
        return false;
    };
    let was = state.dragging;
    state.dragging = false;
    if was {
        commands.insert(node, HoverCursor(CursorIcon::Grab));
    }
    was
}

#[mirui::event]
fn viewport_wheel(
    node: entity!(),
    ev: event!(Wheel),
    viewports: query!(AssetViewport, ComputedRect, mut AssetViewportState),
) -> bool {
    let Some((vp, cr, mut state)) = viewports.get(node) else {
        return false;
    };
    let rect = cr.0;
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return false;
    }
    let Some((w, h)) = vp.source.dimensions() else {
        return false;
    };
    let cw = Fixed::from_int(i32::from(w.max(1)));
    let ch = Fixed::from_int(i32::from(h.max(1)));
    let local = Point::new(ev.local_x, ev.local_y);
    let handled = match vp.wheel_behavior {
        WheelBehavior::Zoom => vp.camera.wheel_zoom_at(rect, cw, ch, local, ev.dy),
        WheelBehavior::Pan => {
            if ev.dx == Fixed::ZERO && ev.dy == Fixed::ZERO {
                false
            } else {
                vp.camera.pan_by(rect, cw, ch, -ev.dx, ev.dy);
                true
            }
        }
    };
    if handled {
        let sample = sample_viewport_local(vp, rect, local);
        state.local_hover = sample;
        vp.camera.set_hovered_pixel(sample);
    }
    handled
}

#[mirui::event]
fn viewport_magnify(
    node: entity!(),
    ev: event!(Magnify),
    viewports: query!(AssetViewport, ComputedRect, mut AssetViewportState),
) -> bool {
    let Some((vp, cr, mut state)) = viewports.get(node) else {
        return false;
    };
    let rect = cr.0;
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return false;
    }
    let Some((w, h)) = vp.source.dimensions() else {
        return false;
    };
    let local = Point::new(ev.local_x, ev.local_y);
    let handled = vp.camera.magnify_at(
        rect,
        Fixed::from_int(i32::from(w.max(1))),
        Fixed::from_int(i32::from(h.max(1))),
        local,
        ev.delta,
    );
    if handled {
        let sample = sample_viewport_local(vp, rect, local);
        state.local_hover = sample;
        vp.camera.set_hovered_pixel(sample);
    }
    handled
}

#[mirui::view(
    component = AssetViewport,
    name = "AssetViewport",
    invalidation = Visual,
    priority = 30,
    systems = [asset_viewport_sync_system::system()],
    attach = viewport_attach::callback(),
    input = (
        viewport_pointer_down::callback(),
        viewport_pointer_move::callback(),
        viewport_pointer_up::callback(),
        viewport_pointer_cancel::callback(),
        viewport_wheel::callback(),
        viewport_magnify::callback(),
    )
)]
fn asset_viewport_render() {}

/// Return the [`View`] for [`AssetViewport`], paired with its `PreRender` layer sync system.
pub fn view() -> View {
    asset_viewport_render::view()
}

/// Plugin installing [`CachedCheckerTile`], [`AssetViewport`], and its three
/// composable child layer views (`AssetBackdropView`, `AssetSpriteView`, `AssetHighlightView`).
pub struct AssetViewportPlugin;

impl Plugin for AssetViewportPlugin {
    fn build(&mut self, app: &mut PluginContext<'_>) {
        if app.world.resource::<CachedCheckerTile>().is_none() {
            app.add_resource(CachedCheckerTile::new());
        }
        app.with_widget(backdrop_view())
            .with_widget(sprite_view())
            .with_widget(highlight_view())
            .with_widget(view());
    }
}
