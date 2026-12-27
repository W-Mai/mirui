//! Compact indeterminate activity spinner driven by [`MonoClock`](crate::ecs::MonoClock).
//!
//! Renders a smooth rotating arc in GUI (`DrawCommand::Arc`) and crisp Braille frames
//! (`⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏`) in TUI via stack-buffered `DrawCommand::GlyphRun`, with automatic
//! `line_height + pixel_aspect` default intrinsic sizing.

use crate::ecs::{Entity, World};
use crate::render::command::DrawCommand;
use crate::render::font::FontManager;
use crate::render::text_style::GlyphStyle;
use crate::text::{FlowPoint, PositionedGlyph};
use crate::types::{Fixed, Point};
use crate::ui::theme::{ColorToken, Theme, ThemedColor};
use crate::ui::{Parent, Style};

/// Default Braille spinner frames for TUI backends.
pub const BRAILLE_FRAMES: &[char] = &['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

/// ASCII-only fallback spinner frames for restricted terminals.
pub const ASCII_FRAMES: &[char] = &['|', '/', '-', '\\'];

/// Indeterminate progress spinner widget.
///
/// Automatically sizes to `1×1` cell in TUI (`line_height <= 1`) and `lh × lh`
/// in GUI, advancing cleanly on `MonoClock` ticks with zero steady-state allocations.
#[mirui::native(opaque(fields, owned), component)]
#[crate::component]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spinner {
    /// When `false`, pauses ticking and avoids visual invalidations.
    #[property]
    pub active: bool,
    /// Full revolution / frame cycle duration in milliseconds (default 800ms).
    #[property]
    pub period_ms: u32,
    #[property]
    pub color: ThemedColor,
    #[property]
    pub track_color: ThemedColor,
    /// Stroke width for GUI arc (`0` = auto from `line_height`).
    #[property]
    pub thickness: Fixed,
    /// Character frame sequence used in TUI cell mode.
    #[native(skip)]
    pub frames: &'static [char],
}

#[mirui::native]
impl Default for Spinner {
    fn default() -> Self {
        Self::new()
    }
}

impl Spinner {
    pub const fn new() -> Self {
        Self {
            active: true,
            period_ms: 800,
            color: ThemedColor::Token(ColorToken::Primary),
            track_color: ThemedColor::Token(ColorToken::Outline),
            thickness: Fixed::ZERO,
            frames: BRAILLE_FRAMES,
        }
    }

    pub const fn with_active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub const fn with_period_ms(mut self, period_ms: u32) -> Self {
        self.period_ms = period_ms;
        self
    }

    pub const fn with_frames(mut self, frames: &'static [char]) -> Self {
        self.frames = frames;
        self
    }

    pub fn with_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.color = color.into();
        self
    }

    pub fn with_track_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.track_color = color.into();
        self
    }

    pub fn with_thickness(mut self, thickness: impl Into<Fixed>) -> Self {
        self.thickness = thickness.into().max(Fixed::ZERO);
        self
    }

    pub fn build() -> SpinnerBuilder {
        SpinnerBuilder {
            spinner: Spinner::new(),
            style: (),
            properties: (),
            bindings: (),
        }
    }

    /// Compute normalized progress in `[0, 360)` degrees for `now_ms`.
    #[inline]
    pub fn angle_deg(&self, now_ms: u32) -> Fixed {
        let period = self.period_ms.max(1);
        let phase = now_ms % period;
        let deg = (u64::from(phase) * 360) / u64::from(period);
        Fixed::from_int(deg as i32)
    }

    /// Compute current TUI frame character for `now_ms`.
    #[inline]
    pub fn frame_char(&self, now_ms: u32) -> char {
        let frames = if self.frames.is_empty() {
            BRAILLE_FRAMES
        } else {
            self.frames
        };
        let period = self.period_ms.max(1);
        let phase = now_ms % period;
        let idx = ((u64::from(phase) * frames.len() as u64) / u64::from(period)) as usize;
        frames[idx % frames.len()]
    }
}

pub struct SpinnerBuilder<P = (), B = (), S = ()> {
    spinner: Spinner,
    style: S,
    properties: P,
    bindings: B,
}

impl<P, B, S> SpinnerBuilder<P, B, S> {
    pub fn active(mut self, active: bool) -> Self {
        self.spinner.active = active;
        self
    }

    pub fn period_ms(mut self, period_ms: u32) -> Self {
        self.spinner.period_ms = period_ms;
        self
    }

    pub fn frames(mut self, frames: &'static [char]) -> Self {
        self.spinner.frames = frames;
        self
    }

    pub fn color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.spinner.color = color.into();
        self
    }

    pub fn track_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.spinner.track_color = color.into();
        self
    }

    pub fn thickness(mut self, thickness: impl Into<Fixed>) -> Self {
        self.spinner.thickness = thickness.into().max(Fixed::ZERO);
        self
    }
}

crate::ui::recipe::widget_builder_bindings!(SpinnerBuilder, Spinner, data(spinner));

impl<
    P: crate::__macro_support::PropertyBindings,
    B: crate::__macro_support::EntityEventBindings,
    S: crate::__macro_support::PropertyBindings,
> crate::ui::recipe::WidgetRecipe for SpinnerBuilder<P, B, S>
{
    type Properties = (S, P);
    type Events = B;

    fn insert(self, world: &mut World, entity: Entity) -> ((S, P), B) {
        crate::ui::view::insert_component(world, entity, self.spinner);
        ((self.style, self.properties), self.bindings)
    }
}

/// Shared spinner clock phase resource updated by `spinner_tick`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SpinnerClock {
    pub now_ms: u32,
}

#[crate::system(order = PreRender, expect = Spinner)]
pub(crate) fn spinner_tick(
    clock: res!(optional crate::ecs::MonoClock),
    prev_clock: res!(optional SpinnerClock),
    fonts: res!(optional FontManager),
    spinners: query!(Entity, Spinner),
    parents: query!(Parent),
    styles: query!(Style),
    commands: commands!(),
) {
    let now_ms = clock.as_deref().map_or(0, crate::ecs::MonoClock::now_ms);
    let prev_ms = prev_clock.as_ref().map_or(now_ms, |c| c.now_ms);
    if prev_clock.is_none() || prev_ms != now_ms {
        commands.insert_resource(SpinnerClock { now_ms });
    }
    if prev_ms == now_ms {
        return;
    }
    let parent_of = |e| parents.get(e).map(|p| p.0);
    let style_of = |e| styles.get(e);
    for (entity, spinner) in spinners {
        if !spinner.active {
            continue;
        }
        let lh = super::cell_helpers::resolve_inherited_event_line_height(
            entity,
            &parent_of,
            &style_of,
            fonts.as_deref(),
        );
        let needs_redraw = if lh <= Fixed::ONE {
            spinner.frame_char(now_ms) != spinner.frame_char(prev_ms)
        } else {
            spinner.angle_deg(now_ms) != spinner.angle_deg(prev_ms)
        };
        if needs_redraw {
            commands.apply(entity, (), |world, entity, ()| {
                if crate::ui::layers::AppLayers::is_mounted_or_unmanaged(world, entity)
                    && !crate::ui::branch::is_hidden_in_tree(world, entity)
                {
                    world.invalidate_visual(entity);
                }
                Ok(())
            });
        }
    }
}

#[crate::view(
    component = Spinner,
    name = "Spinner",
    invalidation = Visual,
    priority = 65,
    systems = [spinner_tick::system()]
)]
fn spinner_render(
    node: entity!(),
    spinners: query!(Spinner),
    clock: res!(optional crate::ecs::MonoClock),
    fonts: res!(optional FontManager),
    theme: res!(Theme),
    paint: paint!(),
) {
    let Some(spinner) = spinners.get(node) else {
        return;
    };
    let rect = paint.padding_rect();
    let Some(clip) = paint.clip().intersect(&rect) else {
        return;
    };
    let now_ms = clock.as_deref().map_or(0, crate::ecs::MonoClock::now_ms);
    let color = spinner.color.resolve_in(&theme, paint.state());
    let track_color = spinner.track_color.resolve_in(&theme, paint.state());

    super::cell_helpers::with_paint_font(fonts.as_deref(), paint, |paint, font, lh| {
        if lh <= Fixed::ONE {
            if let Some(font) = font {
                let ch = if spinner.active {
                    spinner.frame_char(now_ms)
                } else {
                    '·'
                };
                if let Some(glyph_id) = font.map_char(ch) {
                    let glyphs = [PositionedGlyph::new(glyph_id, FlowPoint { x: 0, y: 0 })];
                    paint.draw_clipped(
                        &DrawCommand::GlyphRun {
                            pos: Point::new(rect.x.round(), rect.y.round()),
                            transform: paint.transform(),
                            glyphs: &glyphs,
                            font,
                            color,
                            style: GlyphStyle::PLAIN,
                            opa: 255,
                        },
                        clip,
                    );
                    return;
                }
            }
        }

        // GUI rotating arc indicator.
        let two = Fixed::from_int(2);
        let min_side = rect.w.min(rect.h);
        let thickness = if spinner.thickness > Fixed::ZERO {
            spinner.thickness
        } else {
            let basis = min_side.min(lh);
            (basis / Fixed::from_int(7))
                .max(Fixed::from_f32(1.5))
                .min(Fixed::from_int(3))
        };
        let radius = ((min_side - thickness) / two).max(Fixed::ONE);
        let center = Point::new(rect.x + rect.w / two, rect.y + rect.h / two);

        // Subtle full background ring.
        paint.draw_clipped(
            &DrawCommand::Arc {
                center,
                transform: paint.transform(),
                radius,
                start_angle: Fixed::ZERO,
                end_angle: Fixed::from_int(360),
                color: track_color,
                width: thickness,
                opa: 70,
            },
            clip,
        );

        if spinner.active {
            let start = spinner.angle_deg(now_ms);
            let sweep = Fixed::from_int(260);
            paint.draw_clipped(
                &DrawCommand::Arc {
                    center,
                    transform: paint.transform(),
                    radius,
                    start_angle: start,
                    end_angle: start + sweep,
                    color,
                    width: thickness,
                    opa: 255,
                },
                clip,
            );
        }
    });
}

fn apply_leaf_intrinsic(
    world: &World,
    entity: Entity,
    style: &crate::ui::Style,
    _layout: &crate::ui::layout::LayoutStyle,
    node: &mut crate::ui::layout::SnapshotNode,
) {
    if !world.has::<Spinner>(entity) {
        return;
    }
    let lh = crate::ui::render_system::resolve_inherited_line_height(world, entity, style);
    let aspect = crate::ui::render_system::display_pixel_aspect(world);
    let ih = lh.round().max(Fixed::ONE);
    let iw = if lh <= Fixed::ONE {
        Fixed::ONE
    } else {
        (ih / aspect).round().max(Fixed::ONE)
    };
    let bw2 = style.border_inset() * Fixed::from_int(2);
    node.set_intrinsic_size(iw + bw2, ih + bw2);
}

pub(crate) use spinner_render::declaration as view_declaration;
pub fn view() -> crate::ui::View {
    spinner_render::view().with_leaf_intrinsic(apply_leaf_intrinsic, true)
}
