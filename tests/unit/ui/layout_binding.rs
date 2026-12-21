use super::*;
use crate::types::{Dimension, Rect, Viewport};
use crate::ui::layout::LayoutStyle;
use crate::ui::{Children, Style, Widget};

#[derive(Default)]
struct Probe {
    calls: usize,
    last: Fixed,
}

fn widget(world: &mut World, width: i32, height: i32) -> Entity {
    let entity = world.spawn_empty();
    world.insert(entity, Widget::default());
    world.insert(
        entity,
        Style {
            layout: LayoutStyle {
                width: Dimension::px(width),
                height: Dimension::px(height),
                ..LayoutStyle::default()
            },
            ..Style::default()
        },
    );
    entity
}

fn record_width(world: &mut World, _: Entity, values: &LayoutValues) -> bool {
    let probe = world.resource_mut::<Probe>().unwrap();
    probe.calls += 1;
    probe.last = values.get(0);
    false
}

#[test]
fn unchanged_layout_does_not_invoke_binding_again() {
    let mut world = World::new();
    world.insert_resource(Probe::default());
    let root = widget(&mut world, 320, 240);
    let target = widget(&mut world, 40, 20);
    world.insert(root, LayoutContainer);
    world.insert(root, Children(vec![target]));
    world.insert(target, Parent(root));
    world.insert(
        target,
        LayoutBinding::from_closure(
            const { &[LayoutDependency::container(LayoutAxis::Width)] },
            record_width,
        ),
    );
    let viewport = Viewport::new(320, 240, Fixed::ONE);

    crate::ui::render_system::try_update_layout(&mut world, root, &viewport).unwrap();
    crate::ui::render_system::try_update_layout(&mut world, root, &viewport).unwrap();
    assert_eq!(world.resource::<Probe>().unwrap().calls, 1);
    assert_eq!(
        world.resource::<Probe>().unwrap().last,
        Fixed::from_int(320)
    );

    world.get_mut::<Style>(root).unwrap().layout.width = Dimension::px(280);
    crate::ui::render_system::try_update_layout(&mut world, root, &viewport).unwrap();
    assert_eq!(world.resource::<Probe>().unwrap().calls, 2);
    assert_eq!(
        world.resource::<Probe>().unwrap().last,
        Fixed::from_int(280)
    );
}

fn size_child(world: &mut World, target: Entity, values: &LayoutValues) -> bool {
    let width = Dimension::Px(values.get(0) / Fixed::from_int(2));
    crate::ui::property::apply_to_world::<crate::ui::property::prop::Width>(world, target, width)
        .changed()
}

#[test]
fn binding_changes_converge_in_the_same_update() {
    let mut world = World::new();
    let root = widget(&mut world, 300, 200);
    let target = widget(&mut world, 20, 20);
    world.insert(root, LayoutContainer);
    world.insert(root, Children(vec![target]));
    world.insert(target, Parent(root));
    world.insert(
        target,
        LayoutBinding::from_closure(
            const { &[LayoutDependency::container(LayoutAxis::Width)] },
            size_child,
        ),
    );

    crate::ui::render_system::try_update_layout(
        &mut world,
        root,
        &Viewport::new(300, 200, Fixed::ONE),
    )
    .unwrap();
    assert_eq!(
        world.get::<ComputedRect>(target).unwrap().0.w,
        Fixed::from_int(150)
    );
}

#[test]
fn dirty_layout_reconciles_bindings_before_rendering() {
    let mut world = World::new();
    let root = widget(&mut world, 300, 200);
    let target = widget(&mut world, 20, 20);
    world.insert(root, LayoutContainer);
    world.insert(root, Children(vec![target]));
    world.insert(target, Parent(root));
    world.insert(
        target,
        LayoutBinding::from_closure(
            const { &[LayoutDependency::container(LayoutAxis::Width)] },
            size_child,
        ),
    );
    world.insert(root, crate::ui::dirty::Dirty);
    world.insert(target, crate::ui::dirty::Dirty);

    let viewport = Viewport::new(300, 200, Fixed::ONE);
    let mut plan = crate::ui::dirty::DirtyRegions::default();
    crate::ui::render_system::try_collect_dirty_regions_into(
        &mut world, root, &viewport, &mut plan,
    )
    .unwrap();

    assert_eq!(
        world.get::<ComputedRect>(target).unwrap().0.w,
        Fixed::from_int(150)
    );
    assert!(!plan.is_empty());
}

fn oscillate(world: &mut World, target: Entity, _: &LayoutValues) -> bool {
    let probe = world.resource_mut::<Probe>().unwrap();
    probe.calls += 1;
    let next = if probe.calls % 2 == 0 { 100 } else { 200 };
    world.get_mut::<Style>(target).unwrap().layout.width = Dimension::px(next);
    true
}

#[test]
fn cyclic_binding_stops_with_a_completed_snapshot() {
    let mut world = World::new();
    world.insert_resource(Probe::default());
    let root = widget(&mut world, 100, 100);
    let mut ids = IdMap::new();
    ids.insert("root", root);
    world.insert_resource(ids);
    world.insert(
        root,
        LayoutBinding::from_closure(
            const { &[LayoutDependency::named("root", LayoutAxis::Width)] },
            oscillate,
        ),
    );

    crate::ui::render_system::try_update_layout(
        &mut world,
        root,
        &Viewport::new(300, 200, Fixed::ONE),
    )
    .unwrap();
    assert_eq!(world.resource::<Probe>().unwrap().calls, 2);
    assert_eq!(
        world.get::<ComputedRect>(root).unwrap().0.w,
        Fixed::from_int(100)
    );
}

#[test]
fn dependency_chain_longer_than_three_passes_converges() {
    let mut world = World::new();
    let root = widget(&mut world, 320, 200);
    let first = widget(&mut world, 20, 20);
    let second = widget(&mut world, 20, 20);
    let third = widget(&mut world, 20, 20);
    let fourth = widget(&mut world, 20, 20);
    world.insert(root, Children(vec![first, second, third, fourth]));
    for child in [first, second, third, fourth] {
        world.insert(child, Parent(root));
    }
    let mut ids = IdMap::new();
    for (name, node) in [
        ("root", root),
        ("first", first),
        ("second", second),
        ("third", third),
    ] {
        ids.insert(name, node);
    }
    world.insert_resource(ids);
    for (target, dependencies) in [
        (
            first,
            const { &[LayoutDependency::named("root", LayoutAxis::Width)] },
        ),
        (
            second,
            const { &[LayoutDependency::named("first", LayoutAxis::Width)] },
        ),
        (
            third,
            const { &[LayoutDependency::named("second", LayoutAxis::Width)] },
        ),
        (
            fourth,
            const { &[LayoutDependency::named("third", LayoutAxis::Width)] },
        ),
    ] {
        world.insert(
            target,
            LayoutBinding::from_closure(dependencies, size_child),
        );
    }

    crate::ui::render_system::try_update_layout(
        &mut world,
        root,
        &Viewport::new(320, 200, Fixed::ONE),
    )
    .unwrap();
    assert_eq!(
        world.get::<ComputedRect>(fourth).unwrap().0.w,
        Fixed::from_int(20)
    );
}

#[test]
fn named_and_nearest_container_sources_resolve_once_available() {
    const DEPENDENCIES: &[LayoutDependency] = &[
        LayoutDependency::container(LayoutAxis::Width),
        LayoutDependency::named("stage", LayoutAxis::Height),
    ];
    let mut world = World::new();
    world.insert_resource(Probe::default());
    world.insert_resource(IdMap::new());
    let root = widget(&mut world, 320, 240);
    let container = widget(&mut world, 180, 120);
    let target = widget(&mut world, 40, 20);
    world.insert(root, Children(vec![container]));
    world.insert(container, Parent(root));
    world.insert(container, Children(vec![target]));
    world.insert(container, LayoutContainer);
    world.insert(target, Parent(container));
    world
        .resource_mut::<IdMap>()
        .unwrap()
        .insert("stage", container);
    world.insert(
        target,
        LayoutBinding::from_closure(DEPENDENCIES, |world, _, values| {
            let probe = world.resource_mut::<Probe>().unwrap();
            probe.calls += 1;
            probe.last = values.get(0) + values.get(1);
            false
        }),
    );

    crate::ui::render_system::try_update_layout(
        &mut world,
        root,
        &Viewport::new(320, 240, Fixed::ONE),
    )
    .unwrap();
    let probe = world.resource::<Probe>().unwrap();
    assert_eq!(probe.calls, 1);
    assert_eq!(probe.last, Fixed::from_int(300));
    assert_eq!(
        world.get::<ComputedRect>(target).unwrap().0,
        Rect::new(0, 0, 40, 20)
    );
}

#[test]
fn named_source_follows_an_explicit_id_rebind() {
    const DEPENDENCIES: &[LayoutDependency] =
        &[LayoutDependency::named("stage", LayoutAxis::Width)];
    let mut world = World::new();
    world.insert_resource(Probe::default());
    world.insert_resource(IdMap::new());
    let root = widget(&mut world, 320, 240);
    let first = widget(&mut world, 120, 20);
    let second = widget(&mut world, 220, 20);
    let target = widget(&mut world, 40, 20);
    world.insert(root, Children(vec![first, second, target]));
    for child in [first, second, target] {
        world.insert(child, Parent(root));
    }
    world
        .resource_mut::<IdMap>()
        .unwrap()
        .insert("stage", first);
    world.insert(
        target,
        LayoutBinding::from_closure(DEPENDENCIES, |world, _, values| {
            world.resource_mut::<Probe>().unwrap().last = values.get(0);
            false
        }),
    );
    let viewport = Viewport::new(320, 240, Fixed::ONE);

    crate::ui::render_system::try_update_layout(&mut world, root, &viewport).unwrap();
    assert_eq!(
        world.resource::<Probe>().unwrap().last,
        Fixed::from_int(120)
    );

    world.resource_mut::<IdMap>().unwrap().remove("stage");
    world
        .resource_mut::<IdMap>()
        .unwrap()
        .insert("stage", second);
    crate::ui::render_system::try_update_layout(&mut world, root, &viewport).unwrap();
    assert_eq!(
        world.resource::<Probe>().unwrap().last,
        Fixed::from_int(220)
    );
}

#[test]
fn nearest_container_source_follows_reparenting() {
    const DEPENDENCIES: &[LayoutDependency] = &[LayoutDependency::container(LayoutAxis::Width)];
    let mut world = World::new();
    world.insert_resource(Probe::default());
    let root = widget(&mut world, 320, 240);
    let first = widget(&mut world, 120, 100);
    let second = widget(&mut world, 220, 100);
    let target = widget(&mut world, 40, 20);
    world.insert(root, Children(vec![first, second]));
    world.insert(first, Parent(root));
    world.insert(second, Parent(root));
    world.insert(first, Children(vec![target]));
    world.insert(second, Children(Vec::new()));
    world.insert(first, LayoutContainer);
    world.insert(second, LayoutContainer);
    world.insert(target, Parent(first));
    world.insert(
        target,
        LayoutBinding::from_closure(DEPENDENCIES, |world, _, values| {
            world.resource_mut::<Probe>().unwrap().last = values.get(0);
            false
        }),
    );
    let viewport = Viewport::new(320, 240, Fixed::ONE);

    crate::ui::render_system::try_update_layout(&mut world, root, &viewport).unwrap();
    assert_eq!(
        world.resource::<Probe>().unwrap().last,
        Fixed::from_int(120)
    );

    world.get_mut::<Children>(first).unwrap().0.clear();
    world.get_mut::<Children>(second).unwrap().0.push(target);
    world.insert(target, Parent(second));
    crate::ui::render_system::try_update_layout(&mut world, root, &viewport).unwrap();
    assert_eq!(
        world.resource::<Probe>().unwrap().last,
        Fixed::from_int(220)
    );
}

#[test]
fn static_binding_keeps_the_common_component_compact() {
    assert!(core::mem::size_of::<LayoutBinding>() <= 96);
}

#[test]
fn dynamic_binding_supports_captured_closure_and_owned_named_id_without_hot_allocs() {
    let mut world = World::new();
    let root = widget(&mut world, 240, 120);
    let child = widget(&mut world, 20, 20);
    world.insert(root, Children(alloc::vec![child]));
    world.insert(child, Parent(root));

    let mut ids = IdMap::new();
    let stage_id = alloc::string::String::from("dynamic_stage");
    ids.insert(stage_id.clone(), root);
    world.insert_resource(ids);

    let calls = alloc::rc::Rc::new(core::cell::Cell::new(0usize));
    let calls_ref = alloc::rc::Rc::clone(&calls);
    let threshold = Fixed::from_int(200);
    world.insert(
        child,
        LayoutBinding::dynamic(
            alloc::vec![LayoutDependency::named_dynamic(stage_id, LayoutAxis::Width)],
            move |world, entity, values| {
                calls_ref.set(calls_ref.get() + 1);
                let target_w = if values.get(0) < threshold {
                    Dimension::px(40)
                } else {
                    Dimension::px(90)
                };
                if let Some(style) = world.get_mut::<Style>(entity)
                    && style.layout.width != target_w
                {
                    style.layout.width = target_w;
                    return true;
                }
                false
            },
        ),
    );

    let wide = Viewport::new(240, 120, Fixed::ONE);
    crate::ui::render_system::try_update_layout(&mut world, root, &wide).unwrap();
    assert_eq!(
        world.get::<Style>(child).unwrap().layout.width,
        Dimension::px(90)
    );
    assert_eq!(calls.get(), 1);

    // Shrink root and verify dynamic closure runs with zero heap allocations.
    world.get_mut::<Style>(root).unwrap().layout.width = Dimension::px(150);
    let narrow = Viewport::new(150, 120, Fixed::ONE);
    let allocs = crate::test_support::tracked_allocations(|| {
        crate::ui::render_system::try_update_layout(&mut world, root, &narrow).unwrap();
    });
    assert_eq!(allocs, 0);
    assert_eq!(
        world.get::<Style>(child).unwrap().layout.width,
        Dimension::px(40)
    );
    assert_eq!(calls.get(), 2);
}

#[test]
fn from_closure_is_zero_alloc_when_non_capturing_and_supports_outer_captures() {
    static DEPS: [LayoutDependency; 1] = [LayoutDependency::container(LayoutAxis::Width)];

    let mut world = World::new();
    let root = widget(&mut world, 240, 120);
    world.insert(root, LayoutContainer);
    let pure_child = widget(&mut world, 20, 20);
    let captured_child = widget(&mut world, 20, 20);
    world.insert(root, Children(alloc::vec![pure_child, captured_child]));
    world.insert(pure_child, Parent(root));
    world.insert(captured_child, Parent(root));

    // Pre-warm LayoutBinding storage so tracked_allocations measures only the closure box.
    world.insert(
        pure_child,
        LayoutBinding::from_closure(&DEPS, |_, _, _| false),
    );
    world.remove::<LayoutBinding>(pure_child);

    let allocs = crate::test_support::tracked_allocations(|| {
        world.insert(
            pure_child,
            LayoutBinding::from_closure(&DEPS, move |world, entity, values| {
                let target_w = if values.get(0) < Fixed::from_int(200) {
                    Dimension::px(32)
                } else {
                    Dimension::px(64)
                };
                if let Some(style) = world.get_mut::<Style>(entity)
                    && style.layout.width != target_w
                {
                    style.layout.width = target_w;
                    return true;
                }
                false
            }),
        );
    });
    assert_eq!(
        allocs, 0,
        "non-capturing LayoutBinding::from_closure must not allocate"
    );

    let max_width = Fixed::from_int(80);
    world.insert(
        captured_child,
        LayoutBinding::from_closure(&DEPS, move |world, entity, values| {
            let clamped = (values.get(0) / 2).min(max_width);
            let target_w = Dimension::Px(clamped);
            if let Some(style) = world.get_mut::<Style>(entity)
                && style.layout.width != target_w
            {
                style.layout.width = target_w;
                return true;
            }
            false
        }),
    );

    let wide = Viewport::new(240, 120, Fixed::ONE);
    crate::ui::render_system::try_update_layout(&mut world, root, &wide).unwrap();
    assert_eq!(
        world.get::<Style>(pure_child).unwrap().layout.width,
        Dimension::px(64)
    );
    assert_eq!(
        world.get::<Style>(captured_child).unwrap().layout.width,
        Dimension::px(80)
    );

    world.get_mut::<Style>(root).unwrap().layout.width = Dimension::px(120);
    let narrow = Viewport::new(120, 120, Fixed::ONE);
    crate::ui::render_system::try_update_layout(&mut world, root, &narrow).unwrap();
    assert_eq!(
        world.get::<Style>(pure_child).unwrap().layout.width,
        Dimension::px(32)
    );
    assert_eq!(
        world.get::<Style>(captured_child).unwrap().layout.width,
        Dimension::px(60)
    );
}
