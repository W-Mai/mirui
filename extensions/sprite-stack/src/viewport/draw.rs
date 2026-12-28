use super::{Camera, FrameSize};
use crate::{
    Geometry, Pose, SampledStyle, StackStage, StackVisual,
    raster::{
        Frame, FrameCamera, FrameOverlay, FramePass, SceneCanvas, SceneLayers, Workspace,
        draw_layers,
    },
};
mod objects;
pub(crate) mod projection;
use mirui::types::{Fixed, Fixed64};
use mirui::{
    ecs::{Entity, World},
    render::RenderError,
};
use objects::{ObjectSource, ObjectWork, Projected};
pub use projection::{ProjectedPoint, ViewProjection, WorldRay};

const BAND_CANDIDATES: [usize; 5] = [128, 64, 32, 16, 8];

fn allocate_workspace(w: usize, h: usize) -> Result<Workspace, RenderError> {
    for band in BAND_CANDIDATES {
        let rows = band.min(h).max(1);
        if let Ok(ws) = Workspace::new(w, rows) {
            return Ok(ws);
        }
        if rows <= 8 {
            break;
        }
    }
    Workspace::new(w, 1)
}

#[inline]
fn fill_rgb565_bytes(bytes: &mut [u8], c565: u16) {
    let le = c565.to_le_bytes();
    #[cfg(target_endian = "little")]
    {
        let pair = (u32::from(c565) << 16) | u32::from(c565);
        // SAFETY: reinterpreting aligned `[u8]` interior as `[u32]` for bulk 32-bit
        // writes is valid because `u32` has no invalid bit patterns and little-endian
        // matches `c565.to_le_bytes()`.
        let (head, mid, tail) = unsafe { bytes.align_to_mut::<u32>() };
        if !mid.is_empty() && head.len().is_multiple_of(2) && tail.len().is_multiple_of(2) {
            mid.fill(pair);
            for px in head.as_chunks_mut::<2>().0 {
                *px = le;
            }
            for px in tail.as_chunks_mut::<2>().0 {
                *px = le;
            }
            return;
        }
    }
    for px in bytes.as_chunks_mut::<2>().0 {
        *px = le;
    }
}

#[inline]
fn fill_rgba_bytes(bytes: &mut [u8], bg_rgba: u32) {
    if bg_rgba == 0 {
        bytes.fill(0);
        return;
    }
    let le = bg_rgba.to_le_bytes();
    #[cfg(target_endian = "little")]
    {
        // SAFETY: reinterpreting aligned `[u8]` interior as `[u32]` for bulk 32-bit
        // writes is valid because `u32` has no invalid bit patterns and little-endian
        // matches `bg_rgba.to_le_bytes()`.
        let (head, mid, tail) = unsafe { bytes.align_to_mut::<u32>() };
        if head.is_empty() && tail.is_empty() {
            mid.fill(bg_rgba);
            return;
        }
    }
    for px in bytes.as_chunks_mut::<4>().0 {
        *px = le;
    }
}

#[derive(Default)]
pub(super) struct DefaultRenderer {
    workspace: Option<([usize; 2], Workspace)>,
    objects: ViewObjects,
}

#[derive(Default)]
pub(super) struct ViewObjects(ObjectWork<Entity>);

#[derive(Clone, Copy)]
pub(super) struct DrawSource<'a> {
    pub(super) stage: &'a StackStage,
    pub(super) world: &'a World,
}

struct StageObjects<'a> {
    entities: &'a [Entity],
    world: &'a World,
    terrain: Option<Entity>,
}

pub(super) struct PreparedStageObjects<'a, 'scene>(Projected<'a, Entity, StageObjects<'scene>>);

#[derive(Clone, Copy)]
pub(super) struct StageFrame {
    pub(super) camera: FrameCamera,
    pub(super) size: [usize; 2],
    pub(super) bounded: bool,
    pub(super) terrain: Option<Entity>,
    pub(super) mask_pixels: usize,
}

impl PreparedStageObjects<'_, '_> {
    pub(super) fn draw(&self, tile: &mut SceneCanvas<'_, '_>) -> Result<(), RenderError> {
        self.0.draw(tile)
    }

    pub(super) fn can_use_wbuf(&self, size: [usize; 2]) -> bool {
        self.0.can_use_wbuf(size)
    }

    pub(super) fn draw_wbuf_rgb565(
        &self,
        tile: &mut SceneCanvas<'_, '_>,
    ) -> Result<(), RenderError> {
        self.0.draw_wbuf_rgb565(tile)
    }

    pub(super) fn draw_with_wbuf(
        &self,
        tile: &mut SceneCanvas<'_, '_>,
        allow_wbuf: bool,
    ) -> Result<(), RenderError> {
        self.0.draw_with_wbuf(tile, allow_wbuf)
    }

    pub(super) fn draw_styled(&self, tile: &mut SceneCanvas<'_, '_>) -> Result<(), RenderError> {
        self.0.draw_styled(tile)
    }
}

impl ViewObjects {
    pub(super) fn storage_bytes(&self) -> usize {
        self.0.storage_bytes()
    }

    pub(super) fn with_stage<R>(
        &mut self,
        stage: &StackStage,
        world: &World,
        camera: ViewProjection,
        frame: Option<StageFrame>,
        use_objects: impl FnOnce(&PreparedStageObjects<'_, '_>) -> Result<R, RenderError>,
    ) -> Result<R, RenderError> {
        stage.with_entities(|entities| {
            let source = StageObjects {
                entities,
                world,
                terrain: frame.and_then(|frame| frame.terrain),
            };
            let objects = self.0.prepare(&source, camera, frame)?;
            use_objects(&PreparedStageObjects(objects))
        })
    }
}

impl ObjectSource<Entity> for StageObjects<'_> {
    fn visit(&self, mut read: impl FnMut(Entity, &Geometry, Pose, Option<&SampledStyle>)) {
        for &entity in self.entities {
            if Some(entity) == self.terrain {
                continue;
            }
            if let Some(visual) = self.world.get::<StackVisual>(entity)
                && visual.is_visible()
                && let Some(geometry) = visual.drawable_geometry()
            {
                read(entity, geometry, visual.pose(), visual.sampled_style_ref());
            }
        }
    }

    fn with_geometry<R>(
        &self,
        id: Entity,
        read: impl FnOnce(&Geometry, crate::visual::Material, Option<&SampledStyle>) -> R,
    ) -> Option<R> {
        self.world.get::<StackVisual>(id).map(|visual| {
            read(
                visual.geometry(),
                visual.material(),
                visual.sampled_style_ref(),
            )
        })
    }
}

impl DefaultRenderer {
    pub(super) fn frame_camera(
        camera: Camera,
        size: FrameSize,
    ) -> Result<FrameCamera, RenderError> {
        let projection = ViewProjection::camera_plane(camera, size.pixels().map(usize::from))?;
        let radians =
            |degrees: Fixed| (Fixed64::from(degrees) * Fixed64::from(Fixed::PI) / 180).to_fixed();
        Ok(FrameCamera {
            projection,
            position: camera.center,
            yaw_rad: radians(camera.yaw_deg),
            pitch_rad: radians(camera.pitch_deg),
            roll_rad: radians(camera.roll_deg),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_into(
        &mut self,
        source: DrawSource<'_>,
        camera: Camera,
        frame_camera: Option<FrameCamera>,
        overlay: Option<&dyn FrameOverlay>,
        bg_rgba: u32,
        prefer_rgb565: bool,
        size: [usize; 2],
        frame_slot: &mut Option<Frame>,
    ) -> Result<(), RenderError> {
        let [w, h] = size;
        let projection = match frame_camera {
            Some(frame) => ViewProjection::from_plane(camera, frame.projection),
            None => ViewProjection::from_camera(camera, [w, h])?,
        };
        if self
            .workspace
            .as_ref()
            .is_none_or(|(ws_size, _)| *ws_size != [w, h])
        {
            self.workspace = None;
            self.workspace = Some(([w, h], allocate_workspace(w, h)?));
        }
        let (_, work) = self.workspace.as_mut().expect("viewport storage");
        let allow_wbuf = overlay.is_none();
        self.objects
            .with_stage(source.stage, source.world, projection, None, |objects| {
                let use_rgb565 =
                    prefer_rgb565 && allow_wbuf && bg_rgba != 0 && objects.can_use_wbuf([w, h]);
                let desired_fmt = if use_rgb565 {
                    mirui::render::texture::ColorFormat::RGB565
                } else {
                    mirui::render::texture::ColorFormat::RGBA8888
                };
                let need_alloc = frame_slot.as_ref().is_none_or(|f| {
                    [f.width, f.height] != [w, h] || f.texture.format() != desired_fmt
                });
                if need_alloc {
                    *frame_slot = None;
                    *frame_slot = Some(Frame::with_format(w, h, desired_fmt)?);
                }
                let frame = frame_slot.as_mut().expect("viewport frame");
                frame.texture.alpha_mode = if bg_rgba != 0 {
                    mirui::render::texture::AlphaMode::Opaque
                } else {
                    mirui::render::texture::AlphaMode::Blend
                };
                if use_rgb565 {
                    let c565 = crate::raster::quads::rgba_le_to_rgb565(bg_rgba);
                    work.render_rows_rgb565(frame, |tile| {
                        tile.clear_depth();
                        fill_rgb565_bytes(tile.color.bytes, c565);
                        objects.draw_wbuf_rgb565(tile)
                    })
                } else {
                    render_rows(
                        work,
                        frame,
                        overlay,
                        &StageLayers {
                            objects,
                            bg_rgba,
                            allow_wbuf,
                        },
                    )
                }
            })
    }
}

struct StageLayers<'a, 'b, 'scene> {
    objects: &'a PreparedStageObjects<'b, 'scene>,
    bg_rgba: u32,
    allow_wbuf: bool,
}

fn render_rows(
    work: &mut Workspace,
    frame: &mut Frame,
    overlay: Option<&dyn FrameOverlay>,
    layers: &impl SceneLayers,
) -> Result<(), RenderError> {
    work.render_rows_with_overlay(frame, overlay, |tile| {
        draw_layers(layers, tile, FramePass::Color)
    })
}

impl SceneLayers for StageLayers<'_, '_, '_> {
    fn background(&self, tile: &mut SceneCanvas<'_, '_>) {
        fill_rgba_bytes(tile.color.bytes, self.bg_rgba);
    }

    fn objects(&self, tile: &mut SceneCanvas<'_, '_>) -> Result<(), RenderError> {
        self.objects.draw_with_wbuf(tile, self.allow_wbuf)
    }
}
