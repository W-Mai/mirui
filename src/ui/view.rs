//! Widget-kind descriptors and registration.
//!
//! Each [`View`] combines paint, attach, input, observation, and system capabilities.
//! Built-in input hooks and equal-priority paints use catalog order regardless
//! of first use. Explicit registrations retain their relative order.

use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::any::TypeId;
use core::cell::Cell;

use crate::ecs::{ComponentKey, Entity, World};
use crate::render::scratch::PlaneLayout;
use crate::types::{Fixed, Rect};
use crate::ui::outputs::OutputDependency;

mod catalog;
pub(crate) use catalog::attach_component;
mod paint;
mod paint_api;
mod registry;

#[doc(hidden)]
pub use catalog::{BoundView, Declaration, insert_component};
#[doc(hidden)]
pub use paint::__native_derived_PaintCtx;
#[doc(hidden)]
pub use paint::__native_type_PaintCtx;
pub(crate) use paint::FrameRequest;
pub use paint::{BlitOptions, PaintCtx};
#[doc(hidden)]
pub use paint_api::__native_impl_PaintCtx;
pub use paint_api::UNDESCRIBED as PAINT_UNDESCRIBED;
pub use registry::ViewRegistry;

#[cfg(test)]
use crate::{
    render::{
        command::DrawCommand,
        path::Path,
        raster::FillRule,
        renderer::{
            DrawRequest, FallbackRegion, RenderError, RenderFeature, RenderRoute, Renderer,
            TextRunIdentity,
        },
        texture::Texture,
    },
    types::{Point, Transform},
    ui::{
        Style,
        outputs::{relations::OutputRelations, workspace::PaintWorkspace},
        theme::WidgetState,
    },
};
#[cfg(test)]
use core::task::{Context, Poll, Waker};

pub(crate) type ViewRender = fn(world: &World, entity: Entity, ctx: &mut PaintCtx<'_>);

pub(crate) type LeafIntrinsicFn = fn(
    &World,
    Entity,
    &crate::ui::Style,
    &crate::ui::layout::LayoutStyle,
    &mut crate::ui::layout::SnapshotNode,
);

/// Read-only measurement context passed to [`View::with_intrinsic_size`] for
/// external custom leaf widgets (without exposing `World` or layout internals).
pub struct IntrinsicSizeCtx<'a> {
    world: &'a World,
    entity: Entity,
    style: &'a crate::ui::Style,
    layout: &'a crate::ui::layout::LayoutStyle,
}

impl<'a> IntrinsicSizeCtx<'a> {
    /// Authored [`crate::ui::Style`] on this entity.
    #[inline]
    pub const fn style(&self) -> &'a crate::ui::Style {
        self.style
    }

    /// Effective [`crate::ui::layout::LayoutStyle`] on this entity.
    #[inline]
    pub const fn layout(&self) -> &'a crate::ui::layout::LayoutStyle {
        self.layout
    }

    /// Resolved inherited logical line height for this entity.
    pub fn line_height(&self) -> Fixed {
        crate::ui::render_system::resolve_inherited_line_height(self.world, self.entity, self.style)
    }

    /// Resolved inherited explicit pixel font size (`None` when using native/default font size).
    pub fn font_size(&self) -> Option<u16> {
        match crate::ui::widgets::cell_helpers::resolve_inherited_font_size(self.world, self.entity)
        {
            crate::ui::FontSize::Pixels(px) => Some(px.max(1)),
            crate::ui::FontSize::Inherit | crate::ui::FontSize::Native => None,
        }
    }

    /// Measure a single-line string using this entity's inherited font stack,
    /// `FontToken::FALLBACK`, and font size (zero heap allocations).
    pub fn measure_text(&self, text: &str) -> Fixed {
        let lh = self.line_height();
        let is_tui = lh <= Fixed::ONE;
        let stack =
            crate::ui::widgets::cell_helpers::resolve_inherited_font_stack(self.world, self.entity)
                .or(self.style.font_stack.as_ref());
        crate::ui::widgets::cell_helpers::measure_inline_text(
            self.world.resource::<crate::render::font::FontManager>(),
            stack,
            self.font_size(),
            text,
            is_tui,
        )
    }
}

type DynamicLeafIntrinsic = Rc<
    dyn Fn(
        &World,
        Entity,
        &crate::ui::Style,
        &crate::ui::layout::LayoutStyle,
        &mut crate::ui::layout::SnapshotNode,
    ),
>;

#[derive(Clone)]
pub(crate) enum LeafIntrinsicApply {
    Internal(LeafIntrinsicFn),
    Dynamic(DynamicLeafIntrinsic),
}

impl LeafIntrinsicApply {
    #[inline]
    pub(crate) fn invoke(
        &self,
        world: &World,
        entity: Entity,
        style: &crate::ui::Style,
        layout: &crate::ui::layout::LayoutStyle,
        node: &mut crate::ui::layout::SnapshotNode,
    ) {
        match self {
            Self::Internal(f) => f(world, entity, style, layout, node),
            Self::Dynamic(f) => f(world, entity, style, layout, node),
        }
    }
}

#[derive(Clone)]
pub(crate) struct LeafIntrinsicHook {
    pub(crate) component: ComponentKey,
    pub(crate) apply: LeafIntrinsicApply,
    pub(crate) depends_on_font_metrics: bool,
}

pub(crate) type LayoutStyleFn = fn(&World, Entity, &mut crate::ui::layout::LayoutStyle);

#[derive(Clone, Copy)]
pub(crate) struct LayoutStyleHook {
    pub(crate) component: ComponentKey,
    pub(crate) apply: LayoutStyleFn,
}

/// Entity-level hover/capture cursor resolver installed on a widget [`View`].
pub(crate) type CursorResolveFn = fn(
    world: &World,
    entity: Entity,
    is_start: bool,
    enabled: bool,
    pointer_pos: Option<(Fixed, Fixed)>,
) -> Option<crate::surface::CursorIcon>;

/// Global active-drag cursor override (e.g. a dragging divider).
pub(crate) type ActiveCursorFn = fn(world: &World) -> Option<crate::surface::CursorIcon>;

#[derive(Clone, Copy)]
pub(crate) struct CursorHook {
    pub(crate) component: ComponentKey,
    pub(crate) resolve: CursorResolveFn,
}

pub(crate) use generated::ViewObservationBindings;

pub(crate) mod generated {
    use super::*;

    pub fn report_query_reads(
        paint: &mut PaintCtx<'_>,
        scope: &crate::ecs::query::system::QueryReadScope,
    ) {
        paint.query_reads_global = scope.is_global();
    }

    pub struct ViewDescriptor {
        pub name: &'static str,
        pub paint: Option<(u8, ViewRender)>,
        pub paint_phase: PaintPhase,
        pub attach: Option<crate::input::event::view_attach::AttachDefinition>,
        pub input: Option<crate::input::event::view_input::InputFactory>,
        pub observation: Option<(ViewObserve, usize)>,
        pub query_dependencies: &'static [fn() -> TypeId],
        pub systems: &'static [crate::ecs::System],
        pub invalidation: ViewInvalidation,
    }

    pub fn assemble_view<C: crate::ecs::Component>(descriptor: ViewDescriptor) -> View {
        View::from_descriptor(
            descriptor,
            Some(ComponentKey::of::<C>()),
            crate::ui::defaults::outputs::<C>(),
        )
    }

    /// Collects subscriptions for one entity and one View registration.
    pub struct ViewObservationBindings {
        pub(super) subscriptions: Vec<Option<crate::core::reactive::ViewSubscription>>,
        invalidation: crate::core::model::ModelInvalidation,
        subscription_count: usize,
        view_data: u64,
    }

    impl ViewObservationBindings {
        /// The word the observed view was made with by [`super::dynamic_view`]
        /// (0 for any other view).
        #[doc(hidden)]
        pub fn view_data(&self) -> u64 {
            self.view_data
        }

        pub fn watch(
            &mut self,
            subscribe: impl FnOnce(
                crate::core::model::ModelInvalidation,
            ) -> crate::core::model::ModelSubscription,
        ) {
            assert!(
                self.subscriptions.len() < self.subscription_count,
                "View observer exceeded its declared subscription count"
            );
            self.subscriptions
                .push(subscribe(self.invalidation).into_consumer());
        }

        pub(crate) fn watch_signal(
            &mut self,
            signal: Option<&crate::core::reactive::Signal<()>>,
            owner: crate::ecs::world::WorldId,
            entity: Entity,
        ) {
            self.watch_signal_for_owner(signal, owner, entity);
        }

        /// Subscribe to any reactive [`Signal`] as one declared observation
        /// slot, or push an inert slot when `signal` is `None`.
        #[doc(hidden)]
        pub fn watch_signal_value<T: Clone + 'static>(
            &mut self,
            world: &World,
            entity: Entity,
            signal: Option<&crate::core::reactive::Signal<T>>,
        ) {
            self.watch_signal_for_owner(signal, world.id(), entity);
        }

        fn watch_signal_for_owner<T: Clone + 'static>(
            &mut self,
            signal: Option<&crate::core::reactive::Signal<T>>,
            owner: crate::ecs::world::WorldId,
            entity: Entity,
        ) {
            assert!(
                self.subscriptions.len() < self.subscription_count,
                "View observer exceeded its declared subscription count"
            );
            let visual = matches!(
                self.invalidation,
                crate::core::model::ModelInvalidation::Visual
            );
            self.subscriptions
                .push(signal.map(|signal| signal.observe_view(owner, entity, visual)));
        }

        pub(super) fn reset(
            &mut self,
            invalidation: ViewInvalidation,
            subscription_count: usize,
            view_data: u64,
        ) {
            self.subscriptions.clear();
            if self.subscriptions.capacity() < subscription_count {
                self.subscriptions
                    .try_reserve_exact(subscription_count)
                    .expect("View subscription capacity exhausted");
            }
            self.invalidation = match invalidation {
                ViewInvalidation::Visual => crate::core::model::ModelInvalidation::Visual,
                ViewInvalidation::Layout => crate::core::model::ModelInvalidation::Layout,
            };
            self.subscription_count = subscription_count;
            self.view_data = view_data;
        }

        pub(super) fn clear(&mut self) {
            self.subscriptions.clear();
            self.subscription_count = 0;
            self.view_data = 0;
        }

        pub(super) fn assert_complete(&self) {
            assert_eq!(
                self.subscriptions.len(),
                self.subscription_count,
                "View observer did not create its declared subscription count"
            );
        }
    }

    impl Default for ViewObservationBindings {
        fn default() -> Self {
            Self {
                subscriptions: Vec::new(),
                invalidation: crate::core::model::ModelInvalidation::Visual,
                subscription_count: 0,
                view_data: 0,
            }
        }
    }
}

pub(crate) type ViewObserve = fn(&World, Entity, &mut ViewObservationBindings);

/// Dirty scope used for component changes, model notifications, and output dependencies.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewInvalidation {
    #[default]
    Visual,
    Layout,
}

/// When a [`View`]'s paint callback runs relative to its entity's children.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaintPhase {
    /// Paint before the entity's children (default: backgrounds, borders, widget bodies).
    #[default]
    BeforeChildren,
    /// Paint after the entity's children, before `Outline` / focus ring overlays.
    AfterChildren,
}

#[derive(Clone, Copy)]
struct ViewPaint {
    /// Lower runs earlier. Slot reservation: 0..30 pre-bg,
    /// 30..50 explicit-bg widgets, 50 generic Style, 60..80 content
    /// widgets, 80..100 overlays.
    priority: u8,
    phase: PaintPhase,
    render: ViewRender,
    measurement: Option<PaintMeasure>,
}

enum QueryDependencies {
    Static(&'static [fn() -> TypeId]),
    Dynamic(Box<[ComponentKey]>),
}

impl QueryDependencies {
    fn is_empty(&self) -> bool {
        match self {
            Self::Static(deps) => deps.is_empty(),
            Self::Dynamic(deps) => deps.is_empty(),
        }
    }

    fn contains(&self, key: ComponentKey) -> bool {
        match self {
            Self::Static(deps) => deps
                .iter()
                .any(|dependency| ComponentKey::Type(dependency()) == key),
            Self::Dynamic(deps) => deps.contains(&key),
        }
    }

    fn for_each(&self, mut visit: impl FnMut(ComponentKey)) {
        match self {
            Self::Static(deps) => {
                for dependency in *deps {
                    visit(ComponentKey::Type(dependency()));
                }
            }
            Self::Dynamic(deps) => {
                for &dependency in deps.iter() {
                    visit(dependency);
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct SourceGeometry {
    pub(super) plane: PlaneLayout,
    pub(super) layout_rect: Rect,
    pub(super) local_bounds: Rect,
}

#[derive(Clone, Copy)]
pub(super) struct PaintMeasurement {
    pub(super) coverage: super::dirty::PaintCoverage,
    pub(super) workspace: Option<PlaneLayout>,
}

/// Bounds are in logical coordinates. The scale is that of the target
/// receiving the draw, which can differ from the viewport for a capture.
pub(super) type PaintMeasure = fn(
    &World,
    Entity,
    Rect,
    Fixed,
    &dyn Fn(Entity) -> Option<SourceGeometry>,
) -> Option<PaintMeasurement>;

/// Widget-kind descriptor with optional painting and independent behavior hooks.
pub struct View<Systems = &'static [crate::ecs::System]> {
    definition: ViewDefinition,
    systems: Systems,
}

#[derive(Clone, Copy)]
struct LayoutUpdate {
    active: fn(&World) -> bool,
    update: fn(&mut World) -> bool,
}

struct ViewDefinition {
    layout_update: Option<LayoutUpdate>,
    leaf_intrinsic: Option<(LeafIntrinsicApply, bool)>,
    layout_style: Option<LayoutStyleFn>,
    cursor: Option<CursorResolveFn>,
    active_cursor: Option<ActiveCursorFn>,
    font_metric_layout: bool,
    component_layout_invalidation: bool,
    source: Option<fn() -> TypeId>,
    setup: Option<fn(&mut World)>,
    // Built-ins precede explicit additions for equal paint priorities.
    order: usize,
    name: &'static str,
    paint: Option<ViewPaint>,
    auto_attach: Option<crate::input::event::view_attach::Attachment>,
    reconcile: Option<fn(&mut World, Entity) -> bool>,
    prepared_layout: Option<&'static super::prepared_layout::LayoutHook>,
    retire: Option<fn(&mut World, Entity)>,
    /// When set, the walker only invokes `render` on entities that
    /// own a component of this type. `None` runs on every entity
    /// (e.g. the generic Style stage).
    component_filter: Option<ComponentKey>,
    query_dependencies: QueryDependencies,
    query_scope: Cell<QueryScope>,
    output_dependencies: &'static [OutputDependency],
    input: Option<crate::input::event::view_input::SharedInputs>,
    observe: Option<ViewObserve>,
    observation_count: usize,
    invalidation: ViewInvalidation,
    /// Given to `render` as [`PaintCtx::view_data`] and to `observe` as
    /// [`generated::ViewObservationBindings::view_data`].
    data: u64,
    registration_id: Option<u64>,
    component_tracking_ready: bool,
    auto_interaction_feedback: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum QueryScope {
    Unobserved,
    Local,
    Global,
}

impl View {
    fn from_descriptor(
        descriptor: generated::ViewDescriptor,
        component_filter: Option<ComponentKey>,
        output_dependencies: &'static [OutputDependency],
    ) -> Self {
        let paint = descriptor.paint.map(|(priority, render)| ViewPaint {
            priority,
            phase: descriptor.paint_phase,
            render,
            measurement: None,
        });
        let (observe, observation_count) = match descriptor.observation {
            Some((observe, count)) => (Some(observe), count),
            None => (None, 0),
        };
        Self {
            definition: ViewDefinition {
                layout_update: None,
                leaf_intrinsic: None,
                layout_style: None,
                cursor: None,
                active_cursor: None,
                font_metric_layout: false,
                component_layout_invalidation: false,
                source: None,
                setup: None,
                order: usize::MAX,
                name: descriptor.name,
                paint,
                auto_attach: descriptor.attach.map(Into::into),
                reconcile: None,
                prepared_layout: None,
                retire: None,
                component_filter,
                query_dependencies: QueryDependencies::Static(descriptor.query_dependencies),
                query_scope: Cell::new(QueryScope::Unobserved),
                output_dependencies,
                input: descriptor.input.map(|factory| {
                    Rc::new(core::cell::RefCell::new(
                        crate::input::event::view_input::InputState::Pending(factory),
                    ))
                }),
                observe,
                observation_count,
                invalidation: descriptor.invalidation,
                data: 0,
                registration_id: None,
                component_tracking_ready: false,
                auto_interaction_feedback: true,
            },
            systems: descriptor.systems,
        }
    }

    #[cfg(test)]
    pub(crate) fn new(name: &'static str, priority: u8, render: ViewRender) -> Self {
        let mut view = Self::systems_only(name, &[]);
        view.definition.paint = Some(ViewPaint {
            priority,
            phase: PaintPhase::BeforeChildren,
            render,
            measurement: None,
        });
        view
    }

    #[cfg(test)]
    pub(crate) fn systems_only(name: &'static str, systems: &'static [crate::ecs::System]) -> Self {
        Self::from_descriptor(
            generated::ViewDescriptor {
                name,
                paint: None,
                paint_phase: PaintPhase::BeforeChildren,
                attach: None,
                systems,
                query_dependencies: &[],
                input: None,
                observation: None,
                invalidation: ViewInvalidation::Visual,
            },
            None,
            &[],
        )
    }
}

/// Observation hook for [`dynamic_view`].
#[doc(hidden)]
pub type DynamicViewObserveFn = fn(&World, Entity, &mut generated::ViewObservationBindings);

/// A view a program defines at run time over the dynamic component type
/// `component`: it paints each entity that has a row of that type at
/// `priority`, through `render`, which reads `data` back from
/// [`PaintCtx::view_data`] to tell the views it serves apart. A change of
/// `component`, any type in `query_dependencies`, or any model subscription
/// installed by `observation` invalidates the entity as `invalidation` says,
/// as for a native view over its component. It has no systems, attachment,
/// input, reconcile, retire, prepared layout or output dependencies.
#[doc(hidden)]
#[allow(clippy::too_many_arguments)]
pub fn dynamic_view(
    name: &'static str,
    component: crate::ecs::DynComponentId,
    priority: u8,
    render: fn(&World, Entity, &mut PaintCtx<'_>),
    data: u64,
    invalidation: ViewInvalidation,
    query_dependencies: Box<[ComponentKey]>,
    observation: Option<(DynamicViewObserveFn, usize)>,
) -> View {
    let mut view = View::from_descriptor(
        generated::ViewDescriptor {
            name,
            paint: None,
            paint_phase: PaintPhase::BeforeChildren,
            attach: None,
            systems: &[],
            query_dependencies: &[],
            input: None,
            observation,
            invalidation,
        },
        Some(ComponentKey::Dynamic(component)),
        &[],
    );
    view.definition.data = data;
    view.definition.query_dependencies = QueryDependencies::Dynamic(query_dependencies);
    view.definition.paint = Some(ViewPaint {
        priority,
        phase: PaintPhase::BeforeChildren,
        render,
        measurement: None,
    });
    view
}

impl<Systems> View<Systems> {
    // Idempotent setup precedes the first entity attachment. It is independent
    // of the application-supplied systems list, including an empty override.
    pub(crate) fn with_setup(mut self, setup: fn(&mut World)) -> Self {
        self.definition.setup = Some(setup);
        self
    }

    pub(crate) fn setup(&self, world: &mut World) {
        if let Some(setup) = self.definition.setup {
            setup(world);
        }
    }

    pub(crate) fn with_prepared_layout<P: super::prepared_layout::LayoutParticipant + Default>(
        mut self,
    ) -> Self {
        self.definition.prepared_layout =
            Some(&const { super::prepared_layout::LayoutHook::new::<P>() });
        self
    }

    pub(crate) fn with_layout_update<C: crate::ecs::Component>(
        mut self,
        update: fn(&mut World) -> bool,
    ) -> Self {
        self.definition.layout_update = Some(LayoutUpdate {
            active: |world| {
                world
                    .storage::<C>()
                    .is_some_and(|values| !values.is_empty())
            },
            update,
        });
        self
    }

    pub(crate) fn with_leaf_intrinsic(
        mut self,
        apply: LeafIntrinsicFn,
        depends_on_font_metrics: bool,
    ) -> Self {
        self.definition.leaf_intrinsic =
            Some((LeafIntrinsicApply::Internal(apply), depends_on_font_metrics));
        self
    }

    /// Supply a natural border-box `(width, height)` intrinsic size for a custom
    /// leaf widget component `C` when authored with `Dimension::Auto` /
    /// `Dimension::Content`, without exposing `World` or internal layout types.
    ///
    /// Also promotes direct mutations of `C` to layout invalidation so intrinsic
    /// size stays in sync when `C` changes.
    pub fn with_intrinsic_size<C: crate::ecs::Component>(
        mut self,
        measure: impl Fn(&C, &IntrinsicSizeCtx<'_>) -> Option<(Fixed, Fixed)> + 'static,
        depends_on_font_metrics: bool,
    ) -> Self {
        assert_eq!(
            self.definition.component_filter,
            Some(ComponentKey::of::<C>()),
            "View::with_intrinsic_size::<C> must match the View's primary component filter"
        );
        self.definition.leaf_intrinsic = Some((
            LeafIntrinsicApply::Dynamic(Rc::new(move |world, entity, style, layout, node| {
                if node.intrinsic_width().is_some() || node.intrinsic_height().is_some() {
                    return;
                }
                let Some(component) = world.get::<C>(entity) else {
                    return;
                };
                let ctx = IntrinsicSizeCtx {
                    world,
                    entity,
                    style,
                    layout,
                };
                if let Some((w, h)) = measure(component, &ctx) {
                    node.set_intrinsic_size(w.max(Fixed::ZERO), h.max(Fixed::ZERO));
                }
            })),
            depends_on_font_metrics,
        ));
        self.definition.component_layout_invalidation = true;
        self
    }

    pub(crate) const fn with_layout_style(mut self, apply: LayoutStyleFn) -> Self {
        self.definition.layout_style = Some(apply);
        self
    }

    pub(crate) const fn with_cursor(mut self, resolve: CursorResolveFn) -> Self {
        self.definition.cursor = Some(resolve);
        self
    }

    pub(crate) const fn with_active_cursor(mut self, resolve: ActiveCursorFn) -> Self {
        self.definition.active_cursor = Some(resolve);
        self
    }

    pub(crate) const fn with_font_metric_layout(mut self) -> Self {
        self.definition.font_metric_layout = true;
        self
    }

    /// Promote direct insert/mutate/remove of the view's own `component_filter`
    /// to a layout invalidation + geometry revision bump while keeping its
    /// local query dependencies at the view's declared invalidation level.
    pub(crate) const fn with_component_layout_invalidation(mut self) -> Self {
        self.definition.component_layout_invalidation = true;
        self
    }
    pub(crate) fn has_input_hooks(&self) -> bool {
        self.auto_attach().is_some()
            || self.inputs().is_some()
            || self.reconcile().is_some()
            || self.retire().is_some()
    }

    pub(crate) fn with_reconcile(mut self, reconcile: fn(&mut World, Entity) -> bool) -> Self {
        self.definition.reconcile = Some(reconcile);
        self
    }

    /// Opt out of automatic [`crate::ui::InteractionFeedback`] insertion when this View
    /// registers gesture hooks (e.g. multi-line editors whose canvas should not brighten on hover).
    pub(crate) fn without_interaction_feedback(mut self) -> Self {
        self.definition.auto_interaction_feedback = false;
        self
    }

    pub(crate) fn auto_interaction_feedback(&self) -> bool {
        self.definition.auto_interaction_feedback
    }

    pub(crate) fn reconcile(&self) -> Option<fn(&mut World, Entity) -> bool> {
        self.definition.reconcile
    }

    /// Release attached state when its component generation ends. The entity may be dead or already carry the replacement component; the hook must not remove that replacement.
    pub(crate) fn with_retire(mut self, retire: fn(&mut World, Entity)) -> Self {
        self.definition.retire = Some(retire);
        self
    }

    pub(crate) fn retire(&self) -> Option<fn(&mut World, Entity)> {
        self.definition.retire
    }

    pub(crate) fn with_attach(mut self, attach: fn(&mut crate::ui::UiScope<'_>)) -> Self {
        self.definition.auto_attach = Some(
            crate::input::event::view_attach::Attachment::Composition(attach),
        );
        self
    }

    pub(super) const fn with_measurement(mut self, measure: PaintMeasure) -> Self {
        if let Some(paint) = &mut self.definition.paint {
            paint.measurement = Some(measure);
        }
        self
    }

    pub(super) fn measurement(&self) -> Option<PaintMeasure> {
        self.definition
            .paint
            .as_ref()
            .and_then(|paint| paint.measurement)
    }

    pub(super) fn measurement_reusable(&self) -> bool {
        self.definition.component_filter.is_some()
            && self.definition.component_tracking_ready
            && self.definition.query_scope.get() == QueryScope::Local
    }

    /// Replace the systems installed with this widget kind.
    ///
    /// Accepts owned system arrays or borrowed system templates. Systems belong to the App scheduler, not to individual widget entities; hiding or removing an entity does not uninstall them.
    pub fn with_systems<NewSystems>(self, systems: NewSystems) -> View<NewSystems>
    where
        NewSystems: IntoIterator,
        NewSystems::Item: Into<crate::ecs::System>,
    {
        View {
            definition: self.definition,
            systems,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_filter<T: crate::ecs::Component>(mut self) -> Self {
        self.definition.component_filter = Some(ComponentKey::of::<T>());
        self.definition.output_dependencies = crate::ui::defaults::outputs::<T>();
        self
    }

    #[cfg(test)]
    pub(crate) fn with_query_dependencies(
        mut self,
        dependencies: &'static [fn() -> TypeId],
    ) -> Self {
        self.definition.query_dependencies = QueryDependencies::Static(dependencies);
        self
    }

    #[cfg(test)]
    pub(crate) fn with_inputs<I: crate::input::event::view_input::ViewInputs>(
        mut self,
        world: &mut World,
        inputs: I,
    ) -> Self {
        self.definition.input = Some(Rc::new(core::cell::RefCell::new(
            crate::input::event::view_input::InputState::Ready(
                crate::input::event::view_input::prepare_inputs(world, inputs).unwrap(),
            ),
        )));
        self
    }

    pub(crate) const fn with_observation(
        mut self,
        observe: ViewObserve,
        subscription_count: usize,
    ) -> Self {
        self.definition.observe = Some(observe);
        self.definition.observation_count = subscription_count;
        self
    }

    /// Select the dirty scope for this View's component and model dependencies.
    pub const fn with_invalidation(mut self, invalidation: ViewInvalidation) -> Self {
        self.definition.invalidation = invalidation;
        self
    }

    /// Select when this View paints relative to its entity's children.
    pub const fn with_paint_phase(mut self, phase: PaintPhase) -> Self {
        if let Some(paint) = &mut self.definition.paint {
            paint.phase = phase;
        }
        self
    }

    pub(crate) fn observation(&self) -> Option<ViewObserve> {
        self.definition.observe
    }

    #[doc(hidden)]
    pub fn registration_id(&self) -> u64 {
        self.definition
            .registration_id
            .expect("View has not been registered")
    }

    pub fn name(&self) -> &'static str {
        self.definition.name
    }
    /// The paint priority of this View, if it participates in the paint pass.
    pub fn paint_priority(&self) -> Option<u8> {
        self.definition.paint.map(|paint| paint.priority)
    }
    /// The paint phase of this View, if it participates in the paint pass.
    pub fn paint_phase(&self) -> Option<PaintPhase> {
        self.definition.paint.map(|paint| paint.phase)
    }
    /// The primary [`ComponentKey`] filter that activates this View on an entity.
    pub fn component_key(&self) -> Option<ComponentKey> {
        self.definition.component_filter
    }
    pub(crate) fn priority(&self) -> Option<u8> {
        self.definition.paint.map(|paint| paint.priority)
    }
    #[cfg(test)]
    pub(crate) fn render(&self) -> Option<ViewRender> {
        self.definition.paint.map(|paint| paint.render)
    }

    pub(crate) fn paint(&self, world: &World, entity: Entity, ctx: &mut PaintCtx<'_>) {
        let previous = self.definition.query_scope.replace(QueryScope::Global);
        ctx.query_reads_global = true;
        let paint = self
            .definition
            .paint
            .expect("paint order contains a non-paint View");
        let render = paint.render;
        ctx.view_data = self.definition.data;
        // Generated and raw callbacks share this model write boundary.
        crate::core::model::with_model_read_only(|| render(world, entity, ctx));
        if previous != QueryScope::Global && !ctx.query_reads_global && ctx.error().is_none() {
            self.definition.query_scope.set(QueryScope::Local);
        }
    }
    pub(crate) fn auto_attach(&self) -> Option<&crate::input::event::view_attach::Attachment> {
        self.definition.auto_attach.as_ref()
    }
    pub(crate) fn component_filter(&self) -> Option<ComponentKey> {
        self.definition.component_filter
    }
    #[inline]
    pub(crate) fn component_filter_ref(&self) -> Option<&ComponentKey> {
        self.definition.component_filter.as_ref()
    }
    pub(crate) fn inputs(&self) -> Option<&crate::input::event::view_input::SharedInputs> {
        self.definition.input.as_ref()
    }
    pub(crate) fn invalidation(&self) -> ViewInvalidation {
        self.definition.invalidation
    }

    pub(crate) fn install(self, mut sink: impl FnMut(crate::ecs::System)) -> View
    where
        Systems: IntoIterator,
        Systems::Item: Into<crate::ecs::System>,
    {
        for system in self.systems {
            sink(system.into());
        }
        View {
            definition: self.definition,
            systems: &[],
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/ui/view/clip_tests.rs"]
mod clip_tests;
#[cfg(test)]
#[path = "../../tests/unit/ui/view/pending_tests.rs"]
mod pending_tests;
#[cfg(test)]
#[path = "../../tests/unit/ui/view/query_tests.rs"]
mod query_tests;
#[cfg(test)]
#[path = "../../tests/unit/ui/view/tests/mod.rs"]
mod tests;
