use super::*;
use crate::render::texture::TexturePixelsMut;
use crate::render::{
    BackendTarget, DrawCommand, DrawRequest, PlaneLayout, RenderRoute, Renderer, TargetAlpha,
    TargetDescriptor, TargetPlan, TargetUpdate,
};
use crate::surface::framebuf::FramebufSurface;
use crate::test_support::source_cells::{Cell, Rc};
use crate::test_support::tracked_allocations;
use crate::types::{Color, Fixed, Transform, Viewport};
use alloc::boxed::Box;
use core::any::Any;

#[path = "native_tests/consumers.rs"]
mod consumers;

#[cfg(all(feature = "perf", feature = "std"))]
#[test]
fn cpu_consumer_preference_does_not_claim_that_native_storage_was_unavailable() {
    use crate::core::perf::{Capture, DecisionOutcome, RecordData};
    let _serial = crate::core::perf::tests::SERIAL.lock().unwrap();
    let outputs = Outputs::<WidgetTexture>::with_budget(4096);
    let key = super::tests::key(1, 1);
    let mut working = outputs.take_texture_plan().unwrap();
    let mut capture = Capture::new(8192).unwrap();
    assert!(
        outputs
            .reserve_render_texture(
                key,
                None,
                &mut working.target_workspace,
                0,
                false,
                AdmissionTrace {
                    cpu_consumer: true,
                    ..AdmissionTrace::default()
                }
            )
            .unwrap()
    );
    let mut preferred = false;
    let mut unoffered = false;
    capture.drain_events(|_, records| {
        for record in records {
            if let RecordData::Decision { data, .. } = record.data {
                preferred |= data.outcome == DecisionOutcome::CpuConsumerPreferred;
                unoffered |= data.outcome == DecisionOutcome::NotOffered;
            }
        }
    });
    assert!(preferred);
    assert!(!unoffered);
    outputs.put_texture_plan(working);
}

#[cfg(all(feature = "perf", feature = "std"))]
#[test]
fn native_rejection_distinguishes_protected_capacity_from_total_budget_exhaustion() {
    use crate::core::perf::{Capture, DecisionOutcome, RecordData};
    let _serial = crate::core::perf::tests::SERIAL.lock().unwrap();
    for (budget, expected) in [
        (native_bytes(), DecisionOutcome::WorkingSetProtected),
        (native_bytes() - 1, DecisionOutcome::Budget),
    ] {
        let outputs = Outputs::<WidgetTexture>::with_budget(budget);
        let floor = outputs.reserve_texture_budget(64).unwrap();
        let key = super::tests::key(1, 1);
        let mut working = outputs.take_texture_plan().unwrap();
        let mut renderer = Fixture::default();
        let quoted = outputs
            .plan_render_texture(key, &renderer)
            .unwrap()
            .unwrap();
        let mut capture = Capture::new(8192).unwrap();
        assert!(
            outputs
                .reserve_render_texture(
                    key,
                    Some((&mut renderer, quoted)),
                    &mut working.target_workspace,
                    0,
                    false,
                    AdmissionTrace {
                        protected: floor.bytes(),
                        ..AdmissionTrace::default()
                    }
                )
                .unwrap()
        );
        let mut found = false;
        capture.drain_events(|_, records| {
            found |= records.iter().any(|record| matches!(record.data, RecordData::Decision { data, .. } if data.storage == crate::core::perf::DecisionStorage::Native && data.outcome == expected));
        });
        assert!(found);
        assert_eq!(renderer.device.creates.get(), 0);
        drop(floor);
        outputs.put_texture_plan(working);
    }
}

impl Outputs<WidgetTexture> {
    fn reserve_test_render_texture(
        &self,
        key: BufferKey,
        renderer: &mut dyn Renderer,
        workspace: &mut PaintWorkspace,
        paint_bytes: usize,
        binding_required: bool,
    ) -> Result<bool, RenderError> {
        let native = self.plan_render_texture(key, renderer)?;
        self.reserve_render_texture(
            key,
            native.map(|plan| (renderer, plan)),
            workspace,
            paint_bytes,
            binding_required,
            #[cfg(feature = "perf")]
            AdmissionTrace::default(),
        )
    }
}

#[test]
fn quoted_admission_keeps_the_selected_plan_and_validates_its_geometry() {
    let outputs = Outputs::<WidgetTexture>::with_budget(4096);
    let key = super::tests::key(1, 1);
    let mut working = outputs.take_texture_plan().unwrap();
    let mut renderer = Fixture::default();
    let mut quoted = outputs
        .plan_render_texture(key, &renderer)
        .unwrap()
        .unwrap();
    quoted.descriptor.layout = PlaneLayout::packed(2, 2, ColorFormat::RGBA8888).unwrap();
    assert_eq!(
        outputs.reserve_render_texture(
            key,
            Some((&mut renderer, quoted)),
            &mut working.target_workspace,
            0,
            false,
            #[cfg(feature = "perf")]
            AdmissionTrace::default(),
        ),
        Err(RenderError::InvalidTexture)
    );
    assert_eq!(renderer.device.creates.get(), 0);
    // Explicit CPU admission must not replace the caller's choice with another native offer.
    assert!(
        outputs
            .reserve_render_texture(
                key,
                None,
                &mut working.target_workspace,
                0,
                false,
                #[cfg(feature = "perf")]
                AdmissionTrace::default()
            )
            .unwrap()
    );
    assert!(
        !outputs.storage().textures[&key.entity].planes[0]
            .as_ref()
            .unwrap()
            .texture
            .is_native()
    );
    assert_eq!(renderer.device.creates.get(), 0);
    outputs.put_texture_plan(working);
}

#[cfg(all(feature = "perf", feature = "std"))]
#[test]
fn decision_evidence_preserves_native_admission_reuse_and_errors() {
    use crate::core::perf::{Capture, DecisionOutcome, DecisionStorage, RecordData};
    let _serial = crate::core::perf::tests::SERIAL.lock().unwrap();
    for (budget, expected, selected) in [
        (
            native_bytes() + 31,
            DecisionOutcome::Budget,
            DecisionStorage::Cpu,
        ),
        (
            native_bytes() + 32,
            DecisionOutcome::Allocated,
            DecisionStorage::Native,
        ),
    ] {
        let outputs = Outputs::<WidgetTexture>::with_budget(budget);
        let key = super::tests::key(1, 1);
        let mut plan = outputs.take_texture_plan().unwrap();
        let mut renderer = Fixture {
            workspace_bytes: 32,
            ..Fixture::default()
        };
        let mut capture = Capture::new(8192).unwrap();
        assert!(
            outputs
                .reserve_test_render_texture(
                    key,
                    &mut renderer,
                    &mut plan.target_workspace,
                    0,
                    false
                )
                .unwrap()
        );
        let mut records = alloc::vec::Vec::new();
        capture.drain_events(|_, batch| {
            records.extend(batch.iter().filter_map(|record| {
                if let RecordData::Decision { data, .. } = record.data {
                    Some(data)
                } else {
                    None
                }
            }))
        });
        assert!(
            records
                .iter()
                .any(|data| data.outcome == expected && data.storage == DecisionStorage::Native)
        );
        assert!(
            records
                .iter()
                .any(|data| data.outcome == DecisionOutcome::Allocated && data.storage == selected)
        );
        assert!(records.iter().all(|data| data.resource
            == (u64::from(key.entity.id) << 32) | u64::from(key.entity.generation)
            && data.resource_known
            && data.width == key.w
            && data.height == key.h
            && data.slot == 0));
        assert_eq!(
            tracked_allocations(|| {
                assert!(
                    outputs
                        .reserve_test_render_texture(
                            key,
                            &mut renderer,
                            &mut plan.target_workspace,
                            0,
                            false
                        )
                        .unwrap()
                );
            }),
            0
        );
        records.clear();
        capture.drain_events(|_, batch| {
            records.extend(batch.iter().filter_map(|record| {
                if let RecordData::Decision { data, .. } = record.data {
                    Some(data)
                } else {
                    None
                }
            }))
        });
        assert!(
            records
                .iter()
                .any(|data| data.outcome == DecisionOutcome::Reused && data.storage == selected)
        );
        if selected == DecisionStorage::Native {
            renderer.device.access_failure.set(true);
            assert_eq!(
                outputs.reserve_test_render_texture(
                    key,
                    &mut renderer,
                    &mut plan.target_workspace,
                    0,
                    false
                ),
                Err(RenderError::InvalidScope)
            );
            records.clear();
            capture.drain_events(|_, batch| {
                records.extend(batch.iter().filter_map(|record| {
                    if let RecordData::Decision { data, .. } = record.data {
                        Some(data)
                    } else {
                        None
                    }
                }))
            });
            assert!(
                records
                    .iter()
                    .any(|data| data.outcome == DecisionOutcome::BackendError)
            );
            assert!(
                !records
                    .iter()
                    .any(|data| data.storage == DecisionStorage::Cpu)
            );
        }
        capture.drain_events(|info, _| {
            if info.track != 0 {
                assert_eq!(info.status.dropped, 0);
            }
        });
        outputs.put_texture_plan(plan);
    }
}

#[cfg(all(feature = "perf", feature = "std"))]
#[test]
fn decision_evidence_distinguishes_arithmetic_and_workspace_rejection() {
    use crate::core::perf::{Capture, DecisionOutcome, DecisionStorage, RecordData};
    let _serial = crate::core::perf::tests::SERIAL.lock().unwrap();
    for (take_plan, workspace_bytes, expected) in [
        (true, usize::MAX, DecisionOutcome::ArithmeticOverflow),
        (false, 32, DecisionOutcome::WorkspaceUnavailable),
    ] {
        let outputs = Outputs::<WidgetTexture>::with_budget(4096);
        let mut held = take_plan.then(|| outputs.take_texture_plan().unwrap());
        let mut workspace = PaintWorkspace::default();
        let mut renderer = Fixture {
            workspace_bytes,
            ..Fixture::default()
        };
        let mut capture = Capture::new(8192).unwrap();
        assert!(
            outputs
                .reserve_test_render_texture(
                    super::tests::key(1, 1),
                    &mut renderer,
                    &mut workspace,
                    0,
                    false
                )
                .unwrap()
        );
        let mut found = false;
        capture.drain_events(|_, records| {
            for record in records {
                if let RecordData::Decision { data, .. } = record.data
                    && data.outcome == expected
                    && data.storage == DecisionStorage::Native
                {
                    found = true;
                    if expected == DecisionOutcome::ArithmeticOverflow {
                        assert!(!data.requested_known);
                    }
                }
            }
        });
        assert!(found);
        assert_eq!(renderer.device.creates.get(), 0);
        assert!(
            !outputs.storage().textures[&super::tests::key(1, 1).entity].planes[0]
                .as_ref()
                .unwrap()
                .texture
                .is_native()
        );
        if let Some(plan) = held.take() {
            outputs.put_texture_plan(plan);
        }
    }
}

fn native_bytes() -> usize {
    let layout = PlaneLayout::packed(4, 4, ColorFormat::RGBA8888).unwrap();
    128 + Texture::native_cpu_bytes(layout).unwrap()
}

#[derive(Default)]
struct Device {
    lost: Cell<bool>,
    access_failure: Cell<bool>,
    read_failure: Cell<bool>,
    reads: Cell<usize>,
    creates: Cell<usize>,
    samples: Cell<usize>,
    allocation_extra: Cell<usize>,
    #[cfg(feature = "sync")]
    retention_failure: Cell<bool>,
}

struct Contents {
    color: Cell<Color>,
    completed: Cell<bool>,
    #[cfg(feature = "sync")]
    storage: std::sync::OnceLock<crate::render::target::TargetStorage>,
}

impl Default for Contents {
    fn default() -> Self {
        Self {
            color: Cell::new(Color::rgba(0, 0, 0, 0)),
            completed: Cell::new(false),
            #[cfg(feature = "sync")]
            storage: Default::default(),
        }
    }
}

struct Target {
    device: Rc<Device>,
    contents: Rc<Contents>,
    descriptor: TargetDescriptor,
}

impl BackendTarget for Target {
    #[cfg(feature = "sync")]
    fn retain_storage(
        &mut self,
        storage: crate::render::target::TargetStorage,
    ) -> Result<(), RenderError> {
        if self.device.retention_failure.get() {
            return Err(RenderError::InvalidScope);
        }
        self.contents
            .storage
            .set(storage)
            .map_err(|_| RenderError::InvalidScope)
    }
    fn descriptor(&self) -> TargetDescriptor {
        self.descriptor
    }
    fn allocated_bytes(&self) -> usize {
        self.descriptor.layout.required_bytes() + self.device.allocation_extra.get()
    }
    fn validate(&self) -> Result<(), RenderError> {
        if self.device.access_failure.get() {
            Err(RenderError::InvalidScope)
        } else if self.device.lost.get() {
            Err(RenderError::BackendFailure)
        } else {
            Ok(())
        }
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn read_pixels_into(
        &self,
        region: crate::render::texture::Region,
        pixels: &mut TexturePixelsMut<'_>,
    ) -> Result<(), RenderError> {
        self.descriptor().readback_region(region, pixels)?;
        self.validate()?;
        if !self.contents.completed.get() {
            return Err(RenderError::InvalidTexture);
        }
        self.device.reads.set(self.device.reads.get() + 1);
        for y in 0..i32::from(pixels.height()) {
            for x in 0..i32::from(pixels.width()) {
                pixels.set_pixel(x, y, &self.contents.color.get());
            }
        }
        if self.device.read_failure.get() {
            return Err(RenderError::BackendFailure);
        }
        Ok(())
    }
}

#[derive(Default)]
struct Fixture {
    device: Rc<Device>,
    active: Option<Rc<Contents>>,
    workspace_bytes: usize,
    bindings: usize,
    reject_storage: bool,
    only_width: Option<u16>,
    unsupported_queries: Cell<usize>,
}

#[cfg(feature = "sync")]
#[test]
fn rejected_storage_retention_releases_creation_charges_before_any_binding() {
    let mut renderer = Fixture::default();
    renderer.device.retention_failure.set(true);
    let layout = PlaneLayout::packed(4, 4, ColorFormat::RGBA8888).unwrap();
    let plan = renderer.plan_target(layout).unwrap().unwrap();
    let budget = crate::render::budget::MemoryBudget::new(native_bytes());
    assert!(matches!(
        Texture::native(&mut renderer, plan, &budget),
        Err(RenderError::InvalidScope)
    ));
    assert_eq!(renderer.device.creates.get(), 1);
    assert_eq!(renderer.bindings, 0);
    assert_eq!(budget.allocated(), 0);
    assert_eq!(budget.available(), native_bytes());
}

impl Renderer for Fixture {
    type TargetState = Option<Rc<Contents>>;
    fn plan_target(&self, layout: PlaneLayout) -> Result<Option<TargetPlan>, RenderError> {
        if self.only_width.is_some_and(|width| layout.width() != width) {
            self.unsupported_queries
                .set(self.unsupported_queries.get() + 1);
            return Ok(None);
        }
        Ok(Some(TargetPlan {
            descriptor: TargetDescriptor {
                layout,
                alpha: TargetAlpha::Straight,
            },
            storage_bytes: layout.required_bytes(),
            workspace_bytes: self.workspace_bytes,
            readback_bytes: 64,
        }))
    }
    fn create_target(&mut self, plan: &TargetPlan) -> Result<Box<dyn BackendTarget>, RenderError> {
        self.device.creates.set(self.device.creates.get() + 1);
        Ok(Box::new(Target {
            device: Rc::clone(&self.device),
            contents: Rc::new(Contents::default()),
            descriptor: plan.descriptor,
        }))
    }
    fn can_reuse_target(
        &self,
        target: &dyn BackendTarget,
        plan: &TargetPlan,
    ) -> Result<bool, RenderError> {
        if self.device.lost.get() {
            return Err(RenderError::BackendFailure);
        }
        if self.device.access_failure.get() {
            return Err(RenderError::InvalidScope);
        }
        let Some(target) = target.as_any().downcast_ref::<Target>() else {
            return Ok(false);
        };
        if !Rc::ptr_eq(&self.device, &target.device)
            || self.reject_storage
            || target.descriptor != plan.descriptor
        {
            return Ok(false);
        }
        if self
            .active
            .as_ref()
            .is_some_and(|active| Rc::ptr_eq(active, &target.contents))
        {
            return Err(RenderError::InvalidScope);
        }
        Ok(self.plan_target(plan.descriptor.layout)? == Some(*plan))
    }
    fn bind_target(
        &mut self,
        target: &mut dyn BackendTarget,
        _: Viewport,
        update: TargetUpdate,
        workspace: &mut [u8],
    ) -> Result<Self::TargetState, RenderError> {
        let plan = self.plan_target(target.descriptor().layout)?.unwrap();
        if !self.can_reuse_target(target, &plan)? {
            return Err(RenderError::InvalidTexture);
        }
        let target = target
            .as_any()
            .downcast_ref::<Target>()
            .ok_or(RenderError::InvalidTexture)?;
        assert_eq!(update, TargetUpdate::Rebuild);
        assert_eq!(workspace.len(), self.workspace_bytes);
        workspace.fill(0x5a);
        self.bindings += 1;
        target.contents.completed.set(false);
        target.contents.color.set(Color::rgba(0, 0, 0, 0));
        Ok(self.active.replace(Rc::clone(&target.contents)))
    }
    fn restore_target(
        &mut self,
        previous: Self::TargetState,
        completed: bool,
    ) -> Result<(), RenderError> {
        self.active.take().unwrap().completed.set(completed);
        self.active = previous;
        Ok(())
    }
    fn route(&self, request: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
        request.validate()?;
        Ok(RenderRoute::Native)
    }
    fn prepare<'data>(
        &mut self,
        request: DrawRequest<'_, 'data>,
        route: RenderRoute,
        cx: &mut core::task::Context<'_>,
    ) -> core::task::Poll<Result<crate::render::PreparedDraw<'data>, RenderError>> {
        if let DrawCommand::Blit { texture, .. } = request.command
            && let Some(target) = texture
                .backend_target()?
                .and_then(|target| target.as_any().downcast_ref::<Target>())
            && Rc::ptr_eq(&target.device, &self.device)
        {
            return core::task::Poll::Ready(crate::render::PreparedDraw::native(
                request,
                route,
                Fixed::ONE,
            ));
        }
        crate::render::PreparedDraw::poll_cpu(request, route, Fixed::ONE, cx)
    }
    fn submit(&mut self, draw: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
        let request = &draw.request();
        let color = match request.command {
            DrawCommand::Fill { color, .. } => *color,
            DrawCommand::Blit { texture, .. } => {
                match texture
                    .backend_target()?
                    .and_then(|target| target.as_any().downcast_ref::<Target>())
                {
                    Some(target) if Rc::ptr_eq(&target.device, &self.device) => {
                        assert!(target.contents.completed.get());
                        self.device.samples.set(self.device.samples.get() + 1);
                        target.contents.color.get()
                    }
                    _ => draw
                        .texture_region()
                        .and_then(|region| region.get_pixel(0, 0))
                        .ok_or(RenderError::InvalidTexture)?,
                }
            }
            _ if self.active.is_none() => return Ok(()),
            _ => return Err(RenderError::InvalidGeometry),
        };
        if let Some(active) = &self.active {
            active.color.set(color);
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), RenderError> {
        Ok(())
    }
    fn supports_offscreen(&self) -> bool {
        true
    }
    fn offscreen_format(&self) -> Option<ColorFormat> {
        Some(ColorFormat::RGBA8888)
    }
}

fn plan(renderer: &Fixture) -> TargetPlan {
    renderer
        .plan_target(PlaneLayout::packed(4, 4, ColorFormat::RGBA8888).unwrap())
        .unwrap()
        .unwrap()
}

#[test]
fn independent_native_transfer_preserves_receipts_and_validates_without_readback() {
    let mut renderer = Fixture::default();
    let outputs = Outputs::<WidgetTexture>::with_budget(2 * native_bytes());
    let key = super::tests::key(1, 1);
    let requested = plan(&renderer);
    assert!(
        outputs
            .reserve_texture(key, Some((&mut renderer, requested)))
            .unwrap()
    );
    let mut write = outputs.prepare_texture(key).unwrap();
    draw(
        write.texture_mut(),
        &mut renderer,
        Color::rgb(20, 30, 40),
        false,
    )
    .unwrap();
    assert!(write.publish());
    let budget = outputs.storage().budget.clone();
    let charge = budget.allocated();
    renderer.device.lost.set(true);
    assert!(matches!(
        outputs.take_texture(key.entity),
        Err(RenderError::BackendFailure)
    ));
    assert!(outputs.get(key.entity).is_some());
    assert_eq!(budget.allocated(), charge);
    renderer.device.lost.set(false);
    renderer.device.access_failure.set(true);
    assert!(matches!(
        outputs.take_texture(key.entity),
        Err(RenderError::InvalidScope)
    ));
    renderer.device.access_failure.set(false);
    let mut output = None;
    assert_eq!(
        tracked_allocations(|| output = outputs.take_texture(key.entity).unwrap()),
        0
    );
    let output = output.unwrap();
    assert!(output.texture().is_native());
    assert_eq!(renderer.device.reads.get(), 0);
    assert_eq!(budget.allocated(), charge);
    drop(outputs);
    assert_eq!(budget.allocated(), charge);
    drop(output);
    assert_eq!(budget.allocated(), 0);
}

#[test]
fn extracted_native_images_use_standard_source_preparation_and_errors() {
    use crate::core::cache::Handle;
    use crate::surface::FramebufferAccess;

    let mut renderer = Fixture::default();
    let outputs = Outputs::<WidgetTexture>::with_budget(2 * native_bytes());
    let key = super::tests::key(1, 1);
    let requested = plan(&renderer);
    assert!(
        outputs
            .reserve_texture(key, Some((&mut renderer, requested)))
            .unwrap()
    );
    let mut write = outputs.prepare_texture(key).unwrap();
    let color = Color::rgb(20, 30, 40);
    draw(write.texture_mut(), &mut renderer, color, false).unwrap();
    assert!(write.publish());
    let budget = outputs.storage().budget.clone();
    let texture = outputs
        .take_texture(key.entity)
        .unwrap()
        .unwrap()
        .into_texture();
    let source = Handle::new(texture);
    let mut app = crate::app::App::headless(4, 4);
    let root = app.spawn_root().id();
    app.compose(root, |cx| {
        crate::ui! { Image(src: source.clone(), width: 4, height: 4) }
    });
    assert_eq!(renderer.device.reads.get(), 0);
    renderer.device.lost.set(true);
    assert_eq!(app.render(), Err(RenderError::BackendFailure));
    assert_eq!(renderer.device.reads.get(), 0);
    renderer.device.lost.set(false);
    app.render().unwrap();
    assert_eq!(
        app.backend
            .framebuffer()
            .read_pixels()
            .unwrap()
            .get_pixel(0, 0),
        color
    );
    assert_eq!(renderer.device.reads.get(), 1);
    renderer.device.lost.set(true);
    app.render().unwrap();
    assert_eq!(renderer.device.reads.get(), 1);
    drop(outputs);
    drop(source);
    assert!(budget.allocated() > 0);
    drop(app);
    assert_eq!(budget.allocated(), 0);
}

#[test]
fn output_production_reserves_binding_and_paint_workspaces_together() {
    use crate::app::App;
    use crate::ecs::World;
    use crate::ui::dirty::PaintCoverage;
    use crate::ui::view::{PaintCtx, PaintMeasurement, SourceGeometry, View};
    struct Calls(Cell<usize>);

    fn measure(
        _: &World,
        _: Entity,
        rect: Rect,
        _: crate::types::Fixed,
        _: &dyn Fn(Entity) -> Option<SourceGeometry>,
    ) -> Option<PaintMeasurement> {
        Some(PaintMeasurement {
            coverage: PaintCoverage::solid(rect),
            workspace: Some(PlaneLayout::packed(4, 4, ColorFormat::RGBA8888).unwrap()),
        })
    }
    fn paint(world: &World, _: Entity, paint: &mut PaintCtx<'_>) {
        let calls = &world.resource::<Calls>().unwrap().0;
        calls.set(calls.get() + 1);
        let layout = PlaneLayout::packed(4, 4, ColorFormat::RGBA8888).unwrap();
        assert!(paint.with_workspace(layout, |texture, paint| {
            texture.pixels_mut().unwrap().bytes_mut().fill(0xa5);
            paint.draw(&DrawCommand::Fill {
                area: paint.rect(),
                transform: Transform::IDENTITY,
                quad: None,
                color: Color::rgb(20, 40, 60),
                radius: Fixed::ZERO,
                opa: 255,
            });
        }));
    }

    for budget in [native_bytes() + 95, native_bytes() + 96] {
        let mut app = App::builder(FramebufSurface::headless(4, 4))
            .config(crate::app::AppConfig::default().offscreen_pool_budget(budget))
            .build();
        app.world.insert_resource(Calls(Cell::new(0)));
        app.with_widget(View::new("Workspace", 90, paint).with_measurement(measure));
        let root = app.spawn_root().id();
        let config = crate::ui::OffscreenRender::new();
        app.world.insert(root, config);
        let mut renderer = Fixture {
            workspace_bytes: 32,
            ..Fixture::default()
        };
        let outputs = app.world.resource::<Outputs<WidgetTexture>>().unwrap();
        outputs.reserve(1).unwrap();
        outputs.set_retained(root, true).unwrap();
        crate::ui::render_system::render(
            &app.world,
            root,
            &Viewport::new(4, 4, Fixed::ONE),
            &mut renderer,
        )
        .unwrap();
        assert_eq!(app.world.resource::<Calls>().unwrap().0.get(), 1);
        if budget == native_bytes() + 95 {
            assert_eq!(renderer.bindings, 0);
            assert_eq!(renderer.device.creates.get(), 0);
            let source = outputs.get(root).unwrap();
            assert!(!source.texture().is_native());
            assert_eq!(
                source.texture().read_pixels().unwrap().get_pixel(0, 0),
                Color::rgb(20, 40, 60)
            );
        } else {
            assert_eq!(renderer.bindings, 1);
            let source = outputs.get(root).unwrap();
            assert!(source.texture().is_native());
            assert_eq!(
                source.texture().read_pixels().unwrap().get_pixel(0, 0),
                Color::rgb(20, 40, 60)
            );
            drop(source);
            let allocated = outputs.storage().budget.allocated();
            crate::ui::render_system::render(
                &app.world,
                root,
                &Viewport::new(4, 4, Fixed::ONE),
                &mut renderer,
            )
            .unwrap();
            assert_eq!(renderer.bindings, 1);
            assert_eq!(outputs.storage().budget.allocated(), allocated);
        }
        outputs.trim_memory();
        assert_eq!(outputs.storage().budget.available(), budget);
    }
}

#[test]
fn automatic_admission_preserves_cpu_slots_and_shared_workspace_at_budget_boundaries() {
    for budget in [native_bytes() + 31, native_bytes() + 32] {
        let outputs = Outputs::<WidgetTexture>::with_budget(budget);
        let mut working = outputs.take_texture_plan().unwrap();
        let key = super::tests::key(1, 1);
        let mut renderer = Fixture {
            workspace_bytes: 32,
            ..Fixture::default()
        };
        outputs.reserve(1).unwrap();
        assert!(
            outputs
                .reserve_test_render_texture(
                    key,
                    &mut renderer,
                    &mut working.target_workspace,
                    0,
                    false
                )
                .unwrap()
        );
        let native = outputs.storage().textures[&key.entity].planes[0]
            .as_ref()
            .unwrap()
            .texture
            .is_native();
        assert_eq!(native, budget == native_bytes() + 32);
        let creates = renderer.device.creates.get();
        assert_eq!(
            tracked_allocations(|| {
                for _ in 0..8 {
                    assert!(
                        outputs
                            .reserve_test_render_texture(
                                key,
                                &mut renderer,
                                &mut working.target_workspace,
                                0,
                                false
                            )
                            .unwrap()
                    );
                }
            }),
            0
        );
        assert_eq!(renderer.device.creates.get(), creates);
        if native {
            assert_eq!(working.target_workspace.capacity(), 32);
            renderer.device.access_failure.set(true);
            assert_eq!(
                outputs.reserve_test_render_texture(
                    key,
                    &mut renderer,
                    &mut working.target_workspace,
                    0,
                    false
                ),
                Err(RenderError::InvalidScope)
            );
            assert_eq!(renderer.device.creates.get(), creates);
        }
        outputs.put_texture_plan(working);
    }
}

#[test]
fn automatic_cpu_selection_keeps_frozen_native_history() {
    let outputs = Outputs::<WidgetTexture>::with_budget(native_bytes() + 64);
    let mut working = outputs.take_texture_plan().unwrap();
    let key = super::tests::key(1, 1);
    outputs.reserve(1).unwrap();
    outputs.set_retained(key.entity, true).unwrap();
    let mut renderer = Fixture::default();
    let color = Color::rgb(15, 35, 75);
    {
        let _batch = outputs.begin_batch();
        assert!(
            outputs
                .reserve_test_render_texture(
                    key,
                    &mut renderer,
                    &mut working.target_workspace,
                    0,
                    false
                )
                .unwrap()
        );
        let mut write = outputs.prepare_texture(key).unwrap();
        assert!(write.texture_mut().is_native());
        draw(write.texture_mut(), &mut renderer, color, false).unwrap();
        assert!(write.publish());
    }
    let _batch = outputs.begin_batch();
    let changed = BufferKey {
        generation: 2,
        ..key
    };
    assert!(
        outputs
            .reserve_test_render_texture(
                changed,
                &mut renderer,
                &mut working.target_workspace,
                0,
                false
            )
            .unwrap()
    );
    let mut write = outputs.prepare_texture(changed).unwrap();
    assert!(!write.texture_mut().is_native());
    write
        .texture_mut()
        .pixels_mut()
        .unwrap()
        .bytes_mut()
        .fill(0);
    assert!(write.publish());
    let previous = outputs.previous(key.entity).unwrap();
    assert!(previous.texture().is_native());
    assert_eq!(
        previous.texture().read_pixels().unwrap().get_pixel(0, 0),
        color
    );
    assert_eq!(renderer.device.creates.get(), 1);
    drop(previous);
    outputs.put_texture_plan(working);
}

#[test]
fn retained_native_pixels_do_not_require_binding_workspace_for_software_production() {
    use crate::app::App;
    use crate::ecs::World;
    use crate::ui::dirty::PaintCoverage;
    use crate::ui::view::{PaintCtx, PaintMeasurement, SourceGeometry, View};

    struct Scene {
        workspace: bool,
        calls: Cell<usize>,
    }
    fn measure(
        world: &World,
        _: Entity,
        rect: Rect,
        _: crate::types::Fixed,
        _: &dyn Fn(Entity) -> Option<SourceGeometry>,
    ) -> Option<PaintMeasurement> {
        Some(PaintMeasurement {
            coverage: PaintCoverage::solid(rect),
            workspace: world
                .resource::<Scene>()
                .unwrap()
                .workspace
                .then(|| PlaneLayout::packed(4, 4, ColorFormat::RGBA8888).unwrap()),
        })
    }
    fn paint(world: &World, _: Entity, paint: &mut PaintCtx<'_>) {
        let scene = world.resource::<Scene>().unwrap();
        scene.calls.set(scene.calls.get() + 1);
        if scene.workspace {
            let layout = PlaneLayout::packed(4, 4, ColorFormat::RGBA8888).unwrap();
            assert!(paint.with_workspace(layout, |texture, _| {
                texture.pixels_mut().unwrap().bytes_mut().fill(0xa5);
            }));
        }
        paint.draw(&DrawCommand::Fill {
            area: paint.rect(),
            transform: Transform::IDENTITY,
            quad: None,
            color: Color::rgb(20, 40, 60),
            radius: Fixed::ZERO,
            opa: 255,
        });
    }

    for paint_bytes in [0, 64] {
        let mut app = App::builder(FramebufSurface::headless(4, 4))
            .config(
                crate::app::AppConfig::default()
                    .offscreen_pool_budget(native_bytes() + 64 + paint_bytes),
            )
            .build();
        app.world.insert_resource(Scene {
            workspace: false,
            calls: Cell::new(0),
        });
        app.with_widget(View::new("Workspace", 90, paint).with_measurement(measure));
        let root = app.spawn_root().id();
        app.world.insert(root, crate::ui::OffscreenRender::new());
        let outputs = app.world.resource::<Outputs<WidgetTexture>>().unwrap();
        outputs.reserve(1).unwrap();
        outputs.set_retained(root, true).unwrap();
        let mut renderer = Fixture {
            workspace_bytes: 32,
            ..Fixture::default()
        };
        let viewport = Viewport::new(4, 4, Fixed::ONE);
        crate::ui::render_system::render(&app.world, root, &viewport, &mut renderer).unwrap();
        assert!(outputs.get(root).unwrap().texture().is_native());
        assert_eq!(renderer.bindings, 1);

        app.world.resource_mut::<Scene>().unwrap().workspace = paint_bytes != 0;
        app.world.invalidate_visual(root);
        app.dirty_regions().unwrap();
        crate::ui::render_system::render(&app.world, root, &viewport, &mut renderer).unwrap();
        let outputs = app.world.resource::<Outputs<WidgetTexture>>().unwrap();
        let current = outputs
            .get(root)
            .expect("software output fits beside frozen native history");
        assert!(!current.texture().is_native());
        assert_eq!(
            current.texture().read_pixels().unwrap().get_pixel(0, 0),
            Color::rgb(20, 40, 60)
        );
        let previous = outputs.previous(root).unwrap();
        assert!(previous.texture().is_native());
        assert_eq!(
            previous.texture().read_pixels().unwrap().get_pixel(0, 0),
            Color::rgb(20, 40, 60)
        );
        assert_eq!(app.world.resource::<Scene>().unwrap().calls.get(), 2);
        assert_eq!(renderer.bindings, 1);
        assert_eq!(renderer.device.creates.get(), 1);
        drop(current);
        drop(previous);
        let plan = outputs.take_texture_plan().unwrap();
        assert_eq!(plan.target_workspace.capacity(), 0);
        assert_eq!(plan.workspace.capacity(), paint_bytes);
        outputs.put_texture_plan(plan);
    }
}

#[test]
fn software_admission_preserves_binding_storage_needed_by_prior_native_outputs() {
    for budget in [native_bytes() + 95, native_bytes() + 96] {
        let outputs = Outputs::<WidgetTexture>::with_budget(budget);
        outputs.reserve(2).unwrap();
        let mut working = outputs.take_texture_plan().unwrap();
        let mut renderer = Fixture {
            workspace_bytes: 32,
            ..Fixture::default()
        };
        let first = super::tests::key(1, 1);
        let second = super::tests::key(2, 1);
        assert!(
            outputs
                .reserve_test_render_texture(
                    first,
                    &mut renderer,
                    &mut working.target_workspace,
                    0,
                    false
                )
                .unwrap()
        );
        assert_eq!(outputs.write_workspace_bytes(first.entity), 32);
        assert_eq!(
            outputs
                .reserve_test_render_texture(
                    second,
                    &mut renderer,
                    &mut working.target_workspace,
                    0,
                    true
                )
                .unwrap(),
            budget == native_bytes() + 96
        );
        assert_eq!(working.target_workspace.capacity(), 32);
        let mut write = outputs.prepare_texture(first).unwrap();
        assert!(write.texture_mut().is_native());
        working
            .target_workspace
            .with_bytes(32, |workspace| {
                write.texture_mut().render_native(
                    &mut renderer,
                    Viewport::new(4, 4, Fixed::ONE),
                    workspace,
                    &mut |_| Ok(()),
                )
            })
            .unwrap();
        assert!(write.publish());
        if budget == native_bytes() + 96 {
            let mut write = outputs.prepare_texture(second).unwrap();
            assert!(!write.texture_mut().is_native());
            assert!(write.publish());
        }
        outputs.put_texture_plan(working);
    }
}

#[test]
fn automatic_native_failure_runs_the_view_once_and_does_not_publish_or_retry_in_software() {
    use crate::app::App;
    use crate::ecs::World;
    use crate::ui::view::{PaintCtx, View};
    struct Calls(Cell<usize>);
    fn paint(world: &World, _: Entity, paint: &mut PaintCtx<'_>) {
        let calls = &world.resource::<Calls>().unwrap().0;
        calls.set(calls.get() + 1);
        paint.draw(&DrawCommand::Line {
            p1: crate::types::Point::ZERO,
            p2: crate::types::Point::new(2, 2),
            transform: Transform::IDENTITY,
            color: Color::rgb(20, 30, 40),
            width: Fixed::ONE,
            opa: 255,
        });
    }
    let mut app = App::builder(FramebufSurface::headless(4, 4))
        .config(crate::app::AppConfig::default().offscreen_pool_budget(native_bytes()))
        .build();
    app.world.insert_resource(Calls(Cell::new(0)));
    app.with_widget(View::new("FailingNative", 90, paint));
    let root = app.spawn_root().id();
    app.world.insert(root, crate::ui::OffscreenRender::new());
    let mut renderer = Fixture::default();
    assert_eq!(
        crate::ui::render_system::render(
            &app.world,
            root,
            &Viewport::new(4, 4, Fixed::ONE),
            &mut renderer
        ),
        Err(RenderError::InvalidGeometry)
    );
    assert_eq!(app.world.resource::<Calls>().unwrap().0.get(), 1);
    assert_eq!(renderer.bindings, 1);
    assert!(renderer.active.is_none());
    assert!(
        app.world
            .resource::<Outputs<WidgetTexture>>()
            .unwrap()
            .get(root)
            .is_none()
    );
}

fn draw(
    texture: &mut Texture<'_>,
    renderer: &mut dyn Renderer,
    color: Color,
    fail: bool,
) -> Result<(), RenderError> {
    texture.render_native(
        renderer,
        Viewport::new(4, 4, Fixed::ONE),
        &mut [],
        &mut |renderer| {
            renderer.draw_request(&DrawRequest::new(
                &DrawCommand::Fill {
                    area: Rect::new(0, 0, 4, 4),
                    transform: Transform::IDENTITY,
                    quad: None,
                    color,
                    radius: Fixed::ZERO,
                    opa: 255,
                },
                Rect::new(0, 0, 4, 4),
            ))?;
            if fail {
                Err(RenderError::InvalidGeometry)
            } else {
                Ok(())
            }
        },
    )
}

#[test]
fn public_region_preparation_shares_the_full_source_budget_and_revision() {
    use crate::render::texture::Region;
    use core::task::{Context, Poll, Waker};

    let mut renderer = Fixture::default();
    let budget = MemoryBudget::new(native_bytes());
    let target_plan = plan(&renderer);
    let mut texture = Texture::native(&mut renderer, target_plan, &budget).unwrap();
    let color = Color::rgb(20, 40, 60);
    draw(&mut texture, &mut renderer, color, false).unwrap();
    let area = Region::new(1, 2, 2, 1).unwrap();
    let mut cx = Context::from_waker(Waker::noop());
    assert!(texture.pixels_in(area).unwrap().is_none());
    let Poll::Ready(Ok(view)) = texture.poll_pixels_in(area, &mut cx) else {
        panic!("synchronous native region must be ready");
    };
    assert_eq!(view.region(), area);
    assert_eq!(view.get_pixel(1, 2), Some(color));
    assert_eq!(view.get_pixel(0, 2), None);
    assert_eq!(view.pixels().unwrap().bytes().len(), 8);
    assert!(texture.pixels().unwrap().is_none());
    assert_eq!(renderer.device.reads.get(), 1);
    assert!(matches!(
        texture.poll_read_pixels(&mut cx),
        Poll::Ready(Err(RenderError::ResourceLimit(_)))
    ));
    assert_eq!(view.get_pixel(2, 2), Some(color));
    drop(view);
    let Poll::Ready(Ok(full)) = texture.poll_read_pixels(&mut cx) else {
        panic!("released region must permit the admitted full read");
    };
    assert_eq!(full.bytes().len(), 64);
    assert_eq!(renderer.device.reads.get(), 2);
    assert_eq!(budget.available(), 0);
    drop(full);
    let updated = Color::rgb(100, 120, 140);
    draw(&mut texture, &mut renderer, updated, false).unwrap();
    assert!(texture.pixels_in(area).unwrap().is_none());
    assert_eq!(
        tracked_allocations(|| {
            let Poll::Ready(Ok(view)) = texture.poll_pixels_in(area, &mut cx) else {
                panic!("warm cache must be reusable");
            };
            assert_eq!(view.get_pixel(1, 2), Some(updated));
        }),
        0
    );
}

#[test]
fn routed_draws_use_resident_regions_after_native_device_loss() {
    use crate::render::{PreparedDraw, SwRenderer, texture::Region};
    use crate::types::Point;
    use core::task::{Context, Poll, Waker};
    let mut producer = Fixture::default();
    let budget = MemoryBudget::new(native_bytes());
    let plan = plan(&producer);
    let mut texture = Texture::native(&mut producer, plan, &budget).unwrap();
    let color = Color::rgb(20, 180, 60);
    draw(&mut texture, &mut producer, color, false).unwrap();
    let mut cx = Context::from_waker(Waker::noop());
    let Poll::Ready(Ok(_region)) =
        texture.poll_pixels_in(Region::new(0, 0, 2, 2).unwrap(), &mut cx)
    else {
        panic!("native region");
    };
    producer.device.lost.set(true);
    assert!(texture.backend_target().unwrap().is_none());
    let command = DrawCommand::Blit {
        texture: &texture,
        src_rect: None,
        pos: Point::ZERO,
        size: Point::new(4, 4),
        transform: Transform::IDENTITY,
        quad: None,
        opa: 255,
        radius: Fixed::ZERO,
        composite: crate::render::CompositeMode::SourceOver,
    };
    let request = DrawRequest::new(&command, Rect::new(0, 0, 1, 1));
    let mut software = SwRenderer::new(Texture::owned(4, 4, ColorFormat::RGBA8888).unwrap());
    software.draw_request(&request).unwrap();
    assert_eq!(
        software.target.read_pixels().unwrap().get_pixel(0, 0),
        color
    );
    assert!(matches!(
        PreparedDraw::poll_upload(request, RenderRoute::Native, Fixed::ONE, &mut cx),
        Poll::Ready(Ok(_))
    ));
    assert!(matches!(
        PreparedDraw::poll_complete(request, RenderRoute::Native, Fixed::ONE, &mut cx),
        Poll::Ready(Err(RenderError::BackendFailure))
    ));
    let missing = DrawRequest::new(&command, Rect::new(3, 3, 1, 1));
    assert_eq!(
        software.draw_request(&missing),
        Err(RenderError::BackendFailure)
    );
    assert_eq!(
        producer.device.reads.get(),
        1,
        "closed-source consumption does not read back"
    );
}

#[test]
fn source_pixels_are_lazy_borrowed_budgeted_and_survive_the_renderer() {
    let mut renderer = Fixture::default();
    let device = Rc::downgrade(&renderer.device);
    let budget = MemoryBudget::new(native_bytes());
    let plan = plan(&renderer);
    assert!(Texture::native(&mut renderer, plan, &MemoryBudget::new(native_bytes() - 1)).is_err());
    assert_eq!(renderer.device.creates.get(), 0);
    let mut texture = Texture::native(&mut renderer, plan, &budget).unwrap();
    assert_eq!(texture.cache_size(), native_bytes());
    assert_eq!(budget.available(), 0);
    assert_eq!(budget.allocated(), 64 + Texture::native_state_bytes());
    assert!(matches!(texture.pixels(), Err(RenderError::InvalidTexture)));
    assert!(matches!(
        texture.backend_target(),
        Err(RenderError::InvalidTexture)
    ));
    let color = Color::rgba(20, 40, 60, 128);
    draw(&mut texture, &mut renderer, color, false).unwrap();
    assert!(texture.pixels().unwrap().is_none());
    assert_eq!(renderer.device.reads.get(), 0);
    assert_eq!(
        tracked_allocations(|| {
            for _ in 0..8 {
                let source = texture.backend_target().unwrap().unwrap();
                assert!(source.as_any().is::<Target>());
                assert_eq!(source.descriptor(), plan.descriptor);
            }
        }),
        0
    );
    assert_eq!(renderer.device.reads.get(), 0);
    assert_eq!(budget.allocated(), 64 + Texture::native_state_bytes());
    assert!(texture.pixels_mut().is_err());
    {
        let first = texture.read_pixels().unwrap();
        let second = texture.pixels().unwrap().unwrap();
        assert_eq!(first.bytes().as_ptr(), second.bytes().as_ptr());
        assert_eq!(first.get_pixel(3, 3), color);
        assert_eq!(budget.allocated(), native_bytes() - 64);
        assert_eq!(budget.available(), 0);
        assert_eq!(texture.cache_size(), native_bytes());
    }
    let allocations = tracked_allocations(|| {
        for _ in 0..8 {
            assert_eq!(texture.read_pixels().unwrap().get_pixel(1, 1), color);
        }
    });
    assert_eq!(allocations, 0);
    assert_eq!(renderer.device.reads.get(), 1);
    let address = texture.read_pixels().unwrap().bytes().as_ptr();
    let updated = Color::rgb(100, 120, 140);
    let allocations = tracked_allocations(|| {
        draw(&mut texture, &mut renderer, updated, false).unwrap();
        assert!(texture.pixels().unwrap().is_none());
        let pixels = texture.read_pixels().unwrap();
        assert_eq!(pixels.bytes().as_ptr(), address);
        assert_eq!(pixels.get_pixel(2, 2), updated);
    });
    assert_eq!(allocations, 0);
    drop(renderer);
    assert!(texture.backend_target().unwrap().is_some());
    assert_eq!(device.upgrade().unwrap().reads.get(), 2);
    assert_eq!(texture.read_pixels().unwrap().get_pixel(0, 0), updated);
    drop(texture);
    assert!(device.upgrade().is_none());
    assert_eq!(budget.available(), native_bytes());
    assert_eq!(budget.allocated(), 0);
}

#[test]
fn failed_reads_and_writes_never_expose_partial_or_previous_pixels() {
    let mut renderer = Fixture::default();
    let plan = plan(&renderer);
    let mut texture =
        Texture::native(&mut renderer, plan, &MemoryBudget::new(native_bytes())).unwrap();
    let color = Color::rgb(1, 2, 3);
    draw(&mut texture, &mut renderer, color, false).unwrap();
    renderer.device.read_failure.set(true);
    assert!(matches!(
        texture.read_pixels(),
        Err(RenderError::BackendFailure)
    ));
    assert!(texture.pixels().unwrap().is_none());
    renderer.device.read_failure.set(false);
    assert_eq!(texture.read_pixels().unwrap().get_pixel(0, 0), color);
    assert_eq!(
        draw(&mut texture, &mut renderer, Color::rgb(40, 50, 60), true),
        Err(RenderError::InvalidGeometry)
    );
    assert!(matches!(
        texture.read_pixels(),
        Err(RenderError::InvalidTexture)
    ));
    assert!(matches!(
        texture.backend_target(),
        Err(RenderError::InvalidTexture)
    ));
    draw(&mut texture, &mut renderer, color, false).unwrap();
    texture.read_pixels().unwrap();
    renderer.device.lost.set(true);
    assert!(texture.backend_target().unwrap().is_none());
    assert_eq!(texture.read_pixels().unwrap().get_pixel(0, 0), color);
    renderer.device.access_failure.set(true);
    assert!(matches!(
        texture.backend_target(),
        Err(RenderError::InvalidScope)
    ));
    renderer.device.access_failure.set(false);
    texture.cache_revision += 1;
    assert!(texture.backend_target().unwrap().is_none());
    assert!(matches!(
        texture.read_pixels(),
        Err(RenderError::BackendFailure)
    ));
}

#[test]
fn incompatible_fresh_target_releases_all_reservations() {
    let mut renderer = Fixture {
        reject_storage: true,
        ..Fixture::default()
    };
    let requested = plan(&renderer);
    let budget = MemoryBudget::new(native_bytes());
    assert!(matches!(
        Texture::native(&mut renderer, requested, &budget),
        Err(RenderError::InvalidTexture)
    ));
    assert_eq!(budget.available(), native_bytes());
    assert_eq!(renderer.device.creates.get(), 1);
    assert_eq!(renderer.bindings, 0);
}

#[test]
fn cached_sources_remain_readable_across_consumers_but_invalid_sources_are_not_ready() {
    let outputs = Outputs::<WidgetTexture>::with_budget(native_bytes());
    let key = super::tests::key(1, 1);
    let mut producer = Fixture::default();
    let mut consumer = Fixture::default();
    let requested = plan(&producer);
    outputs
        .reserve_texture(key, Some((&mut producer, requested)))
        .unwrap();
    let mut write = outputs.prepare_texture(key).unwrap();
    draw(
        write.texture_mut(),
        &mut producer,
        Color::rgb(1, 2, 3),
        false,
    )
    .unwrap();
    assert!(write.publish());
    assert!(
        outputs
            .reserve_texture(key, Some((&mut consumer, requested)))
            .unwrap()
    );
    assert_eq!(consumer.device.creates.get(), 0);
    assert_eq!(producer.device.reads.get(), 0);
    producer.device.lost.set(true);
    assert_eq!(
        outputs.texture_matches(key),
        Err(RenderError::BackendFailure)
    );
    producer.device.lost.set(false);
    outputs
        .get(key.entity)
        .unwrap()
        .texture()
        .read_pixels()
        .unwrap();
    producer.device.lost.set(true);
    assert!(outputs.texture_matches(key).unwrap());
    assert!(
        outputs
            .reserve_texture(key, Some((&mut consumer, requested)))
            .unwrap()
    );
    assert_eq!(consumer.device.creates.get(), 0);
}

#[test]
fn native_write_slot_replacement_preserves_frozen_history_and_reuses_warm_storage() {
    let outputs = Outputs::<WidgetTexture>::with_budget(2 * native_bytes());
    let key = super::tests::key(1, 1);
    outputs.reserve(1).unwrap();
    outputs.set_retained(key.entity, true).unwrap();
    let mut first = Fixture::default();
    let mut second = Fixture::default();
    for generation in 1..=5 {
        let _batch = outputs.begin_batch();
        let key = BufferKey { generation, ..key };
        let renderer = if generation < 3 {
            &mut first
        } else {
            &mut second
        };
        let requested = plan(renderer);
        if generation == 5 {
            assert_eq!(
                tracked_allocations(|| {
                    assert!(
                        outputs
                            .reserve_texture(key, Some((renderer, requested)))
                            .unwrap()
                    );
                }),
                0
            );
        } else {
            assert!(
                outputs
                    .reserve_texture(key, Some((renderer, requested)))
                    .unwrap()
            );
        }
        if generation > 1 {
            assert_eq!(
                outputs
                    .previous(key.entity)
                    .unwrap()
                    .texture()
                    .read_pixels()
                    .unwrap()
                    .get_pixel(0, 0),
                Color::rgb((generation - 1) as u8, 0, 0)
            );
        }
        let mut write = outputs.prepare_texture(key).unwrap();
        draw(
            write.texture_mut(),
            renderer,
            Color::rgb(generation as u8, 0, 0),
            false,
        )
        .unwrap();
        assert!(write.publish());
    }
    assert_eq!(first.device.creates.get(), 2);
    assert_eq!(second.device.creates.get(), 2);
    assert_eq!(
        outputs
            .get(key.entity)
            .unwrap()
            .texture()
            .read_pixels()
            .unwrap()
            .get_pixel(0, 0),
        Color::rgb(5, 0, 0)
    );
}

#[test]
fn failed_reuse_check_does_not_replace_storage_and_budget_failure_preserves_history() {
    let key = super::tests::key(1, 1);
    let outputs = Outputs::<WidgetTexture>::with_budget(2 * native_bytes() - 1);
    let mut first = Fixture::default();
    let requested = plan(&first);
    outputs.reserve(1).unwrap();
    outputs.set_retained(key.entity, true).unwrap();
    {
        let _batch = outputs.begin_batch();
        outputs
            .reserve_texture(key, Some((&mut first, requested)))
            .unwrap();
        first.device.access_failure.set(true);
        assert_eq!(
            outputs.reserve_texture(key, Some((&mut first, requested))),
            Err(RenderError::InvalidScope)
        );
        assert_eq!(first.device.creates.get(), 1);
        first.device.access_failure.set(false);
        outputs
            .reserve_texture(key, Some((&mut first, requested)))
            .unwrap();
        assert_eq!(first.device.creates.get(), 1);
        let mut write = outputs.prepare_texture(key).unwrap();
        draw(
            write.texture_mut(),
            &mut first,
            Color::rgb(20, 30, 40),
            false,
        )
        .unwrap();
        assert!(write.publish());
    }
    let _batch = outputs.begin_batch();
    let mut second = Fixture::default();
    let changed = BufferKey {
        generation: 2,
        ..key
    };
    assert!(matches!(
        outputs.reserve_texture(changed, Some((&mut second, requested))),
        Err(RenderError::ResourceLimit(_))
    ));
    assert_eq!(second.device.creates.get(), 0);
    assert_eq!(
        outputs
            .previous(key.entity)
            .unwrap()
            .texture()
            .read_pixels()
            .unwrap()
            .get_pixel(0, 0),
        Color::rgb(20, 30, 40)
    );
}

#[test]
fn native_output_writes_share_publication_history_and_failed_slot_reuse() {
    let mut renderer = Fixture::default();
    let plan = plan(&renderer);
    let outputs = Outputs::<WidgetTexture>::with_budget(2 * native_bytes());
    let source = super::tests::key(1, 1);
    outputs.reserve(1).unwrap();
    outputs.set_retained(source.entity, true).unwrap();
    let color = Color::rgb(10, 20, 30);
    {
        let _batch = outputs.begin_batch();
        assert!(
            outputs
                .reserve_texture(source, Some((&mut renderer, plan)))
                .unwrap()
        );
        let mut write = outputs.prepare_texture(source).unwrap();
        assert!(outputs.get(source.entity).is_none());
        draw(write.texture_mut(), &mut renderer, color, false).unwrap();
        write.texture_mut().read_pixels().unwrap();
        assert!(write.publish());
        let read = outputs.get(source.entity).unwrap();
        assert_eq!(read.texture().read_pixels().unwrap().get_pixel(0, 0), color);
        assert_eq!(renderer.device.reads.get(), 1);
    }
    {
        let _batch = outputs.begin_batch();
        let changed = BufferKey {
            generation: 2,
            ..source
        };
        assert!(
            outputs
                .reserve_texture(changed, Some((&mut renderer, plan)))
                .unwrap()
        );
        let mut write = outputs.prepare_texture(changed).unwrap();
        assert!(
            draw(
                write.texture_mut(),
                &mut renderer,
                Color::rgb(70, 80, 90),
                true
            )
            .is_err()
        );
        assert!(!write.publish());
        assert!(outputs.get(source.entity).is_none());
        let previous = outputs.previous(source.entity).unwrap();
        assert_eq!(
            previous.texture().read_pixels().unwrap().get_pixel(0, 0),
            color
        );
        drop(previous);
        let mut write = outputs.prepare_texture(changed).unwrap();
        draw(
            write.texture_mut(),
            &mut renderer,
            Color::rgb(70, 80, 90),
            false,
        )
        .unwrap();
        assert!(write.publish());
    }
    assert_eq!(renderer.device.creates.get(), 2);
    {
        let read = outputs.get(source.entity).unwrap();
        let pixels = read.texture().read_pixels().unwrap();
        let allocated = outputs.storage().budget.allocated();
        assert_eq!(tracked_allocations(|| outputs.trim_memory()), 0);
        assert_eq!(outputs.storage().budget.allocated(), allocated);
        assert_eq!(pixels.get_pixel(0, 0), Color::rgb(70, 80, 90));
    }
    outputs.trim_memory();
    assert_eq!(outputs.storage().budget.available(), 2 * native_bytes());
}

#[test]
fn native_sources_use_the_existing_software_blit_and_error_path() {
    use crate::render::backends::sw::SwRenderer;
    use crate::render::command::CompositeMode;
    use crate::types::Point;

    let mut renderer = Fixture::default();
    let plan = plan(&renderer);
    let mut texture =
        Texture::native(&mut renderer, plan, &MemoryBudget::new(native_bytes())).unwrap();
    let color = Color::rgba(10, 20, 30, 128);
    draw(&mut texture, &mut renderer, color, false).unwrap();
    let mut target = Texture::owned(4, 4, ColorFormat::RGBA8888).unwrap();
    target.alpha_mode = crate::render::texture::AlphaMode::Blend;
    let mut software = SwRenderer::new(target);
    let blit = |software: &mut SwRenderer<'_>, texture: &Texture<'_>| {
        software.draw_request(&DrawRequest::new(
            &DrawCommand::Blit {
                pos: Point::new(0, 0),
                size: Point::new(4, 4),
                transform: Transform::IDENTITY,
                quad: None,
                texture,
                src_rect: None,
                opa: 255,
                radius: Fixed::ZERO,
                composite: CompositeMode::SourceOver,
            },
            Rect::new(0, 0, 4, 4),
        ))
    };
    renderer.device.read_failure.set(true);
    assert_eq!(
        blit(&mut software, &texture),
        Err(RenderError::BackendFailure)
    );
    assert!(
        software
            .target
            .read_pixels()
            .unwrap()
            .bytes()
            .iter()
            .all(|byte| *byte == 0)
    );
    assert_eq!(
        Renderer::flush(&mut software),
        Err(RenderError::BackendFailure)
    );
    let mut software = SwRenderer::new(software.target);
    renderer.device.read_failure.set(false);
    blit(&mut software, &texture).unwrap();
    Renderer::flush(&mut software).unwrap();
    assert_eq!(
        software.target.read_pixels().unwrap().get_pixel(2, 2),
        color
    );
    assert_eq!(renderer.device.reads.get(), 2);
}

#[test]
fn software_submission_uses_pinned_native_region_without_source_access() {
    use crate::render::{CompositeMode, SwRenderer};
    use crate::types::Point;
    use core::task::{Context, Poll, Waker};
    let mut producer = Fixture::default();
    let plan = plan(&producer);
    let budget = MemoryBudget::new(native_bytes());
    let mut source = Texture::native(&mut producer, plan, &budget).unwrap();
    let color = Color::rgb(20, 70, 130);
    draw(&mut source, &mut producer, color, false).unwrap();
    let mut software = SwRenderer::new(Texture::owned(4, 4, ColorFormat::RGBA8888).unwrap());
    let command = DrawCommand::Blit {
        texture: &source,
        src_rect: None,
        pos: Point::ZERO,
        size: Point::new(4, 4),
        transform: Transform::IDENTITY,
        quad: None,
        opa: 255,
        radius: Fixed::ZERO,
        composite: CompositeMode::SourceOver,
    };
    let request = DrawRequest::new(&command, Rect::new(1, 2, 2, 1));
    let route = Renderer::route(&software, &request).unwrap();
    let Poll::Ready(Ok(prepared)) =
        software.prepare(request, route, &mut Context::from_waker(Waker::noop()))
    else {
        panic!("ready native region");
    };
    assert_eq!(
        prepared.texture_region().unwrap().region(),
        crate::render::texture::Region::new(1, 2, 2, 1).unwrap()
    );
    assert!(source.pixels().unwrap().is_none());
    assert_eq!(producer.device.reads.get(), 1);
    let charged = budget.allocated();
    producer.device.access_failure.set(true);
    assert_eq!(
        tracked_allocations(|| software.submit(&prepared).unwrap()),
        0
    );
    assert_eq!(producer.device.reads.get(), 1);
    assert_eq!(budget.allocated(), charged);
    let pixels = software.target.read_pixels().unwrap();
    assert_eq!(pixels.get_pixel(1, 2), color);
    assert_eq!(pixels.get_pixel(0, 0), Color::rgba(0, 0, 0, 0));
}

#[cfg(any(feature = "sdl-gpu", feature = "wgpu", target_arch = "wasm32"))]
#[test]
fn native_upload_keys_retain_identity_without_retaining_the_device() {
    use crate::render::texture::TextureKey;

    let mut renderer = Fixture::default();
    let device = Rc::downgrade(&renderer.device);
    let plan = plan(&renderer);
    let budget = MemoryBudget::new(2 * native_bytes());
    let mut first = Texture::native(&mut renderer, plan, &budget).unwrap();
    let second = Texture::native(&mut renderer, plan, &budget).unwrap();
    let key = TextureKey::from(&first);
    assert_ne!(key, TextureKey::from(&second));
    draw(&mut first, &mut renderer, Color::rgb(2, 3, 4), false).unwrap();
    first.read_pixels().unwrap();
    assert_eq!(key, TextureKey::from(&first));
    first.set_output_revision(7);
    assert_ne!(key, TextureKey::from(&first));
    assert!(first.pixels().unwrap().is_some());
    drop(first);
    let replacement = Texture::native(&mut renderer, plan, &budget).unwrap();
    assert_ne!(key, TextureKey::from(&replacement));
    drop((renderer, second, replacement));
    assert!(device.upgrade().is_none());
    assert_eq!(budget.available(), 2 * native_bytes());
    drop(key);
}

#[test]
fn unwinding_native_production_invalidates_pixels_and_restores_the_parent() {
    let mut renderer = Fixture::default();
    let plan = plan(&renderer);
    let budget = MemoryBudget::new(native_bytes());
    let mut texture = Texture::native(&mut renderer, plan, &budget).unwrap();
    draw(&mut texture, &mut renderer, Color::rgb(1, 2, 3), false).unwrap();
    texture.read_pixels().unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _ = texture.render_native(
            &mut renderer,
            Viewport::new(4, 4, Fixed::ONE),
            &mut [],
            &mut |_| panic!("draw interrupted"),
        );
    }));
    assert!(result.is_err());
    assert!(renderer.active.is_none());
    assert!(matches!(
        texture.read_pixels(),
        Err(RenderError::InvalidTexture)
    ));
    draw(&mut texture, &mut renderer, Color::rgb(4, 5, 6), false).unwrap();
    assert_eq!(
        texture.read_pixels().unwrap().get_pixel(1, 1),
        Color::rgb(4, 5, 6)
    );
}
