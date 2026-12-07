//! Inline event closures in typed `#[compose]` functions: ordinary expression
//! macros (`format!`, `vec!`, `matches!`, `t!`, `assert_eq!`) and staged
//! `commands!()` calls (`insert`, `remove`, `emit`, `despawn`) run like native
//! `ui!`.

mod support;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::input::event::gesture::GestureEvent;
use mirui::types::Fixed;
use mirui::ui::{ComputedRect, IdMap};
use mirvm::runtime::{MirvmAppExt, VmRuntime};
use mirvm::{Module, Val};
use support::Headless;
use support::conformance::{compile_with, dump_tree};

crate::dual_module!(module {
    use mirui::t;

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub enum Mode {
        Idle,
        Active(i32),
    }

    #[component]
    #[derive(Clone, Copy, Default)]
    pub struct Badge {
        pub code: i32,
    }

    #[event]
    #[derive(Clone, Copy)]
    pub struct Ping {
        pub delta: i32,
    }

    #[model(export)]
    pub struct State {
        #[observe]
        pub count: i32,
        #[observe]
        pub sum: i32,
        #[observe]
        pub matched: bool,
        #[observe]
        pub pings: i32,
        #[observe]
        pub seen_badge: i32,
        #[observe]
        pub label_len: i32,
        #[observe]
        pub key_len: i32,
    }

    #[model]
    impl State {
        pub fn new() -> Self {
            Self {
                count: 1,
                sum: 0,
                matched: false,
                pings: 0,
                seen_badge: 0,
                label_len: 0,
                key_len: 0,
            }
        }

        pub fn record_macros(&mut self, label: String, sum: i32, matched: bool, key_len: i32) {
            self.count += 1;
            self.label_len = label.len() as i32;
            self.sum = sum;
            self.matched = matched;
            self.key_len = key_len;
        }

        pub fn on_ping(&mut self, delta: i32) {
            self.pings += delta;
        }

        pub fn set_seen_badge(&mut self, total: i32) {
            self.seen_badge = total;
        }

        pub fn get_count(&self) -> i32 {
            self.count
        }

        pub fn get_sum(&self) -> i32 {
            self.sum
        }

        pub fn get_matched(&self) -> bool {
            self.matched
        }

        pub fn get_pings(&self) -> i32 {
            self.pings
        }

        pub fn get_seen_badge(&self) -> i32 {
            self.seen_badge
        }

        pub fn get_label_len(&self) -> i32 {
            self.label_len
        }

        pub fn get_key_len(&self) -> i32 {
            self.key_len
        }
    }

    #[system(export)]
    pub fn count_badges(state: model!(State), badges: query!(Badge)) {
        let mut total = 0;
        for badge in badges {
            total += badge.code;
        }
        state.set_seen_badge(total);
    }

    #[compose(export)]
    pub fn panel(state: model!(State), target: Entity) -> Entity {
        ui! {
            Column (width: 120, height: 80) {
                Button (id: "macros", "M", width: 30, height: 20)
                    on Tap(|ev| {
                        let items = vec![state.count(), ev.x.to_int(), 5];
                        assert_eq!(items.len(), 3);
                        let mut total = 0;
                        for v in items {
                            total += v;
                        }
                        let mode = if total > 10 {
                            Mode::Active(total)
                        } else {
                            Mode::Idle
                        };
                        let ok = matches!(mode, Mode::Active(v) if v > 10);
                        let msg = format!("n={}:{}", state.count(), total);
                        let loc = t!("welcome");
                        state.record_macros(msg, total, ok, format!("{loc}").len() as i32);
                    })

                Button (id: "cmd_insert", "I", width: 30, height: 20)
                    on Tap {
                        commands!().insert(target, Badge { code: 42 });
                        commands!().emit(target, Ping { delta: 7 });
                    }

                Button (id: "cmd_remove", "R", width: 30, height: 20)
                    on Tap {
                        commands!().remove::<Badge>(target);
                    }

                Button (id: "cmd_despawn", "D", width: 30, height: 20)
                    on Tap {
                        commands!().despawn(target);
                    }
            }
        }
    }

    #[compose(export)]
    pub fn receiver(state: model!(State)) -> Entity {
        ui! {
            View (id: "recv", width: 10, height: 10)
                on Ping::EVENT(|ev| {
                    state.on_ping(ev.delta);
                })
        }
    }
});

fn typed_module() -> Module {
    let module = compile_with(&Compiler::new().with_new_pipeline(), module::SOURCE)
        .unwrap_or_else(|e| panic!("{e}"));
    let view = module.view().unwrap();
    assert!(
        view.find_function("panel#spawn").is_some(),
        "the typed pipeline owns `panel`"
    );
    assert!(
        view.find_function("receiver#spawn").is_some(),
        "the typed pipeline owns `receiver`"
    );
    module
}

fn entity(world: &World, id: &str) -> Entity {
    world.resource::<IdMap>().unwrap().get(id).unwrap()
}

fn tap(app: &mut Headless, id: &str) {
    let target = entity(&app.world, id);
    let rect = app.world.get::<ComputedRect>(target).unwrap().0;
    let _ = mirui::__macro_support::dispatch_entity_gesture(
        &mut app.world,
        &GestureEvent::Tap {
            target,
            x: rect.x + rect.w / Fixed::from_int(2),
            y: rect.y + rect.h / Fixed::from_int(2),
        },
        0,
    );
    app.step();
}

#[test]
fn inline_event_macros_and_staged_commands_match_native() {
    let module = typed_module();

    let mut native: Headless = App::headless(120, 100);
    native.with_default_widgets().with_default_systems();
    let native_root = native.spawn_root().id();
    let state = native.add_model(module::State::new()).finish();
    let native_target = native.compose(native_root, module::receiver(state.clone()));
    native.compose(native_root, module::panel(state.clone(), native_target));
    native.add_system(module::count_badges::system(state.clone()));

    let mut vm: Headless = App::headless(120, 100);
    vm.with_default_widgets().with_default_systems();
    let vm_root = vm.spawn_root().id();
    let handle = vm.load_module(&module).unwrap();
    let mod_id = handle.id();
    let slot = vm.module_model_slot(mod_id, "State").unwrap();
    VmRuntime::mount(&mut vm.world, vm_root, mod_id, "receiver", &[]).unwrap();
    let vm_target = entity(&vm.world, "recv");
    VmRuntime::mount(
        &mut vm.world,
        vm_root,
        mod_id,
        "panel",
        &[Val::from_entity(vm_target)],
    )
    .unwrap();
    vm.add_system(handle.system("count_badges").unwrap());

    native.step();
    vm.step();

    let read_native = |native: &mut Headless| {
        mirui::__macro_support::with_world_scope(&mut native.world, || {
            (
                state.count(),
                state.sum(),
                state.matched(),
                state.pings(),
                state.seen_badge(),
                state.label_len(),
                state.key_len(),
            )
        })
    };
    let read_vm = |vm: &mut Headless| {
        let i = |vm: &mut Headless, name| {
            vm.call_model_method(mod_id, slot, name, &[])
                .unwrap()
                .as_i32()
                .unwrap()
        };
        let b = |vm: &mut Headless, name| {
            vm.call_model_method(mod_id, slot, name, &[])
                .unwrap()
                .as_bool()
                .unwrap()
        };
        (
            i(vm, "get_count"),
            i(vm, "get_sum"),
            b(vm, "get_matched"),
            i(vm, "get_pings"),
            i(vm, "get_seen_badge"),
            i(vm, "get_label_len"),
            i(vm, "get_key_len"),
        )
    };

    for btn in ["macros", "cmd_insert", "cmd_remove", "cmd_despawn"] {
        tap(&mut native, btn);
        tap(&mut vm, btn);
        assert_eq!(
            read_native(&mut native),
            read_vm(&mut vm),
            "after tapping `{btn}`"
        );
        assert_eq!(
            dump_tree(&native.world, native_root),
            dump_tree(&vm.world, vm_root),
            "tree after `{btn}`"
        );
    }

    let final_state = read_native(&mut native);
    assert_eq!(final_state.0, 2);
    assert_eq!(final_state.1, 21);
    assert!(final_state.2);
    assert_eq!(final_state.3, 7);
    assert_eq!(final_state.4, 0);
    assert_eq!(final_state.5, "n=1:21".len() as i32);
    assert_eq!(final_state.6, "welcome".len() as i32);
    assert!(!native.world.is_alive(native_target));
    assert!(!vm.world.is_alive(vm_target));
}
