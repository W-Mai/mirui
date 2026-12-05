//! `#[system]` bodies over `query!` of module-local components, compiled by
//! the typed pipeline: they leave the world as the role lowering and the
//! same loops in native Rust do.

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::types::Fixed;
use mirui::ui::IdMap;
use mirvm::format::{Inst, Op};
use mirvm::runtime::VmLocalComponents;
use mirvm::{Module, Val, VmRuntime};

const SOURCE: &str = r#"
#[component]
struct Speed(i32);
#[component]
struct Mark;
#[component]
struct Spin { turns: i32, rate: Fixed, active: bool }
#[component]
struct Out { count: u32, total: i32 }

#[compose(export)]
fn panel() {
    ui! {
        Column (id: "group") [
            Out { count: 0, total: 0 },
        ] {
            View (id: "a") [
                Speed(2),
                Spin { turns: 0, rate: Fixed::ONE, active: true },
            ]
            View (id: "b") [
                Speed(5),
                Spin { turns: 10, rate: Fixed::from_int(3), active: false },
                Mark,
            ]
            View (id: "c") [
                Spin { turns: 100, rate: Fixed::ZERO, active: true },
            ]
        }
    }
}

#[system]
fn step(q: query!(Entity, mut Spin, Speed; without Mark;)) {
    for (_e, spin, speed) in q {
        spin.turns += speed.0;
        spin.rate += Fixed::ONE;
        if spin.turns > 3 {
            spin.active = false;
        }
    }
}

#[system]
fn tally(spins: query!(Spin), out: query!(mut Out)) {
    for o in out {
        o.count = 0;
        o.total = 0;
        for s in spins {
            o.count += 1;
            if !s.active {
                continue;
            }
            o.total += s.turns;
            if o.total > 1000 {
                break;
            }
        }
    }
}

#[system]
fn first(q: query!(mut Spin; with Speed;), out: query!(mut Out)) {
    for o in out {
        for s in q {
            s.turns -= 1;
            o.total = s.turns;
            return;
        }
    }
}
"#;

fn entity(world: &World, id: &str) -> Entity {
    world.resource::<IdMap>().unwrap().get(id).unwrap()
}

/// The fields of each local component of `entity`, by type id.
fn fields(world: &World, id: mirvm::ModuleId, entity: Entity, type_id: u16) -> Vec<Val> {
    let local = world.get::<VmLocalComponents>(entity).unwrap();
    local.get(id, type_id).unwrap().fields.as_slice().to_vec()
}

/// Run `systems` in order, then read `Spin` of a, b, c and `Out` of the group.
fn run(compiler: &Compiler, systems: &[&str]) -> Vec<Vec<Val>> {
    let out = compiler
        .compile_str(SOURCE)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut app = App::headless(32, 20);
    app.with_default_widgets();
    let root = app.spawn_root().id();
    let id = VmRuntime::instantiate_module(&mut app.world, &module).unwrap();
    VmRuntime::mount(&mut app.world, root, id, "panel", &[]).unwrap();
    for name in systems {
        VmRuntime::call_named(&mut app.world, id, name, &[]).unwrap();
    }
    let (spin, out_id) = (2, 3);
    let mut rows: Vec<Vec<Val>> = ["a", "b", "c"]
        .iter()
        .map(|n| fields(&app.world, id, entity(&app.world, n), spin))
        .collect();
    rows.push(fields(&app.world, id, entity(&app.world, "group"), out_id));
    rows
}

/// The same systems over plain values.
fn native(systems: &[&str]) -> Vec<Vec<Val>> {
    struct Spin {
        turns: i32,
        rate: Fixed,
        active: bool,
    }
    // (speed, mark, spin) for a, b, c.
    let mut rows = [
        (
            Some(2),
            false,
            Spin {
                turns: 0,
                rate: Fixed::ONE,
                active: true,
            },
        ),
        (
            Some(5),
            true,
            Spin {
                turns: 10,
                rate: Fixed::from_int(3),
                active: false,
            },
        ),
        (
            None,
            false,
            Spin {
                turns: 100,
                rate: Fixed::ZERO,
                active: true,
            },
        ),
    ];
    let (mut count, mut total) = (0u32, 0i32);
    for system in systems {
        match *system {
            "step" => {
                for (speed, mark, spin) in &mut rows {
                    let (Some(speed), false) = (speed, *mark) else {
                        continue;
                    };
                    spin.turns += *speed;
                    spin.rate += Fixed::ONE;
                    if spin.turns > 3 {
                        spin.active = false;
                    }
                }
            }
            "tally" => {
                count = 0;
                total = 0;
                for (_, _, s) in &rows {
                    count += 1;
                    if !s.active {
                        continue;
                    }
                    total += s.turns;
                    if total > 1000 {
                        break;
                    }
                }
            }
            "first" => {
                if let Some((_, _, s)) = rows.iter_mut().find(|r| r.0.is_some()) {
                    s.turns -= 1;
                    total = s.turns;
                }
            }
            other => unreachable!("{other}"),
        }
    }
    let mut out: Vec<Vec<Val>> = rows
        .iter()
        .map(|(_, _, s)| vec![Val::i32(s.turns), Val::fixed(s.rate), Val::bool(s.active)])
        .collect();
    out.push(vec![Val::u32(count), Val::i32(total)]);
    out
}

#[test]
fn query_loops_match_the_role_lowering_and_native() {
    for systems in [
        &["step"][..],
        &["step", "step", "tally"],
        &["tally", "first", "first"],
        &["step", "first", "tally", "step", "tally"],
    ] {
        let expected = native(systems);
        assert_eq!(run(&Compiler::new(), systems), expected, "{systems:?}");
        assert_eq!(
            run(&Compiler::new().with_new_pipeline(), systems),
            expected,
            "{systems:?}"
        );
    }
}

/// A labeled query loop, which only the typed pipeline compiles.
const LABELED: &str = r#"
#[system]
fn labeled(spins: query!(Spin), out: query!(mut Out)) {
    for o in out {
        o.count = 0;
        'all: for s in spins {
            for t in spins {
                if t.turns > s.turns {
                    continue 'all;
                }
            }
            o.count += 1;
            o.total = s.turns;
            break 'all;
        }
    }
}
"#;

#[test]
fn the_typed_pipeline_owns_the_system_bodies() {
    let source = format!("{SOURCE}{LABELED}");
    assert!(Compiler::new().compile_str(&source).is_err());
    let out = Compiler::new()
        .with_new_pipeline()
        .compile_str(&source)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = Module::from_mrvm(out.mrvm_bytes).unwrap();
    let view = module.view().unwrap();
    let named = |name: &str| -> Vec<u16> {
        (0..view.function_count())
            .filter(|i| {
                let header = view.get_function(*i).unwrap();
                view.get_str(header.name_str_idx) == Some(name)
            })
            .collect()
    };
    assert_eq!(view.system_count(), 4);
    for index in 0..view.system_count() {
        let system = view.get_system(index).unwrap();
        let header = view.get_function(system.fn_idx).unwrap();
        let name = view.get_str(header.name_str_idx).unwrap();
        // One body per system: the typed one, which the descriptor runs.
        assert_eq!(named(name), [system.fn_idx], "{name}");
        let ops: Vec<Op> = view
            .function_code(header)
            .unwrap()
            .chunks_exact(4)
            .filter_map(|bytes| Inst::from_bytes(bytes.try_into().unwrap()))
            .map(|inst| inst.op)
            .collect();
        let opened = ops.iter().filter(|op| **op == Op::QueryOpen).count();
        let closed = ops.iter().filter(|op| **op == Op::QueryClose).count();
        assert!(opened > 0 && closed >= opened, "{name}: {ops:?}");
    }
}

#[test]
fn labeled_query_loops_close_their_cursors() {
    let source = format!("{SOURCE}{LABELED}");
    let out = Compiler::new()
        .with_new_pipeline()
        .compile_str(&source)
        .unwrap_or_else(|e| panic!("{e}"));
    let module = Module::from_mrvm(out.mrvm_bytes).unwrap();
    let mut app = App::headless(32, 20);
    app.with_default_widgets();
    let root = app.spawn_root().id();
    let id = VmRuntime::instantiate_module(&mut app.world, &module).unwrap();
    VmRuntime::mount(&mut app.world, root, id, "panel", &[]).unwrap();
    let group = entity(&app.world, "group");
    // Twice, as `continue 'all` and `break 'all` close the cursors they
    // leave before the next run opens them again.
    for _ in 0..2 {
        VmRuntime::call_named(&mut app.world, id, "labeled", &[]).unwrap();
        assert_eq!(
            fields(&app.world, id, group, 3),
            [Val::u32(1), Val::i32(100)]
        );
    }
}

#[test]
fn a_model_parameter_changes_through_its_methods() {
    let source = r#"
        #[model(export)]
        struct Count { n: i32 }
        #[model]
        impl Count {
            fn new() -> Self { Self { n: 0 } }
            fn add(&mut self, amount: i32) { self.n += amount; }
        }
        #[system]
        fn poke(count: model!(Count)) { count.n = 3; }
    "#;
    let error = Compiler::new()
        .with_new_pipeline()
        .compile_str(source)
        .map(|_| ())
        .expect_err("a field write on a model parameter is rejected")
        .to_string();
    assert!(
        error.contains("a model changes through its methods"),
        "{error}"
    );
}
