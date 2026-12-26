//! A page selected by application state, without a navigation history.

use core::any::TypeId;

use crate::ecs::{Entity, World};
use crate::input::event::contract::{Event, EventKey, WidgetConstruction, WidgetSource};
use crate::input::event::runtime::ConstructionProvider;
use crate::ui::widgets::navigation::{PageTransition, mount, transition};

/// Displays the page selected by `page`. Equal values retain the mounted subtree.
///
/// `None` selects no page. The DSL converts a route value into `Some(route)` through its ordinary field conversion. Install one `CreatePage` callback and register [`view`] for the route type.
#[crate::component]
pub struct PageView<R: Clone + PartialEq + 'static> {
    pub page: Option<R>,
    pub transition: PageTransition,
}

impl<R: Clone + PartialEq + 'static> Default for PageView<R> {
    fn default() -> Self {
        Self {
            page: None,
            transition: PageTransition::None,
        }
    }
}

impl<R: Clone + PartialEq + 'static> PageView<R> {
    #[allow(non_upper_case_globals)]
    pub const CreatePage: EventKey<CreatePage<R>> = CreatePage::<R>::EVENT;

    pub fn new(page: R) -> Self {
        Self {
            page: Some(page),
            ..Self::default()
        }
    }
}

/// Constructs one page root beneath the supplied composition scope.
pub struct CreatePage<R: Clone + PartialEq + 'static> {
    route: R,
}

impl<R: Clone + PartialEq + 'static> CreatePage<R> {
    pub fn route(&self) -> &R {
        &self.route
    }
}

impl<R: Clone + PartialEq + 'static> Event for CreatePage<R> {
    type Route = WidgetConstruction;
    type Source = WidgetSource<PageView<R>>;
    type Options = ();
}

struct Selection<R: Clone + PartialEq + 'static> {
    page: Option<R>,
    generation: u64,
    provider: Option<ConstructionProvider<CreatePage<R>>>,
}

impl<R: Clone + PartialEq + 'static> Selection<R> {
    fn read(world: &World, entity: Entity) -> Option<Self> {
        Some(Self {
            page: world.get::<PageView<R>>(entity)?.page.clone(),
            generation: world.component_generation(entity, TypeId::of::<PageView<R>>())?,
            provider: world
                .get::<ConstructionProvider<CreatePage<R>>>(entity)
                .cloned(),
        })
    }

    fn matches(&self, world: &World, entity: Entity) -> bool {
        self.binding_matches(world, entity)
            && world
                .get::<PageView<R>>(entity)
                .is_some_and(|view| view.page == self.page)
    }

    fn binding_matches(&self, world: &World, entity: Entity) -> bool {
        if world.component_generation(entity, TypeId::of::<PageView<R>>()) != Some(self.generation)
        {
            return false;
        }
        match (
            &self.provider,
            world.get::<ConstructionProvider<CreatePage<R>>>(entity),
        ) {
            (Some(left), Some(right)) => left.same_instance(right),
            (None, None) => true,
            _ => false,
        }
    }
}

struct PageState<R: Clone + PartialEq + 'static> {
    attempted: Selection<R>,
    mounted: Option<Entity>,
    displayed: Option<R>,
    departing: Option<(R, Entity)>,
}
impl<R: Clone + PartialEq + 'static> crate::ecs::Component for PageState<R> {}

fn animate_selection<R: Clone + PartialEq + 'static>(world: &mut World, entity: Entity) -> bool {
    let Some(state) = world.get::<PageState<R>>(entity) else {
        return false;
    };
    let target = if state.attempted.binding_matches(world, entity) {
        let page = &world.get::<PageView<R>>(entity).unwrap().page;
        if page == &state.displayed {
            state.mounted
        } else {
            state.departing.as_ref().and_then(|(route, page_entity)| {
                (page.as_ref() == Some(route)).then_some(*page_entity)
            })
        }
    } else {
        None
    };
    let changed = transition::redirect(world, entity, target);
    let Some((winner, loser)) = transition::finish(world, entity) else {
        return changed;
    };
    let state = world.get_mut::<PageState<R>>(entity).unwrap();
    if state.mounted != Some(winner) {
        state.displayed = state.departing.take().map(|(route, _)| route);
        state.mounted = Some(winner);
        state.attempted.page = state.displayed.clone();
    }
    state.departing = None;
    if mount::attached(world, entity, winner) {
        mount::reveal(world, winner);
    }
    mount::discard(world, entity, loser);
    if world.is_alive(entity) {
        world.invalidate(entity);
    }
    true
}

fn reconcile<R: Clone + PartialEq + 'static>(world: &mut World, entity: Entity) -> bool {
    if crate::ui::branch::is_hidden_in_tree(world, entity)
        || !crate::ui::retained::enabled(world, entity)
    {
        return false;
    }
    if transition::running(world, entity).is_some() {
        return animate_selection::<R>(world, entity);
    }
    if world.get::<PageState<R>>(entity).is_some_and(|state| {
        state.attempted.matches(world, entity)
            && state
                .mounted
                .is_none_or(|page| mount::attached(world, entity, page))
    }) {
        return false;
    }
    let Some(selection) = Selection::<R>::read(world, entity) else {
        return false;
    };
    let request = selection.page.clone().map(|route| CreatePage { route });
    let provider = selection.provider.clone();
    let previous = world
        .get::<PageState<R>>(entity)
        .and_then(|state| state.mounted)
        .filter(|&page| mount::attached(world, entity, page));
    let previous_route = world
        .get::<PageState<R>>(entity)
        .and_then(|state| state.displayed.clone());
    world.insert(
        entity,
        PageState {
            attempted: selection,
            mounted: previous,
            displayed: previous_route.clone(),
            departing: None,
        },
    );

    let next = if let Some(request) = request {
        let Some(provider) = provider else {
            crate::warn!("PageView has no CreatePage callback");
            return true;
        };
        let Some(page) = mount::create(world, entity, &provider, &request) else {
            crate::warn!("PageView could not construct its selected page");
            return true;
        };
        Some(page)
    } else {
        None
    };
    crate::ui::flush_bindings(world);
    if !world
        .get::<PageState<R>>(entity)
        .is_some_and(|state| state.attempted.matches(world, entity))
    {
        if let Some(page) = next {
            mount::discard(world, entity, page);
        }
        return true;
    }

    let config = world.get::<PageView<R>>(entity).unwrap().transition;
    let state = world.get_mut::<PageState<R>>(entity).unwrap();
    state.mounted = next;
    state.displayed = state.attempted.page.clone();
    state.departing = previous_route.zip(previous);
    if let (Some(previous), Some(next)) = (previous, next)
        && transition::begin(world, entity, previous, next, config, true)
    {
        return true;
    }
    world.get_mut::<PageState<R>>(entity).unwrap().departing = None;
    if let Some(page) = next {
        mount::reveal(world, page);
    }
    if let Some(page) = previous {
        mount::discard(world, entity, page);
    }
    if world.is_alive(entity) {
        world.invalidate(entity);
    }
    true
}

/// Give `entity` a default `PageView<R>`: no page and no transition. The
/// component a `PageView` in `ui!` starts from.
#[mirui::native(
    path = "ui::widgets",
    erased,
    no_panic = "World::insert skips a dead entity"
)]
pub fn insert_page_view<R: Clone + PartialEq + 'static>(world: &mut World, entity: Entity) {
    if world.is_alive(entity) {
        page_view::declaration::<R>().using(view::<R>).ensure(world);
    }
    world.insert(entity, PageView::<R>::default());
}

/// Select `page` on the `PageView<R>` of `entity`; the `page:` value of a
/// `PageView` in `ui!`. A change invalidates the widget.
#[mirui::native(path = "ui::widgets", erased)]
pub fn set_page<R: Clone + PartialEq + 'static>(
    world: &mut World,
    entity: Entity,
    page: Option<R>,
) {
    if world
        .get::<PageView<R>>(entity)
        .is_some_and(|view| view.page != page)
        && let Some(view) = world.get_mut::<PageView<R>>(entity)
    {
        view.page = page;
        world.invalidate(entity);
    }
}

/// Set the `transition:` of the `PageView<R>` of `entity`. A change
/// invalidates the widget.
#[mirui::native(path = "ui::widgets", erased)]
pub fn set_page_transition<R: Clone + PartialEq + 'static>(
    world: &mut World,
    entity: Entity,
    transition: PageTransition,
) {
    if world
        .get::<PageView<R>>(entity)
        .is_some_and(|view| view.transition != transition)
        && let Some(view) = world.get_mut::<PageView<R>>(entity)
    {
        view.transition = transition;
        world.invalidate(entity);
    }
}

/// The setters a `ui!` binding of a page widget calls, chosen by the
/// widget's component type.
#[doc(hidden)]
pub trait PageWidget: crate::ecs::Component {
    /// The type of the `page:` value, for a widget that has one.
    type Route;
    /// Give `entity` the widget's default component.
    fn insert(world: &mut World, entity: Entity);
    fn set_page(world: &mut World, entity: Entity, page: Option<Self::Route>);
    fn set_transition(world: &mut World, entity: Entity, transition: PageTransition);
}

impl<R: Clone + PartialEq + 'static> PageWidget for PageView<R> {
    type Route = R;
    fn insert(world: &mut World, entity: Entity) {
        insert_page_view::<R>(world, entity);
    }
    fn set_page(world: &mut World, entity: Entity, page: Option<R>) {
        set_page::<R>(world, entity, page);
    }
    fn set_transition(world: &mut World, entity: Entity, transition: PageTransition) {
        set_page_transition::<R>(world, entity, transition);
    }
}

impl<R: Clone + 'static> PageWidget for crate::ui::widgets::NavigationStack<R> {
    type Route = core::convert::Infallible;
    fn insert(world: &mut World, entity: Entity) {
        crate::ui::widgets::insert_navigation_stack::<R>(world, entity);
    }
    fn set_page(_: &mut World, _: Entity, _: Option<core::convert::Infallible>) {}
    fn set_transition(world: &mut World, entity: Entity, transition: PageTransition) {
        crate::ui::widgets::set_stack_transition::<R>(world, entity, transition);
    }
}

/// Insert the default component of page widget `C` on `entity` and lend
/// it for the widget's authored fields.
#[doc(hidden)]
pub fn insert_page_widget<C: PageWidget>(world: &mut World, entity: Entity) -> &mut C {
    C::insert(world, entity);
    world
        .get_mut::<C>(entity)
        .expect("a `ui!` widget's entity is alive")
}

/// `page:` of the page widget whose component `kind` names.
#[doc(hidden)]
pub fn set_page_of<C: PageWidget>(
    _kind: core::marker::PhantomData<fn() -> C>,
    entity: Entity,
    page: Option<C::Route>,
) {
    crate::core::reactive::with_world(|world| C::set_page(world, entity, page));
}

/// `transition:` of the page widget whose component `kind` names.
#[doc(hidden)]
pub fn set_transition_of<C: PageWidget>(
    _kind: core::marker::PhantomData<fn() -> C>,
    entity: Entity,
    transition: PageTransition,
) {
    crate::core::reactive::with_world(|world| C::set_transition(world, entity, transition));
}

#[crate::view(component = PageView<R>, name = "PageView", invalidation = Layout)]
fn page_view<R: Clone + PartialEq + 'static>() {}

/// Registers page construction and retirement for a route type.
pub fn view<R: Clone + PartialEq + 'static>() -> crate::ui::view::View {
    page_view::view::<R>()
        .with_reconcile(reconcile::<R>)
        .with_systems(
            const {
                &[crate::ecs::System::new(
                    "page_view_transition",
                    crate::ecs::SystemSlot::Animation.priority(),
                    transition::advance::<PageState<R>>,
                )]
            } as &'static [crate::ecs::System],
        )
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/page_view/tests/mod.rs"]
mod tests;
