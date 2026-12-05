//! A plain `Motion` value stepped in place by typed code, the way a lowered
//! `#[animate]` system steps each entity's motion: the VM calls the same
//! described `step_motion`, reads the same values every frame as native,
//! and allocates nothing per frame.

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
    use mirui::anim::{Motion, Spring, Transition, Tween, SMOOTH, BOUNCY};
    use mirui::types::Fixed;

    #[model]
    pub struct Sim {
        #[observe]
        pub sum: i32,
        #[observe]
        pub done: i32,
        pub motions: Vec<Motion>,
        pub frame: i32,
    }

    #[model]
    impl Sim {
        pub fn new() -> Self {
            let mut motions: Vec<Motion> = Vec::with_capacity(8);
            motions.push(Tween::ease_to(Fixed::ZERO, Fixed::from_int(100), 200).into());
            motions.push(Motion::from(Spring::new(Fixed::ZERO, Fixed::from_int(50), 300, Fixed::ZERO)));
            motions.push(SMOOTH.motion(Fixed::from_int(10), Fixed::from_int(-40)));
            motions.push(BOUNCY.motion(Fixed::ZERO, Fixed::from_int(70)));
            motions.push(Transition::tween(120, &mirui::anim::ease::IN_OUT_CUBIC).motion(Fixed::ZERO, Fixed::from_int(9)));
            motions.push(Tween::ease_to(Fixed::ZERO, Fixed::from_int(30), 90).looping().into());
            Self { sum: 0, done: 0, motions, frame: 0 }
        }

        pub fn tick(&mut self) {
            self.frame += 1;
            let mut sum = 0;
            let mut done = 0;
            for motion in self.motions.iter_mut() {
                let frame = mirui::__macro_support::step_motion(motion, 16);
                sum += frame.value.to_int();
                if frame.done {
                    done += 1;
                }
            }
            if self.frame == 5 {
                SMOOTH.retarget(&mut self.motions[2], Fixed::from_int(25));
            }
            self.sum = sum;
            self.done = done;
        }
    }

    #[compose(export)]
    pub fn shown(s: model!(Sim)) -> Entity {
        ui!(View (width: $ s.sum() % 50 + 1, height: $ s.done() + 1))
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
fn stepped_motions_match_native_every_frame_and_allocate_nothing() {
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

    for round in 0..40 {
        mirui::__macro_support::with_world_scope(&mut native.world, || sim.tick());
        vm.call_model_method(id, slot, "tick", &[]).unwrap();
        let (sum, done) =
            mirui::__macro_support::with_world_scope(&mut native.world, || (sim.sum(), sim.done()));
        assert_eq!(vm_field(&mut vm, "sum"), sum, "frame {round}");
        assert_eq!(vm_field(&mut vm, "done"), done, "frame {round}");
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
    assert_eq!(native_count, 0, "native steps in place");
    assert_eq!(vm_count, 0, "the VM steps in place");
}
