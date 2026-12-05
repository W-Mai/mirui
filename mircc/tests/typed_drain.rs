//! `Vec::drain` in typed code moves the drained elements out where they
//! lie and removes the range when the chain ends, as native `Drain` does on
//! drop: per-frame queues drained in a loop or through a returned `Drain`
//! allocate nothing, and leave the same values as native.

mod support;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use mircc::Compiler;
use mirui::app::App;
use mirvm::Module;
use mirvm::runtime::MirvmAppExt;
use support::Headless;
use support::conformance::compile_with;

crate::dual_module!(module {
    pub struct Queue {
        pub items: Vec<i32>,
    }

    impl Queue {
        pub fn drain_all(&mut self) -> std::vec::Drain<'_, i32> {
            self.items.drain(..)
        }
    }

    #[model]
    pub struct Sim {
        #[observe]
        pub total: i32,
        #[observe]
        pub left: i32,
        pub events: Vec<i32>,
        pub queue: Queue,
    }

    #[model]
    impl Sim {
        pub fn new() -> Self {
            Self {
                total: 0,
                left: 0,
                events: Vec::with_capacity(8),
                queue: Queue { items: Vec::with_capacity(8) },
            }
        }

        pub fn tick(&mut self) {
            let base = self.total % 7;
            self.events.push(base + 1);
            self.events.push(base + 2);
            self.events.push(base + 3);
            self.events.push(base + 4);
            let mut sum = 0;
            for e in self.events.drain(1..3) {
                if e > 100 {
                    break;
                }
                sum += e;
            }
            sum += self.events.drain(..).rev().find(|e| *e > 0).unwrap_or(0);
            self.queue.items.push(sum);
            self.queue.items.push(1);
            for e in self.queue.drain_all() {
                sum += e;
            }
            self.total += sum;
            self.left = (self.events.len() + self.queue.items.len()) as i32;
        }
    }

    #[compose(export)]
    pub fn shown(s: model!(Sim)) -> Entity {
        ui!(View (width: $ s.total() % 50, height: $ s.left() + 1))
    }
});

fn typed_module() -> Module {
    let module = compile_with(&Compiler::new().with_new_pipeline(), module::SOURCE).unwrap();
    assert!(
        module
            .view()
            .unwrap()
            .find_function("shown#spawn")
            .is_some(),
        "the typed pipeline owns `shown`"
    );
    module
}

/// Counts the allocations of the measuring thread (tests run in parallel).
struct CountingAlloc;

thread_local! {
    static TRACK: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if TRACK.with(Cell::get) {
            COUNT.with(|n| n.set(n.get() + 1));
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAlloc = CountingAlloc;

/// The allocations `f` makes on this thread.
fn allocations(f: impl FnOnce()) -> usize {
    COUNT.with(|n| n.set(0));
    TRACK.with(|t| t.set(true));
    f();
    TRACK.with(|t| t.set(false));
    COUNT.with(Cell::get)
}

#[test]
fn drained_queues_match_native_and_allocate_nothing() {
    let module = typed_module();
    let mut native: Headless = App::headless(80, 40);
    native.with_default_widgets().with_default_systems();
    let sim = native.add_model(module::Sim::new()).finish();

    let mut vm: Headless = App::headless(80, 40);
    vm.with_default_widgets().with_default_systems();
    let id = vm.load_module(&module).unwrap().id();
    let slot = vm.module_model_slot(id, "Sim").unwrap();
    let vm_field =
        |vm: &mut Headless, name: &str| vm.read_model_field(slot, name).unwrap().as_i32().unwrap();

    for round in 0..5 {
        mirui::__macro_support::with_world_scope(&mut native.world, || sim.tick());
        vm.call_model_method(id, slot, "tick", &[]).unwrap();
        let (total, left) = mirui::__macro_support::with_world_scope(&mut native.world, || {
            (sim.total(), sim.left())
        });
        assert_eq!(vm_field(&mut vm, "total"), total, "round {round}");
        assert_eq!(vm_field(&mut vm, "left"), left, "round {round}");
        assert_eq!(left, 0, "every drained range is removed");
    }

    let native_count = allocations(|| {
        for _ in 0..100 {
            mirui::__macro_support::with_world_scope(&mut native.world, || sim.tick());
        }
    });
    let vm_count = allocations(|| {
        for _ in 0..100 {
            vm.call_model_method(id, slot, "tick", &[]).unwrap();
        }
    });
    assert_eq!(native_count, 0, "native drains reuse the queues");
    assert_eq!(vm_count, 0, "the VM drains in place");
}
