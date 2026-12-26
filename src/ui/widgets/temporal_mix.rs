//! Temporal IIR mix of `source`. Each successful output is `α * prev_output + (1 - α) * source_curr`, where α = `mix / 255`. A source color change decays across successive outputs.
//!
//! `mix=0` shows only the current source; `mix=255` freezes the initial output.
//!
//! The widget retains its own previous successful output. Its history stays fixed throughout one drawing batch, including multiple dirty regions.

use crate::ecs::{Entity, World};
use crate::render::PlaneLayout;
use crate::render::command::{CompositeMode, DrawCommand};
use crate::render::texture::{AlphaMode, ColorFormat, TexturePixels, TexturePixelsMut};
use crate::types::{Fixed, Point, Rect};
use crate::ui::offscreen::WidgetTexture;
use crate::ui::outputs::Outputs;
use crate::ui::view::{PaintMeasurement, SourceGeometry, View};

#[crate::component]
#[mirui::native(component)]
#[retain_previous(WidgetTexture)]
#[derive(Clone, Copy)]
pub struct TemporalMix {
    #[depends_on(WidgetTexture)]
    pub source: Entity,
    pub mix: u8,
}

#[mirui::native]
impl TemporalMix {
    pub fn new(source: Entity) -> Self {
        Self { source, mix: 128 }
    }

    pub fn with_mix(mut self, mix: u8) -> Self {
        self.mix = mix;
        self
    }
}

#[crate::view(component = TemporalMix, name = "TemporalMix", priority = 60)]
fn temporal_mix_render(
    temporal: component!(),
    entity: entity!(),
    outputs: res!(Outputs<WidgetTexture>),
    paint: paint!(),
) {
    let Some(current) = outputs.get(temporal.source) else {
        return;
    };
    let curr = current.texture();
    if curr.format != ColorFormat::RGBA8888 {
        return;
    }
    let Ok(layout) = PlaneLayout::packed(curr.width, curr.height, curr.format) else {
        return;
    };
    let previous = outputs.previous(entity);
    let previous = previous
        .as_ref()
        .map(|output| output.texture())
        .filter(|previous| {
            temporal.mix != 0
                && previous.width() == curr.width()
                && previous.height() == curr.height()
                && previous.format() == curr.format()
        });
    let rect = paint.padding_rect();
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return;
    }
    paint.with_workspace(layout, |texture, paint| {
        texture.alpha_mode = AlphaMode::Blend;
        texture.transient = true;
        let Some(source) = paint.read_pixels(curr) else {
            return;
        };
        let previous = match previous {
            Some(texture) => {
                let Some(pixels) = paint.read_pixels(texture) else {
                    return;
                };
                Some(pixels)
            }
            None => None,
        };
        let unfinished = match texture.pixels_mut() {
            Ok(mut pixels) => mix_into(&mut pixels, &source, previous.as_ref(), temporal.mix),
            Err(error) => {
                paint.fail(error);
                return;
            }
        };
        paint.draw(&DrawCommand::Blit {
            pos: Point::new(rect.x, rect.y),
            size: Point::new(rect.w, rect.h),
            transform: paint.transform(),
            quad: paint.quad_for(rect),
            texture,
            src_rect: None,
            opa: 255,
            radius: Fixed::ZERO,
            composite: CompositeMode::SourceOver,
        });
        if unfinished {
            paint.request_frame_on_change();
        }
    });
}

fn temporal_measurement(
    world: &World,
    entity: Entity,
    rect: Rect,
    _output_scale: Fixed,
    source_geometry: &dyn Fn(Entity) -> Option<SourceGeometry>,
) -> Option<PaintMeasurement> {
    let temporal = world.get::<TemporalMix>(entity)?;
    let source = source_geometry(temporal.source)?.plane;
    (source.format() == ColorFormat::RGBA8888).then_some(PaintMeasurement {
        coverage: crate::ui::dirty::PaintCoverage::solid(rect),
        workspace: Some(source),
    })
}

fn mix_byte(target: u8, old: u8, mix: u8) -> u8 {
    if mix == 255 {
        return old;
    }
    let mut value =
        ((u16::from(255 - mix) * u16::from(target) + u16::from(mix) * u16::from(old)) / 255) as u8;
    if value == old && old != target {
        value = if target > old { old + 1 } else { old - 1 };
    }
    value
}

fn mix_into(
    dst: &mut TexturePixelsMut<'_>,
    source: &TexturePixels<'_>,
    previous: Option<&TexturePixels<'_>>,
    mix: u8,
) -> bool {
    let row_bytes = usize::from(source.width()) * 4;
    let dst_stride = dst.stride();
    let dst = dst.bytes_mut();
    if source.direct_format().is_none()
        || previous.is_some_and(|pixels| pixels.direct_format().is_none())
    {
        let mut unfinished = false;
        for y in 0..usize::from(source.height()) {
            let row = &mut dst[y * dst_stride..][..row_bytes];
            let target = source.sampled_rgba_row(y).flatten();
            if let Some(previous) = previous.filter(|_| mix != 0) {
                for ((out, t), p) in row
                    .iter_mut()
                    .zip(target)
                    .zip(previous.sampled_rgba_row(y).flatten())
                {
                    *out = mix_byte(t, p, mix);
                    unfinished |= mix != 255 && *out != t;
                }
            } else {
                for (out, t) in row.iter_mut().zip(target) {
                    *out = t;
                }
            }
        }
        return unfinished;
    }
    let source_buf = source.bytes();
    let mut unfinished = false;
    for y in 0..usize::from(source.height()) {
        let target = &source_buf[y * source.stride()..][..row_bytes];
        let row = &mut dst[y * dst_stride..][..row_bytes];
        match previous {
            Some(previous) if mix != 0 => {
                let old = &previous.bytes()[y * previous.stride()..][..row_bytes];
                if mix == 255 {
                    row.copy_from_slice(old);
                    continue;
                }
                for ((out, &target), &old) in row.iter_mut().zip(target).zip(old) {
                    let value = mix_byte(target, old, mix);
                    unfinished |= value != target;
                    *out = value;
                }
            }
            _ => row.copy_from_slice(target),
        }
    }
    unfinished
}

pub(crate) use temporal_mix_render::declaration as view_declaration;
pub fn view() -> View {
    temporal_mix_render::view().with_measurement(temporal_measurement)
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/temporal_mix.rs"]
mod tests;
