//! Layer 1O: Non-rendering core runtime & ECS microbenchmarks (fixed scale across all tiers).
//!
//! Because entity/node counts are identical across `Compact`, `Embedded`, and `Rich`,
//! the `Core & ECS` pillar is directly comparable across every CPU architecture.

use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::Cell;
use core::hint::black_box;

use mirui::anim::{Spring, SpringConfig};
use mirui::app::App;
use mirui::core::reactive::{Computed, Effect, Signal};
use mirui::ecs::{Component, Entity, MonoClock, SystemScheduler, World};
use mirui::input::event::contract::{EntityNotification, EntitySource, Event};
use mirui::prelude::*;
use mirui::ui::{Children, Parent};
use mirui_macros::{event, model, system, timer, ui};

use crate::metrics::{BenchReport, MemoryProfiler, ThroughputMetric};
use crate::profile::{BenchProfile, find_spec};
use crate::runner::run_micro_batches;

// --- Fixed cross-platform scales (fit comfortably in ESP32-C3 ~16 KiB heap) ---
const ITER_ENTITIES: usize = 200;
const CHURN_ENTITIES: usize = 64;
const SPRING_COUNT: usize = 64;

#[derive(Clone, Copy)]
struct Pos {
    x: i32,
    y: i32,
}
impl Component for Pos {}

#[derive(Clone, Copy)]
struct Vel {
    dx: i32,
    dy: i32,
}
impl Component for Vel {}

#[derive(Clone, Copy)]
struct ActiveFlag;
impl Component for ActiveFlag {}

struct TickCounter(u32);

#[system]
fn step_ecs_movers(
    tick: res!(TickCounter),
    movers: query!(Entity, mut Pos, Vel),
    commands: commands!(),
) {
    let t = tick.0 as i32;
    let mut checksum = 0i32;
    for (entity, mut pos, vel) in movers {
        pos.x = pos.x.wrapping_add(vel.dx);
        pos.y = pos.y.wrapping_add(vel.dy);
        checksum = checksum.wrapping_add(pos.x ^ pos.y);
        if ((pos.x ^ t) & 0x1F) == 0 {
            commands.insert(entity, ActiveFlag);
        }
    }
    black_box(checksum);
}

#[system]
fn reduce_ecs_active(tick: res!(mut TickCounter), active: query!(Pos, ActiveFlag)) {
    let mut checksum = 0i32;
    for (pos, _flag) in active {
        checksum = checksum.wrapping_add(pos.x);
    }
    black_box(checksum);
    tick.0 = tick.0.wrapping_add(1);
}

/// `core_ecs_iter_mutate`: 200 entities multi-component query iteration, in-place mutation,
/// and conditional deferred command insert/remove.
pub fn run_ecs_iter_mutate(
    profile: BenchProfile,
    memory_profiler: Option<&'static dyn MemoryProfiler>,
) -> BenchReport {
    let spec = find_spec("core_ecs_iter_mutate").expect("spec");

    // @bench-snippet:start core_ecs_iter_mutate
    let mut world = World::new();
    world.insert_resource(TickCounter(0));
    for i in 0..ITER_ENTITIES {
        let e = world.spawn(Pos {
            x: (i as i32) * 3,
            y: (i as i32) * 5,
        });
        world.insert(
            e,
            Vel {
                dx: (i as i32 & 7) - 3,
                dy: ((i as i32 >> 1) & 7) - 3,
            },
        );
        if i % 4 == 0 {
            world.insert(e, ActiveFlag);
        }
    }

    let mut scheduler = SystemScheduler::new();
    scheduler.add(step_ecs_movers::system());
    scheduler.add(reduce_ecs_active::system());
    // @bench-snippet:end

    let inner = match profile {
        BenchProfile::Rich => 64,
        BenchProfile::Compact | BenchProfile::Embedded => 8,
    };

    run_micro_batches(
        spec,
        profile,
        memory_profiler,
        4,
        32,
        inner,
        |_| {
            scheduler.run_all(&mut world).unwrap();
        },
        |timing| {
            let eff_s = (timing.avg_ns.max(1.0)) * 1e-9;
            let m_entities_s = (ITER_ENTITIES as f64 / eff_s) / 1e6;
            let ns_per_entity = timing.avg_ns / (ITER_ENTITIES as f64);
            (
                ThroughputMetric::new("entities_per_sec", "M Entities/s", m_entities_s),
                alloc::vec![ThroughputMetric::new(
                    "ns_per_entity",
                    "ns/entity",
                    ns_per_entity
                )],
            )
        },
    )
}

/// `core_ecs_spawn_despawn`: 64-entity bulk spawn, Parent/Children tree attach, and bulk despawn
/// verifying generation slot recycling with zero net entity leakage.
pub fn run_ecs_spawn_despawn(
    profile: BenchProfile,
    memory_profiler: Option<&'static dyn MemoryProfiler>,
) -> BenchReport {
    let spec = find_spec("core_ecs_spawn_despawn").expect("spec");

    // @bench-snippet:start core_ecs_spawn_despawn
    let mut world = World::new();
    let root = world.spawn(Pos { x: 0, y: 0 });
    world.insert(root, Children(Vec::with_capacity(CHURN_ENTITIES)));
    let mut scratch: Vec<Entity> = Vec::with_capacity(CHURN_ENTITIES);

    let run_cycle = |seed: u32| {
        scratch.clear();
        for i in 0..CHURN_ENTITIES {
            let e = world.spawn(Pos {
                x: (seed as i32).wrapping_add(i as i32),
                y: i as i32,
            });
            world.insert(e, Vel { dx: 1, dy: -1 });
            world.insert(e, Parent(root));
            scratch.push(e);
        }
        if let Some(children) = world.get_mut::<Children>(root) {
            children.0.extend_from_slice(&scratch);
        }
        for &e in &scratch {
            world.despawn(e);
        }
        if let Some(children) = world.get_mut::<Children>(root) {
            children.0.clear();
        }
        black_box(scratch.len());
    };
    // @bench-snippet:end

    let inner = match profile {
        BenchProfile::Rich => 32,
        BenchProfile::Compact | BenchProfile::Embedded => 4,
    };

    let report = run_micro_batches(
        spec,
        profile,
        memory_profiler,
        4,
        32,
        inner,
        run_cycle,
        |timing| {
            let eff_s = (timing.avg_ns.max(1.0)) * 1e-9;
            let k_entities_s = (CHURN_ENTITIES as f64 / eff_s) / 1e3;
            let ns_per_entity = timing.avg_ns / (CHURN_ENTITIES as f64);
            (
                ThroughputMetric::new("entities_per_sec", "k Entities/s", k_entities_s),
                alloc::vec![ThroughputMetric::new(
                    "ns_per_entity",
                    "ns/entity",
                    ns_per_entity
                )],
            )
        },
    );
    // Only the root entity may survive every spawn/despawn cycle.
    debug_assert_eq!(world.query::<Pos>().iter().count(), 1);
    report
}

/// `core_reactive_graph`: 4-layer 64-node diamond DAG (`Signal` -> `Computed` -> converging
/// `Computed` -> `Effect` observer), verifying glitch-free propagation.
pub fn run_reactive_graph(
    profile: BenchProfile,
    memory_profiler: Option<&'static dyn MemoryProfiler>,
) -> BenchReport {
    let spec = find_spec("core_reactive_graph").expect("spec");

    // @bench-snippet:start core_reactive_graph
    // 4 roots + 16 layer-1 + 24 layer-2 + 16 layer-3 + 4 converging sinks = 64 reactive nodes.
    let roots: Vec<Signal<i32>> = (0..4).map(|i| Signal::new(i + 1)).collect();

    let layer1: Vec<Computed<i32>> = (0..16)
        .map(|i| {
            let a = roots[i % 4].clone();
            let b = roots[(i + 1) % 4].clone();
            Computed::new(move || a.get().wrapping_mul(3).wrapping_add(b.get()))
        })
        .collect();

    let layer2: Vec<Computed<i32>> = (0..24)
        .map(|i| {
            let a = layer1[i % 16].clone();
            let b = layer1[(i * 3 + 5) % 16].clone();
            Computed::new(move || a.get().wrapping_add(b.get() >> 1))
        })
        .collect();

    let layer3: Vec<Computed<i32>> = (0..16)
        .map(|i| {
            let a = layer2[i % 24].clone();
            let b = layer2[(i + 8) % 24].clone();
            Computed::new(move || a.get().wrapping_sub(b.get() & 0xFF))
        })
        .collect();

    let sinks: Vec<Computed<i32>> = (0..4)
        .map(|i| {
            let a = layer3[i * 4].clone();
            let b = layer3[i * 4 + 1].clone();
            let c = layer3[i * 4 + 2].clone();
            let d = layer3[i * 4 + 3].clone();
            Computed::new(move || {
                a.get()
                    .wrapping_add(b.get())
                    .wrapping_add(c.get())
                    .wrapping_add(d.get())
            })
        })
        .collect();

    let observed = Rc::new(Cell::new(0i32));
    let observed_ref = observed.clone();
    let sink0 = sinks[0].clone();
    let sink1 = sinks[1].clone();
    let sink2 = sinks[2].clone();
    let sink3 = sinks[3].clone();
    let _effect = Effect::new(move || {
        let total = sink0
            .get()
            .wrapping_add(sink1.get())
            .wrapping_add(sink2.get())
            .wrapping_add(sink3.get());
        observed_ref.set(total);
    });
    // @bench-snippet:end

    let inner = match profile {
        BenchProfile::Rich => 32,
        BenchProfile::Compact | BenchProfile::Embedded => 4,
    };

    run_micro_batches(
        spec,
        profile,
        memory_profiler,
        4,
        32,
        inner,
        |step| {
            let v = (step as i32).wrapping_add(1);
            roots[(step as usize) & 3].set(v);
            let sum = sinks.iter().fold(0i32, |acc, s| acc.wrapping_add(s.get()));
            black_box(sum ^ observed.get());
        },
        |timing| {
            let eff_s = (timing.avg_ns.max(1.0)) * 1e-9;
            let k_nodes_s = (64.0 / eff_s) / 1e3;
            let ns_per_node = timing.avg_ns / 64.0;
            (
                ThroughputMetric::new("nodes_per_sec", "k Nodes/s", k_nodes_s),
                alloc::vec![ThroughputMetric::new("ns_per_node", "ns/node", ns_per_node)],
            )
        },
    )
}

#[derive(Clone, Copy)]
struct PulseEvent(u32);

impl Event for PulseEvent {
    type Route = EntityNotification;
    type Source = EntitySource;
    type Options = ();
}

#[derive(Clone, Copy)]
struct PulseTarget;
impl Component for PulseTarget {}

#[model]
struct EventAnimCounters {
    timers: u32,
    events: u32,
    target: Option<Entity>,
}

#[model]
impl EventAnimCounters {
    fn set_target(&mut self, target: Entity) {
        self.target = Some(target);
    }

    fn target(&self) -> Option<Entity> {
        self.target
    }

    fn record_timer(&mut self) {
        self.timers = self.timers.wrapping_add(1);
    }

    fn record_event(&mut self, delta: u32) {
        self.events = self.events.wrapping_add(delta);
    }

    fn totals(&self) -> (u32, u32) {
        (self.timers, self.events)
    }
}

#[timer(every = 16)]
fn bench_pulse_timer(counters: model!(EventAnimCounters), commands: commands!()) {
    counters.record_timer();
    if let Some(target) = counters.target() {
        commands.emit(target, PulseEvent(1));
    }
}

#[event]
fn on_pulse_event(ev: event!(PulseEvent), counters: model!(EventAnimCounters)) {
    counters.record_event(ev.0);
}

/// `core_event_and_anim`: 64 concurrent springs + 8 periodic `#[timer]` callbacks + entity
/// event notifications without triggering layout or rasterization.
pub fn run_event_and_anim(
    profile: BenchProfile,
    memory_profiler: Option<&'static dyn MemoryProfiler>,
) -> BenchReport {
    let spec = find_spec("core_event_and_anim").expect("spec");

    // @bench-snippet:start core_event_and_anim
    let mut app = App::headless(16, 16);
    app.add_resource(MonoClock::manual(0));
    let counters = app
        .add_model(EventAnimCounters {
            timers: 0,
            events: 0,
            target: None,
        })
        .finish();
    let root = app.spawn_root().id();
    let listener_model = counters.clone();
    app.compose(root, move |cx| {
        ui! {
            View (width: 0, height: 0) {
                View (id: "pulse-target", width: 0, height: 0) [
                    PulseTarget,
                ] on PulseEvent::EVENT(on_pulse_event::callback(listener_model.clone()))
                walk 1..8usize with _i {
                    View (width: 0, height: 0) [
                        PulseTarget,
                    ] on PulseEvent::EVENT(on_pulse_event::callback(listener_model.clone()))
                }
            }
        }
    });
    if let Some(target) = app.find_by_id("pulse-target") {
        counters.set_target(target);
    }
    for _ in 0..8 {
        app.add_timer(bench_pulse_timer::timer(counters.clone()));
    }
    // Settle initial empty frame so steady-state ticks stay 0px dirty (no layout/render work).
    let _ = app.try_step();
    let _ = app.try_step();

    let mut springs: Vec<Spring> = (0..SPRING_COUNT)
        .map(|i| {
            Spring::preset(
                Fixed::ZERO,
                Fixed::from_int(100 + (i as i32) * 3),
                SpringConfig {
                    duration_ms: 360,
                    bounce: Fixed::from_ratio(2, 10),
                },
            )
        })
        .collect();
    // @bench-snippet:end

    let inner = match profile {
        BenchProfile::Rich => 32,
        BenchProfile::Compact | BenchProfile::Embedded => 4,
    };

    run_micro_batches(
        spec,
        profile,
        memory_profiler,
        4,
        32,
        inner,
        |step| {
            // 1. Advance 64 springs (flipping targets periodically so they never settle idle)
            let retarget = step.is_multiple_of(30);
            let mut acc = Fixed::ZERO;
            for (i, sp) in springs.iter_mut().enumerate() {
                if retarget {
                    let next = if (step / 30).is_multiple_of(2) {
                        Fixed::from_int(20 + (i as i32) * 2)
                    } else {
                        Fixed::from_int(140 + (i as i32) * 2)
                    };
                    sp.retarget(next, None);
                }
                sp.tick(16);
                acc += sp.position;
            }
            // 2. Advance manual clock by 16ms and tick timers + entity event notifications
            app.advance_clock_ns(16_000_000);
            let _ = app.try_step();
            black_box((acc, counters.totals()));
        },
        |timing| {
            // 64 springs + 8 periodic timers + 8 event notifications = 80 logical ops per step
            const OPS_PER_STEP: f64 = (SPRING_COUNT + 16) as f64;
            let eff_s = (timing.avg_ns.max(1.0)) * 1e-9;
            let k_ops_s = (OPS_PER_STEP / eff_s) / 1e3;
            (
                ThroughputMetric::new("ops_per_sec", "k Ops/s", k_ops_s),
                alloc::vec![ThroughputMetric::new(
                    "us_per_step",
                    "µs/step",
                    timing.avg_us()
                )],
            )
        },
    )
}
