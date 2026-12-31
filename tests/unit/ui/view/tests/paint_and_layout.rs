use super::*;

#[test]
fn paint_index_keeps_priority_order() {
    let mut reg = ViewRegistry::default();
    reg.insert(make_view("c", 80));
    reg.insert(make_view("a", 40));
    reg.insert(make_view("b", 50));
    let names: Vec<&str> = reg.paint_iter().map(View::name).collect();
    assert_eq!(names, ["a", "b", "c"]);
}
#[test]
fn paint_index_is_stable_within_same_priority() {
    let mut reg = ViewRegistry::default();
    reg.insert(make_view("first-50", 50));
    reg.insert(make_view("second-50", 50));
    reg.insert(make_view("third-50", 50));
    let names: Vec<&str> = reg.paint_iter().map(View::name).collect();
    assert_eq!(names, ["first-50", "second-50", "third-50"]);
}
// A view fn must be able to mutate `PaintCtx` while concurrently
// borrowing components from `&World`. Real renders read multiple
// components alongside the ctx-mut path; the borrow pattern must
// compose. Pinning that here so a regression breaks loudly.
#[test]
fn render_fn_can_mutate_ctx_while_reading_world() {
    struct StubRenderer;
    impl Renderer for StubRenderer {
        type TargetState = ();

        fn route(
            &self,
            _: &::mirui::render::DrawRequest<'_, '_>,
        ) -> Result<::mirui::render::RenderRoute, ::mirui::render::RenderError> {
            Ok(::mirui::render::RenderRoute::Native)
        }

        fn submit(&mut self, _: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            Ok(())
        }
        fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
            Ok(())
        }
    }

    fn flip_bg_when_styled(world: &World, entity: Entity, ctx: &mut PaintCtx<'_>) {
        if world.get::<Style>(entity).is_some() {
            ctx.set_background_handled(true);
        }
    }

    let mut world = World::new();
    let e = world.spawn_empty();
    world.insert(e, Style::default());

    let style = world.get::<Style>(e).expect("style present");
    let rect = Rect::new(0, 0, 0, 0);
    let mut renderer = StubRenderer;
    let mut ctx = PaintCtx::new(
        &mut renderer,
        style,
        &rect,
        &rect,
        Transform::default(),
        None,
        WidgetState::Enabled,
    );

    flip_bg_when_styled(&world, e, &mut ctx);
    assert!(
        ctx.background_handled(),
        "view fn must mutate ctx while reading world"
    );

    // Pin the type aliases — failure here means signature drift
    // breaks user-code views.
    let _: ViewRender = flip_bg_when_styled;
    let _ = Fixed::ZERO;
}
#[test]
fn clip_scope_restores_the_stack_and_retains_the_first_failure() {
    #[derive(Default)]
    struct ClipRenderer {
        pushed: bool,
        pops: usize,
        fills: usize,
    }

    impl Renderer for ClipRenderer {
        type TargetState = ();

        fn route(&self, _: &DrawRequest<'_, '_>) -> Result<RenderRoute, RenderError> {
            Ok(RenderRoute::Native)
        }

        fn submit(&mut self, draw: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            let request = &draw.request();
            match request.command {
                DrawCommand::PushClip { .. } => {
                    self.pushed = true;
                    Ok(())
                }
                DrawCommand::Fill { .. } => {
                    self.fills += 1;
                    Err(RenderError::BackendFailure)
                }
                DrawCommand::PopClip => {
                    self.pushed = false;
                    self.pops += 1;
                    Err(RenderError::InvalidGeometry)
                }
                _ => Ok(()),
            }
        }

        fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
            Ok(())
        }
    }

    let style = Style::default();
    let rect = Rect::new(0, 0, 8, 8);
    let path = Path::from_static(&[]);
    let mut renderer = ClipRenderer::default();
    let allocations = tracked_allocations(|| {
        let mut paint = PaintCtx::new(
            &mut renderer,
            &style,
            &rect,
            &rect,
            Transform::IDENTITY,
            None,
            WidgetState::Enabled,
        );
        paint.with_clip_path(&path, Transform::IDENTITY, FillRule::EvenOdd, |paint| {
            paint.draw(&DrawCommand::Fill {
                area: rect,
                transform: Transform::IDENTITY,
                quad: None,
                color: crate::types::Color::rgb(0, 0, 0),
                radius: Fixed::ZERO,
                opa: 255,
            });
        });
        assert_eq!(paint.error(), Some(RenderError::BackendFailure));
    });

    assert_eq!(allocations, 0);
    assert!(!renderer.pushed);
    assert_eq!(renderer.pops, 1);
    assert_eq!(renderer.fills, 1);
}
#[test]
fn raw_clip_commands_are_rejected_by_the_paint_context() {
    #[derive(Default)]
    struct CountingRenderer {
        submissions: usize,
    }

    impl Renderer for CountingRenderer {
        type TargetState = ();

        fn route(
            &self,
            _: &::mirui::render::DrawRequest<'_, '_>,
        ) -> Result<::mirui::render::RenderRoute, ::mirui::render::RenderError> {
            Ok(::mirui::render::RenderRoute::Native)
        }

        fn submit(&mut self, _: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            self.submissions += 1;
            Ok(())
        }

        fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
            Ok(())
        }
    }

    let style = Style::default();
    let rect = Rect::new(0, 0, 8, 8);
    let path = Path::from_static(&[]);
    let push = DrawCommand::PushClip {
        path: &path,
        transform: Transform::IDENTITY,
        fill_rule: FillRule::EvenOdd,
    };
    let pop = DrawCommand::PopClip;

    for command in [&push, &pop] {
        let mut renderer = CountingRenderer::default();
        let mut paint = PaintCtx::new(
            &mut renderer,
            &style,
            &rect,
            &rect,
            Transform::IDENTITY,
            None,
            WidgetState::Enabled,
        );
        paint.draw(command);
        assert_eq!(paint.error(), Some(RenderError::InvalidScope));
        assert_eq!(renderer.submissions, 0);
    }
}
#[test]
fn source_pixels_borrow_texture_and_latch_errors_before_draw() {
    struct DrawCounter(usize);
    impl Renderer for DrawCounter {
        type TargetState = ();

        fn route(
            &self,
            _: &::mirui::render::DrawRequest<'_, '_>,
        ) -> Result<::mirui::render::RenderRoute, ::mirui::render::RenderError> {
            Ok(::mirui::render::RenderRoute::Native)
        }

        fn submit(&mut self, _: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            self.0 += 1;
            Ok(())
        }
        fn flush(&mut self) -> Result<(), RenderError> {
            Ok(())
        }
    }
    let bytes = [0u8; 16];
    let source =
        Texture::from_ref(&bytes, 2, 2, crate::render::texture::ColorFormat::RGBA8888).unwrap();
    let mut invalid =
        Texture::from_ref(&bytes, 2, 2, crate::render::texture::ColorFormat::RGBA8888).unwrap();
    invalid.stride = 32;
    let style = Style::default();
    let rect = Rect::new(0, 0, 2, 2);
    let command = DrawCommand::Fill {
        area: rect,
        transform: Transform::IDENTITY,
        quad: None,
        color: crate::types::Color::rgb(10, 20, 30),
        radius: Fixed::ZERO,
        opa: 255,
    };
    let mut renderer = DrawCounter(0);
    let mut paint = PaintCtx::new(
        &mut renderer,
        &style,
        &rect,
        &rect,
        Transform::IDENTITY,
        None,
        WidgetState::Enabled,
    );
    assert_eq!(
        tracked_allocations(|| {
            let pixels = paint.read_pixels(&source).unwrap();
            paint.draw(&command);
            assert_eq!(pixels.bytes().as_ptr(), bytes.as_ptr());
            assert_eq!(paint.error(), None);
            assert!(paint.read_pixels(&invalid).is_none());
            assert_eq!(paint.error(), Some(RenderError::InvalidTexture));
            paint.fail(RenderError::BackendFailure);
            assert!(paint.read_pixels(&source).is_none());
            paint.draw(&command);
            assert_eq!(paint.error(), Some(RenderError::InvalidTexture));
        }),
        0
    );
    assert_eq!(renderer.0, 1);
}
#[test]
fn readback_is_prepared_and_latches_failures() {
    #[derive(Clone, Copy)]
    enum Outcome {
        PrepareFailure,
        SampleFailure,
        Empty,
    }

    struct ReadbackRenderer {
        outcome: Outcome,
        samples: Cell<usize>,
    }

    impl Renderer for ReadbackRenderer {
        type TargetState = ();

        fn route(
            &self,
            _: &::mirui::render::DrawRequest<'_, '_>,
        ) -> Result<::mirui::render::RenderRoute, ::mirui::render::RenderError> {
            Ok(::mirui::render::RenderRoute::Native)
        }

        fn submit(&mut self, _: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            Ok(())
        }

        fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
            Ok(())
        }

        fn prepare_readback(&mut self, _: &Rect) -> Result<(), RenderError> {
            match self.outcome {
                Outcome::PrepareFailure => Err(RenderError::BackendFailure),
                Outcome::SampleFailure | Outcome::Empty => Ok(()),
            }
        }

        fn sample_target_region(&self, _: &Rect) -> Result<Option<Texture<'static>>, RenderError> {
            self.samples.set(self.samples.get() + 1);
            match self.outcome {
                Outcome::PrepareFailure | Outcome::SampleFailure => {
                    Err(RenderError::InvalidTexture)
                }
                Outcome::Empty => Ok(None),
            }
        }
    }

    let style = Style::default();
    let rect = Rect::new(0, 0, 8, 8);
    for (outcome, error, samples) in [
        (
            Outcome::PrepareFailure,
            Some(RenderError::BackendFailure),
            0,
        ),
        (Outcome::SampleFailure, Some(RenderError::InvalidTexture), 1),
        (Outcome::Empty, None, 1),
    ] {
        let mut renderer = ReadbackRenderer {
            outcome,
            samples: Cell::new(0),
        };
        let mut paint = PaintCtx::new(
            &mut renderer,
            &style,
            &rect,
            &rect,
            Transform::IDENTITY,
            None,
            WidgetState::Enabled,
        );

        assert!(paint.sample_target_region(rect).is_none());
        assert_eq!(paint.error(), error);
        assert_eq!(renderer.samples.get(), samples);
    }
}
#[test]
fn identified_text_submission_latches_failure_and_honors_the_context_clip() {
    #[derive(Default)]
    struct TextRenderer {
        draws: usize,
        text_runs: usize,
    }

    impl Renderer for TextRenderer {
        type TargetState = ();

        fn route(
            &self,
            _: &::mirui::render::DrawRequest<'_, '_>,
        ) -> Result<::mirui::render::RenderRoute, ::mirui::render::RenderError> {
            Ok(::mirui::render::RenderRoute::Native)
        }

        fn submit(&mut self, _: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            self.draws += 1;
            Ok(())
        }

        fn submit_text_run(
            &mut self,
            _: &::mirui::render::PreparedDraw<'_>,
            _: TextRunIdentity,
        ) -> Result<(), RenderError> {
            self.text_runs += 1;
            Err(RenderError::TextLayout)
        }

        fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
            Ok(())
        }
    }

    let style = Style::default();
    let rect = Rect::new(0, 0, 8, 8);
    let command = DrawCommand::Fill {
        area: rect,
        transform: Transform::IDENTITY,
        quad: None,
        color: crate::types::Color::rgb(0, 0, 0),
        radius: Fixed::ZERO,
        opa: 255,
    };
    let identity = TextRunIdentity {
        entity: Entity {
            id: 1,
            generation: 0,
        },
        run_index: 0,
    };
    let mut renderer = TextRenderer::default();
    let mut paint = PaintCtx::new(
        &mut renderer,
        &style,
        &rect,
        &rect,
        Transform::IDENTITY,
        None,
        WidgetState::Enabled,
    );

    paint.draw_text_run(&command, Rect::new(20, 20, 4, 4), identity);
    assert_eq!(paint.error(), None);
    paint.draw_text_run(&command, rect, identity);
    paint.draw(&command);
    assert_eq!(paint.error(), Some(RenderError::TextLayout));
    assert_eq!(renderer.text_runs, 1);
    assert_eq!(renderer.draws, 0);
}
#[test]
fn borrowed_scene_replay_retains_render_failure() {
    struct RejectingRenderer;

    impl Renderer for RejectingRenderer {
        type TargetState = ();

        fn submit(&mut self, draw: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            let request = &draw.request();
            self.route(request).map(|_| ())
        }

        fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
            Ok(())
        }
    }

    let style = Style::default();
    let clip = Rect::new(0, 0, 8, 8);
    let mut renderer = RejectingRenderer;
    let mut ctx = PaintCtx::new(
        &mut renderer,
        &style,
        &clip,
        &clip,
        Transform::default(),
        None,
        WidgetState::Enabled,
    );
    let ops = [crate::render::scene::SceneOp::FillRect {
        area: clip,
        transform: Transform::default(),
        quad: None,
        color: crate::types::Color::rgb(20, 30, 40),
        radius: crate::types::Fixed::ZERO,
        opa: 255,
    }];
    ctx.replay(
        &ops,
        &crate::render::scene::resolver::SliceResolver::new(&[], &[]),
    );
    assert_eq!(
        ctx.error(),
        Some(RenderError::Unsupported(
            crate::render::renderer::RenderFeature::AffineGeometry
        ))
    );
}
#[test]
fn transformed_scene_replay_composes_one_root_transform() {
    #[derive(Default)]
    struct CapturingRenderer {
        transform: Option<Transform>,
    }

    impl Renderer for CapturingRenderer {
        type TargetState = ();

        fn route(
            &self,
            _: &DrawRequest<'_, '_>,
        ) -> Result<crate::render::renderer::RenderRoute, RenderError> {
            Ok(crate::render::renderer::RenderRoute::Native)
        }

        fn submit(&mut self, draw: &::mirui::render::PreparedDraw<'_>) -> Result<(), RenderError> {
            let request = &draw.request();
            self.transform = Some(request.command.transform());
            Ok(())
        }

        fn flush(&mut self) -> Result<(), ::mirui::render::RenderError> {
            Ok(())
        }
    }

    let style = Style::default();
    let clip = Rect::new(0, 0, 64, 64);
    let ops = [crate::render::scene::SceneOp::FillRect {
        area: Rect::new(0, 0, 8, 8),
        transform: Transform::translate(Fixed::from_int(2), Fixed::from_int(3)),
        quad: None,
        color: crate::types::Color::rgb(255, 255, 255),
        radius: Fixed::ZERO,
        opa: 255,
    }];
    let root = Transform::scale(Fixed::from_int(2), Fixed::from_int(2));
    let mut renderer = CapturingRenderer::default();
    let mut rgba = [];
    let mut ctx = PaintCtx::new(
        &mut renderer,
        &style,
        &clip,
        &clip,
        Transform::IDENTITY,
        None,
        WidgetState::Enabled,
    );

    ctx.replay_transformed_with_rgba(
        &ops,
        &crate::render::scene::resolver::SliceResolver::new(&[], &[]),
        root,
        &mut rgba,
    );

    let expected = Some(root.compose(&Transform::translate(
        Fixed::from_int(2),
        Fixed::from_int(3),
    )));
    assert_eq!(renderer.transform, expected);

    // `replay_transformed` applies the same root transform with zero allocations.
    renderer.transform = None;
    let resolver = crate::render::scene::resolver::SliceResolver::new(&[], &[]);
    let allocs = tracked_allocations(|| {
        let mut ctx = PaintCtx::new(
            &mut renderer,
            &style,
            &clip,
            &clip,
            Transform::IDENTITY,
            None,
            WidgetState::Enabled,
        );
        ctx.replay_transformed(&ops, &resolver, root);
    });
    assert_eq!(allocs, 0);
    assert_eq!(renderer.transform, expected);
}
/// A view over a dynamic component type paints the entities with a row of
/// it, repaints one when its row of that type changes and not when a row of
/// another type does, stops painting when removed, and a view inserted in
/// its place is painted though the paint order kept its length.
#[test]
fn dynamic_views_follow_their_type_and_can_be_removed() {
    use crate::types::Dimension;
    use crate::ui::Style;
    use std::vec::Vec;

    std::thread_local! {
        static PAINTED: core::cell::RefCell<Vec<(Entity, u64)>> =
            const { core::cell::RefCell::new(Vec::new()) };
    }
    fn render(_: &World, entity: Entity, ctx: &mut PaintCtx<'_>) {
        PAINTED.with(|painted| painted.borrow_mut().push((entity, ctx.view_data())));
    }
    fn painted() -> Vec<(Entity, u64)> {
        PAINTED.with(|painted| core::mem::take(&mut *painted.borrow_mut()))
    }

    let mut app = crate::app::App::headless(32, 32);
    let root = app.spawn_root().id();
    let shape = app.world.register_dynamic_component::<u32>(None);
    let other = app.world.register_dynamic_component::<u32>(None);
    let mut style = Style::default();
    style.layout.width = Dimension::px(16);
    style.layout.height = Dimension::px(16);
    let entity = app.compose(root, |tree| tree.spawn(style));
    assert!(app.world.insert_dynamic(entity, shape, 1_u32));
    assert!(app.world.insert_dynamic(entity, other, 1_u32));
    let view = |data| {
        dynamic_view(
            "Shape",
            shape,
            70,
            render,
            data,
            ViewInvalidation::Visual,
            alloc::boxed::Box::new([]),
            None,
        )
    };
    let first = app
        .world
        .resource_mut::<ViewRegistry>()
        .unwrap()
        .insert(view(7));
    app.render_dirty().unwrap();
    assert_eq!(painted(), [(entity, 7)]);
    app.render_dirty().unwrap();
    assert_eq!(painted(), []);

    *app.world.get_dynamic_mut::<u32>(entity, other).unwrap() = 2;
    app.render_dirty().unwrap();
    assert_eq!(painted(), [], "a row of another type does not repaint");
    *app.world.get_dynamic_mut::<u32>(entity, shape).unwrap() = 2;
    app.render_dirty().unwrap();
    assert_eq!(
        painted(),
        [(entity, 7)],
        "a row of the view's type repaints"
    );

    let removed = ViewRegistry::remove(&mut app.world, first).expect("registered");
    assert_eq!(removed.name(), "Shape");
    assert!(ViewRegistry::remove(&mut app.world, first).is_none());
    assert!(app.world.has::<VisualDirty>(entity), "its entity repaints");
    app.render_dirty().unwrap();
    assert_eq!(painted(), []);
    *app.world.get_dynamic_mut::<u32>(entity, shape).unwrap() = 3;
    app.render_dirty().unwrap();
    assert_eq!(painted(), []);

    let second = app
        .world
        .resource_mut::<ViewRegistry>()
        .unwrap()
        .insert(view(9));
    app.render_dirty().unwrap();
    assert_eq!(painted(), [(entity, 9)]);

    // Swapped between frames for one at another paint position: the paint
    // order keeps its length, and the prepared rows are not reused.
    ViewRegistry::remove(&mut app.world, second).expect("registered");
    app.world
        .resource_mut::<ViewRegistry>()
        .unwrap()
        .insert(dynamic_view(
            "Under",
            shape,
            10,
            render,
            11,
            ViewInvalidation::Visual,
            alloc::boxed::Box::new([]),
            None,
        ));
    app.render_dirty().unwrap();
    assert_eq!(painted(), [(entity, 11)]);
}
#[test]
fn dynamic_views_observe_queries_and_models_and_tear_down_on_remove() {
    use crate::core::reactive::Signal;
    use crate::ui::dirty::VisualDirty;
    use core::cell::RefCell;

    std::thread_local! {
        static PAINTED: RefCell<Vec<Entity>> = const { RefCell::new(Vec::new()) };
        static READ_GLOBAL: Cell<bool> = const { Cell::new(false) };
        static HOLDER_KEY: Cell<Option<crate::ecs::DynComponentId>> = const { Cell::new(None) };
    }

    #[derive(Clone)]
    struct Holder {
        signal: Signal<u32>,
    }

    fn render(_: &World, entity: Entity, ctx: &mut PaintCtx<'_>) {
        PAINTED.with(|p| p.borrow_mut().push(entity));
        ctx.report_query_reads_global(READ_GLOBAL.with(Cell::get));
    }

    fn observe(world: &World, entity: Entity, bindings: &mut ViewObservationBindings) {
        assert_eq!(bindings.view_data(), 42);
        let key = HOLDER_KEY.with(Cell::get).expect("holder key");
        let signal = world.get_dynamic::<Holder>(entity, key).map(|h| &h.signal);
        bindings.watch_signal_value(world, entity, signal);
    }

    fn painted() -> Vec<Entity> {
        PAINTED.with(|p| core::mem::take(&mut *p.borrow_mut()))
    }

    let mut app = crate::app::App::headless(32, 32);
    let root = app
        .spawn_root()
        .direction(crate::prelude::FlexDirection::Row)
        .id();
    let holder = app.world.register_dynamic_component::<Holder>(None);
    let target = app.world.register_dynamic_component::<u32>(None);
    let other = app.world.register_dynamic_component::<u32>(None);
    HOLDER_KEY.with(|k| k.set(Some(holder)));

    let sig_a = Signal::new(0u32);
    let sig_b = Signal::new(0u32);
    let mut style = Style::default();
    style.layout.width = crate::types::Dimension::px(8);
    style.layout.height = crate::types::Dimension::px(8);
    let (a, b) = app.compose(root, |tree| (tree.spawn(style.clone()), tree.spawn(style)));
    assert!(app.world.insert_dynamic(
        a,
        holder,
        Holder {
            signal: sig_a.clone()
        }
    ));
    assert!(app.world.insert_dynamic(
        b,
        holder,
        Holder {
            signal: sig_b.clone()
        }
    ));
    assert!(app.world.insert_dynamic(a, target, 1u32));
    assert!(app.world.insert_dynamic(b, target, 1u32));
    assert!(app.world.insert_dynamic(a, other, 1u32));

    let reg = app
        .world
        .resource_mut::<ViewRegistry>()
        .unwrap()
        .insert(dynamic_view(
            "Observed",
            holder,
            70,
            render,
            42,
            ViewInvalidation::Visual,
            alloc::boxed::Box::new([ComponentKey::Dynamic(target)]),
            Some((observe, 1)),
        ));

    // Initial paint with local query scope.
    READ_GLOBAL.with(|g| g.set(false));
    app.render_dirty().unwrap();
    assert_eq!(painted().len(), 2);

    // Signal change on `sig_a` repaints only `a`.
    sig_a.set(1);
    crate::ui::flush_bindings(&mut app.world);
    assert!(app.world.has::<VisualDirty>(a));
    assert!(!app.world.has::<VisualDirty>(b));
    app.render_dirty().unwrap();
    assert_eq!(painted(), [a]);

    // Unrelated dynamic component repaints neither.
    *app.world.get_dynamic_mut::<u32>(a, other).unwrap() = 2;
    app.render_dirty().unwrap();
    assert_eq!(painted(), []);

    // Local query dependency change on `a` repaints only `a`.
    *app.world.get_dynamic_mut::<u32>(a, target).unwrap() = 2;
    app.render_dirty().unwrap();
    assert_eq!(painted(), [a]);

    // Switching paint to global widens the view's query scope; a change on `b`
    // now invalidates both `a` and `b`.
    READ_GLOBAL.with(|g| g.set(true));
    *app.world.get_dynamic_mut::<u32>(a, target).unwrap() = 3;
    app.render_dirty().unwrap();
    assert_eq!(painted(), [a]);
    *app.world.get_dynamic_mut::<u32>(b, target).unwrap() = 2;
    app.render_dirty().unwrap();
    let mut got = painted();
    got.sort_by_key(|e| e.id);
    let mut expected = alloc::vec![a, b];
    expected.sort_by_key(|e| e.id);
    assert_eq!(got, expected);

    // Removing the dynamic view tears down its observation bindings.
    assert!(ViewRegistry::remove(&mut app.world, reg).is_some());
    assert!(app.world.has::<VisualDirty>(a));
    app.render_dirty().unwrap();
    assert_eq!(painted(), []);
    sig_a.set(2);
    sig_b.set(2);
    crate::ui::flush_bindings(&mut app.world);
    assert!(!app.world.has::<VisualDirty>(a));
    assert!(!app.world.has::<VisualDirty>(b));
    HOLDER_KEY.with(|k| k.set(None));
}
#[test]
fn rejected_scroll_insertions_leave_input_and_scheduler_untouched() {
    use crate::ecs::{CommandCapacity, commands::CommandQueue};
    use crate::input::event::scroll::{
        ScrollDragState, ScrollMotion, ScrollOffset, scroll_inertia_system,
    };
    let mut app = crate::app::App::headless(64, 40);
    let node = app.spawn_root().id();
    let initial = app.systems.iter().count();
    let mut queue =
        CommandQueue::bounded(CommandCapacity::new().insert::<ScrollOffset>(1)).unwrap();
    let mut rejected = queue.begin();
    rejected.commands().insert(node, ScrollOffset::default());
    rejected.commands().insert(node, ScrollOffset::default());
    assert!(rejected.finish(&mut app.world).is_err());
    app.tick();
    assert_eq!(app.systems.iter().count(), initial);
    assert!(app.world.resource::<ScrollMotion>().is_none());

    let mut batch = queue.begin();
    batch.commands().insert(node, ScrollOffset::default());
    assert!(app.world.resource::<ScrollDragState>().is_none());
    batch.finish(&mut app.world).unwrap();
    assert!(app.world.resource::<ScrollDragState>().is_some());
    assert!(app.world.resource::<ScrollMotion>().is_some());
    app.tick();
    assert_eq!(
        app.systems
            .iter()
            .filter(|s| s.name == scroll_inertia_system::system().name)
            .count(),
        1
    );
}
#[test]
fn deferred_components_install_their_view_only_on_commit() {
    use crate::ecs::{CommandCapacity, commands::CommandQueue};
    use crate::ui::widgets::Checkbox;
    let mut app = crate::app::App::headless(64, 40);
    let node = app.spawn_root().id();
    let installed = |world: &World| {
        world
            .resource::<ViewRegistry>()
            .unwrap()
            .iter()
            .filter(|view| view.name() == "Checkbox")
            .count()
    };
    let mut queue = CommandQueue::bounded(CommandCapacity::new().insert::<Checkbox>(1)).unwrap();
    let mut rejected = queue.begin();
    rejected.commands().insert(node, Checkbox::default());
    rejected.commands().insert(node, Checkbox::default());
    assert!(rejected.finish(&mut app.world).is_err());
    assert_eq!(installed(&app.world), 0);
    let mut batch = queue.begin();
    batch.commands().insert(node, Checkbox::default());
    assert_eq!(installed(&app.world), 0);
    batch.finish(&mut app.world).unwrap();
    assert_eq!(installed(&app.world), 1);
    assert!(app.world.has::<Checkbox>(node));
}
#[test]
fn layout_updates_run_in_order_even_if_the_first_changes_geometry() {
    let mut app = crate::app::App::headless(8, 8);
    app.add_resource(Vec::<u8>::new());
    app.with_widget(
        make_view("first", 50).with_layout_update::<crate::ui::Style>(|world| {
            world.resource_mut::<Vec<u8>>().unwrap().push(1);
            true
        }),
    );
    app.with_widget(
        make_view("second", 50).with_layout_update::<crate::ui::Style>(|world| {
            world.resource_mut::<Vec<u8>>().unwrap().push(2);
            false
        }),
    );
    app.spawn_root().id();
    assert!(ViewRegistry::has_layout_updates(&app.world));
    assert!(ViewRegistry::update_layout(&mut app.world));
    assert_eq!(app.world.resource::<Vec<u8>>().unwrap(), &[1, 2]);
}

#[crate::component]
struct CustomBadge {
    label: &'static str,
    extra_pad: Fixed,
}

#[crate::view(component = CustomBadge, name = "CustomBadge")]
fn custom_badge_render(_badge: component!(), _paint: paint!()) {}

#[test]
fn public_with_intrinsic_size_measures_custom_leaf_and_updates_on_mutation() {
    use crate::ui::ComputedRect;

    let mut app = crate::app::App::headless(320, 120);
    app.with_widget(
        custom_badge_render::view().with_intrinsic_size::<CustomBadge>(
            |badge, ctx| {
                let text_w = ctx.measure_text(badge.label);
                let h = ctx.line_height() + Fixed::from_int(8);
                Some((text_w + badge.extra_pad * Fixed::from_int(2), h))
            },
            true,
        ),
    );

    let root = app
        .spawn_root()
        .align(crate::ui::layout::AlignItems::FlexStart)
        .id();
    let badge = crate::ui::UiScope::new(&mut app.world, root).spawn((
        crate::ui::widgets::builtin::View::build(),
        CustomBadge {
            label: "OK",
            extra_pad: Fixed::from_int(6),
        },
    ));
    let fixed_badge = crate::ui::UiScope::new(&mut app.world, root).spawn((
        crate::ui::widgets::builtin::View::build().style(crate::ui::Style {
            layout: crate::ui::layout::LayoutStyle {
                width: crate::types::Dimension::px(150),
                height: crate::types::Dimension::px(40),
                ..Default::default()
            },
            ..Default::default()
        }),
        CustomBadge {
            label: "OK",
            extra_pad: Fixed::from_int(6),
        },
    ));
    app.step();

    let r1 = app.world.get::<ComputedRect>(badge).unwrap().0;
    assert!(
        r1.w > Fixed::from_int(12),
        "expected measured width > 12, got {:?}",
        r1.w
    );
    assert!(
        r1.h >= Fixed::from_int(16),
        "expected measured height >= 16, got {:?}",
        r1.h
    );

    // Explicit width/height override intrinsic sizing.
    let rf = app.world.get::<ComputedRect>(fixed_badge).unwrap().0;
    assert_eq!(rf.w, Fixed::from_int(150));
    assert_eq!(rf.h, Fixed::from_int(40));

    // Mutating the component automatically invalidates layout and grows ComputedRect.w.
    app.world.get_mut::<CustomBadge>(badge).unwrap().label = "Longer Label Text";
    app.step();
    let r2 = app.world.get::<ComputedRect>(badge).unwrap().0;
    assert!(
        r2.w > r1.w + Fixed::from_int(40),
        "mutating CustomBadge must recompute intrinsic width: {:?} -> {:?}",
        r1.w,
        r2.w
    );
}
