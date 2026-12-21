use crate::ecs::{Entity, World};
use crate::render::PlaneLayout;
use crate::render::command::{CompositeMode, DrawCommand};
use crate::render::sw::blur::{gaussian_alpha_for_radius, iir_blur_alpha_inplace};
use crate::render::texture::{AlphaMode, ColorFormat, TexturePixelsMut};
use crate::types::{Color, Fixed, Fixed64, Point, Rect};
use crate::ui::offscreen::{WidgetTexture, WidgetTextureRead};
use crate::ui::outputs::Outputs;
use crate::ui::theme::{ColorToken, ThemedColor};
use crate::ui::view::{PaintCtx, PaintMeasurement, SourceGeometry, View};

#[crate::component]
#[mirui::native(component)]
#[derive(Clone, Copy)]
pub struct DropShadow {
    #[depends_on(WidgetTexture)]
    pub source: Entity,
    pub blur_radius: Fixed,
    pub offset: (Fixed, Fixed),
    pub color: ThemedColor,
    pub opacity: u8,
}

#[mirui::native]
impl DropShadow {
    pub fn new(source: Entity) -> Self {
        Self {
            source,
            blur_radius: Fixed::from_int(4),
            offset: (Fixed::from_int(2), Fixed::from_int(2)),
            color: ThemedColor::Token(ColorToken::Shadow),
            opacity: 180,
        }
    }

    pub fn with_blur_radius(mut self, r: impl Into<Fixed>) -> Self {
        self.blur_radius = r.into();
        self
    }

    pub fn with_offset(mut self, x: impl Into<Fixed>, y: impl Into<Fixed>) -> Self {
        self.offset = (x.into(), y.into());
        self
    }

    pub fn with_color(mut self, c: impl Into<ThemedColor>) -> Self {
        self.color = c.into();
        self
    }

    pub fn with_opacity(mut self, o: u8) -> Self {
        self.opacity = o;
        self
    }
}

#[crate::view(component = DropShadow, name = "DropShadow", priority = 60)]
fn drop_shadow_render(
    shadow: component!(),
    outputs: res!(Outputs<WidgetTexture>),
    theme: res!(crate::ui::Theme),
    paint: paint!(),
) {
    let Some(source) = outputs.get(shadow.source) else {
        return;
    };
    render_drop_effect(
        &source,
        shadow.blur_radius,
        shadow.offset,
        shadow.color.resolve(&theme),
        shadow.opacity,
        CompositeMode::SourceOver,
        paint,
    );
}

pub(crate) use drop_glow_render::declaration as glow_view_declaration;
pub(crate) use drop_shadow_render::declaration as view_declaration;
pub fn view() -> View {
    drop_shadow_render::view().with_measurement(shadow_measurement)
}

fn shadow_measurement(
    world: &World,
    entity: Entity,
    _rect: Rect,
    _output_scale: Fixed,
    source_geometry: &dyn Fn(Entity) -> Option<SourceGeometry>,
) -> Option<PaintMeasurement> {
    let shadow = world.get::<DropShadow>(entity)?;
    let (plane, bounds) = effect_geometry(
        source_geometry(shadow.source)?,
        shadow.blur_radius,
        shadow.offset,
    )?;
    Some(PaintMeasurement {
        coverage: crate::ui::dirty::PaintCoverage::solid(bounds),
        workspace: Some(plane.layout),
    })
}

struct EffectPlane {
    layout: PlaneLayout,
    padding: (u16, u16),
    bounds: Rect,
    alpha: (Fixed, Fixed),
}

fn checked_fixed(value: Fixed64) -> Option<Fixed> {
    (value >= Fixed64::from_fixed(Fixed::MIN) && value <= Fixed64::from_fixed(Fixed::MAX))
        .then(|| value.to_fixed())
}

fn ceil_positive(value: Fixed64) -> i64 {
    let floor = value.to_int();
    floor + i64::from(value > Fixed64::from_int(floor))
}

fn effect_plane(
    source: PlaneLayout,
    bounds: Rect,
    blur_radius: Fixed,
    offset: (Fixed, Fixed),
) -> Option<EffectPlane> {
    if source.format() != ColorFormat::RGBA8888 || blur_radius <= Fixed::ZERO {
        return None;
    }
    let radius = Fixed64::from_fixed(blur_radius);
    checked_fixed(Fixed64::from_fixed(offset.0).abs())?;
    checked_fixed(Fixed64::from_fixed(offset.1).abs())?;
    // 3-pass Gaussian blur (`sigma = radius / 2`) decays below 1/255 within
    // `2 * radius` (4*sigma), avoiding hard rectangular cutoff edges while
    // keeping workspace padding independent of translation offset.
    let padding = Fixed64::from_int(ceil_positive(radius).checked_mul(2)?);
    let axis = |pixels: u16, logical: Fixed| -> Option<(u16, Fixed, Fixed, Fixed)> {
        if pixels == 0 || logical <= Fixed::ZERO {
            return None;
        }
        let logical = Fixed64::from_fixed(logical);
        let pixels_fixed = Fixed64::from_int(i64::from(pixels));
        let scaled_padding = padding.mul_wide(pixels_fixed);
        let limit = Fixed64::from_int(i64::from((u16::MAX - pixels) / 2));
        // Bound the quotient before dividing, including subpixel logical sizes.
        if scaled_padding > limit.mul_wide(logical) {
            return None;
        }
        let floor = scaled_padding.div_wide(logical).to_int();
        let pad = u16::try_from(
            floor + i64::from(Fixed64::from_int(floor).mul_wide(logical) < scaled_padding),
        )
        .ok()?;
        let logical_pad = logical
            .mul_wide(Fixed64::from_int(i64::from(pad)))
            .div_wide(pixels_fixed);
        Some((
            pad,
            checked_fixed(logical_pad)?,
            checked_fixed(logical + logical_pad + logical_pad)?,
            gaussian_alpha_for_radius(checked_fixed(
                radius.mul_wide(pixels_fixed).div_wide(logical),
            )?),
        ))
    };
    let (pad_x, inset_x, width, alpha_x) = axis(source.width(), bounds.w)?;
    let (pad_y, inset_y, height, alpha_y) = axis(source.height(), bounds.h)?;
    Some(EffectPlane {
        layout: PlaneLayout::packed(
            source.width().checked_add(pad_x.checked_mul(2)?)?,
            source.height().checked_add(pad_y.checked_mul(2)?)?,
            ColorFormat::RGBA8888,
        )
        .ok()?,
        padding: (pad_x, pad_y),
        bounds: Rect::new(-inset_x, -inset_y, width, height),
        alpha: (alpha_x, alpha_y),
    })
}

fn effect_geometry(
    source: SourceGeometry,
    blur_radius: Fixed,
    offset: (Fixed, Fixed),
) -> Option<(EffectPlane, Rect)> {
    let plane = effect_plane(source.plane, source.local_bounds, blur_radius, offset)?;
    let origin = |layout: Fixed, local: Fixed, offset: Fixed, inset: Fixed| {
        checked_fixed(
            Fixed64::from_fixed(layout)
                + Fixed64::from_fixed(local)
                + Fixed64::from_fixed(offset)
                + Fixed64::from_fixed(inset),
        )
    };
    let x = origin(
        source.layout_rect.x,
        source.local_bounds.x,
        offset.0,
        plane.bounds.x,
    )?;
    let y = origin(
        source.layout_rect.y,
        source.local_bounds.y,
        offset.1,
        plane.bounds.y,
    )?;
    checked_fixed(Fixed64::from_fixed(x) + Fixed64::from_fixed(plane.bounds.w))?;
    checked_fixed(Fixed64::from_fixed(y) + Fixed64::from_fixed(plane.bounds.h))?;
    let bounds = Rect::new(x, y, plane.bounds.w, plane.bounds.h);
    Some((plane, bounds))
}

const DROP_BLUR_PASSES: u8 = 3;

fn blur_effect(pixels: &mut TexturePixelsMut<'_>, alpha: (Fixed, Fixed)) {
    iir_blur_alpha_inplace(pixels, alpha.0, alpha.1, DROP_BLUR_PASSES);
}

fn render_drop_effect(
    output: &WidgetTextureRead<'_>,
    blur_radius: Fixed,
    offset: (Fixed, Fixed),
    color: Color,
    opacity: u8,
    composite: CompositeMode,
    paint: &mut PaintCtx<'_>,
) {
    let src = output.texture();
    let Ok(source_layout) = PlaneLayout::packed(src.width, src.height, src.format) else {
        return;
    };
    let source = SourceGeometry {
        plane: source_layout,
        layout_rect: output.layout_rect(),
        local_bounds: output.local_bounds(),
    };
    let Some((plane, bounds)) = effect_geometry(source, blur_radius, offset) else {
        return;
    };
    let rect = paint.map_layout_rect(bounds);
    paint.with_workspace(plane.layout, |work, paint| {
        work.alpha_mode = AlphaMode::Blend;
        work.transient = true;
        let Some(source) = paint.read_pixels(src) else {
            return;
        };
        let mut pixels = match work.pixels_mut() {
            Ok(pixels) => pixels,
            Err(error) => {
                paint.fail(error);
                return;
            }
        };
        let width = pixels.width();
        let height = pixels.height();
        let dst_stride = pixels.stride();
        let src_stride = source.stride();
        let buf = pixels.bytes_mut();
        buf.fill(0);
        for y in 0..usize::from(source.height()) {
            let si = y * src_stride;
            let di =
                (y + usize::from(plane.padding.1)) * dst_stride + usize::from(plane.padding.0) * 4;
            let copy_len = usize::from(source.width()) * 4;
            let row = &mut buf[di..di + copy_len];
            if source.direct_format() == Some(ColorFormat::RGBA8888) {
                row.copy_from_slice(&source.bytes()[si..si + copy_len]);
            } else {
                for (pixel, color) in row.chunks_exact_mut(4).zip(source.sampled_rgba_row(y)) {
                    pixel.copy_from_slice(&color);
                }
            }
        }
        blur_effect(&mut pixels, plane.alpha);
        let buf = pixels.bytes_mut();
        for y in 0..usize::from(height) {
            for x in 0..usize::from(width) {
                let i = y * dst_stride + x * 4;
                let a = buf[i + 3] as u32;
                let tinted_a = (a * opacity as u32 / 255).min(255) as u8;
                buf[i] = color.r;
                buf[i + 1] = color.g;
                buf[i + 2] = color.b;
                buf[i + 3] = tinted_a;
            }
        }
        paint.draw(&DrawCommand::Blit {
            pos: Point::new(rect.x, rect.y),
            size: Point::new(rect.w, rect.h),
            transform: paint.transform(),
            quad: None,
            texture: work,
            src_rect: None,
            opa: 255,
            radius: Fixed::ZERO,
            composite,
        });
    });
}

#[crate::component]
#[mirui::native(component)]
#[derive(Clone, Copy)]
pub struct DropGlow {
    #[depends_on(WidgetTexture)]
    pub source: Entity,
    pub blur_radius: Fixed,
    pub color: ThemedColor,
    pub opacity: u8,
}

#[mirui::native]
impl DropGlow {
    pub fn new(source: Entity) -> Self {
        Self {
            source,
            blur_radius: Fixed::from_int(8),
            color: ThemedColor::Token(ColorToken::Primary),
            opacity: 180,
        }
    }

    pub fn with_blur_radius(mut self, r: impl Into<Fixed>) -> Self {
        self.blur_radius = r.into();
        self
    }

    pub fn with_color(mut self, c: impl Into<ThemedColor>) -> Self {
        self.color = c.into();
        self
    }

    pub fn with_opacity(mut self, o: u8) -> Self {
        self.opacity = o;
        self
    }
}

#[crate::view(component = DropGlow, name = "DropGlow", priority = 60)]
fn drop_glow_render(
    glow: component!(),
    outputs: res!(Outputs<WidgetTexture>),
    theme: res!(crate::ui::Theme),
    paint: paint!(),
) {
    let Some(source) = outputs.get(glow.source) else {
        return;
    };
    render_drop_effect(
        &source,
        glow.blur_radius,
        (Fixed::ZERO, Fixed::ZERO),
        glow.color.resolve(&theme),
        glow.opacity,
        CompositeMode::Screen,
        paint,
    );
}

pub fn glow_view() -> View {
    drop_glow_render::view().with_measurement(glow_measurement)
}

fn glow_measurement(
    world: &World,
    entity: Entity,
    _rect: Rect,
    _output_scale: Fixed,
    source_geometry: &dyn Fn(Entity) -> Option<SourceGeometry>,
) -> Option<PaintMeasurement> {
    let glow = world.get::<DropGlow>(entity)?;
    let (plane, bounds) = effect_geometry(
        source_geometry(glow.source)?,
        glow.blur_radius,
        (Fixed::ZERO, Fixed::ZERO),
    )?;
    Some(PaintMeasurement {
        coverage: crate::ui::dirty::PaintCoverage::solid(bounds),
        workspace: Some(plane.layout),
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/drop_shadow.rs"]
mod tests;
