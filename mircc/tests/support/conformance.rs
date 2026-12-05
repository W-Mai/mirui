//! Native-versus-VM conformance harness.
//!
//! One Rust source is compiled twice: natively, through `#[mirui::module]` and
//! `mirui-macros` ([`dual_module!`]), and dynamically, through `mircc` -> `.mirx`
//! -> `mirvm` ([`Dual::new`]). [`Dual`] drives both apps with the same input and
//! compares what the author can observe: the widget tree (texts, layout styles,
//! computed rectangles, named ids), the software-rendered framebuffer, and any
//! model state the test reads from each side.

#![allow(dead_code)]

use std::fmt::Write as _;
use std::rc::Rc;

use mircc::{CompileError, Compiler};
use mirui::app::App;
use mirui::core::reactive::flush_signal_dirty;
use mirui::ecs::{Entity, World};
use mirui::input::event::gesture::GestureEvent;
use mirui::types::Fixed;
use mirui::ui::widgets::Text;
use mirui::ui::{Children, ComputedRect, NamedId, Style};
use mirvm::ModulePackage;
use mirvm::runtime::{MirvmAppExt, ModuleId, VmRuntime};

pub use super::Headless;

/// Declare `mod $name` compiled natively, with the same tokens available to
/// `mircc` as `$name::SOURCE`.
///
/// The native module imports `mirui::prelude::*` and `mirui::ui::widgets::*`;
/// the source handed to `mircc`
/// is exactly the tokens written in the braces.
#[macro_export]
macro_rules! dual_module {
    ($name:ident { $($source:tt)* }) => {
        #[allow(dead_code, unused_imports, unused_variables, unused_mut, clippy::all)]
        #[mirui::module]
        mod $name {
            use mirui::prelude::*;
            use mirui::ui::widgets::*;
            $($source)*

            /// The same tokens, for `mircc`.
            pub const SOURCE: &str = stringify!($($source)*);
        }
    };
}

/// Both sides of one conformance case.
pub struct Dual {
    pub native: Headless,
    pub vm: Headless,
    pub module: ModuleId,
    pub native_root: Entity,
    pub vm_root: Entity,
    now_ms: u32,
}

/// Compile `source` with `mircc` and return the verified module.
pub fn compile(source: &str) -> Result<mirvm::Module, CompileError> {
    compile_with(&Compiler::new(), source)
}

/// Compile `source` with a configured `compiler` and return the verified module.
pub fn compile_with(compiler: &Compiler, source: &str) -> Result<mirvm::Module, CompileError> {
    let out = compiler.compile_str(source)?;
    let bytes: Rc<[u8]> = Rc::from(
        ModulePackage::new(out.mrvm_bytes)
            .encode_mirx()
            .expect("package module"),
    );
    Ok(mirvm::Module::from_mirx(bytes).expect("verify module"))
}

impl Dual {
    /// Build both apps at `width` x `height`. `mount_native` composes the native
    /// tree under the root it is given; the VM side mounts `compose` from `source`.
    pub fn new(
        source: &str,
        compose: &str,
        size: (u16, u16),
        mount_native: impl FnOnce(&mut Headless, Entity),
    ) -> Self {
        Self::with_compiler(&Compiler::new(), source, compose, size, mount_native)
    }

    /// [`Dual::new`] with the VM side compiled by `compiler`.
    pub fn with_compiler(
        compiler: &Compiler,
        source: &str,
        compose: &str,
        size: (u16, u16),
        mount_native: impl FnOnce(&mut Headless, Entity),
    ) -> Self {
        let module = compile_with(compiler, source)
            .unwrap_or_else(|error| panic!("mircc rejected: {error}"));

        let mut native: Headless = App::headless(size.0, size.1);
        native.with_default_widgets();
        let native_root = native.spawn_root().id();
        mount_native(&mut native, native_root);

        let mut vm: Headless = App::headless(size.0, size.1);
        vm.with_default_widgets();
        let vm_root = vm.spawn_root().id();
        let id = vm.load_module(&module).expect("load module").id();
        VmRuntime::mount(&mut vm.world, vm_root, id, compose, &[]).expect("mount compose");

        let mut dual = Self {
            native,
            vm,
            module: id,
            native_root,
            vm_root,
            now_ms: 0,
        };
        dual.step();
        dual
    }

    pub fn step(&mut self) {
        for app in [&mut self.native, &mut self.vm] {
            flush_signal_dirty(&mut app.world);
            app.step();
        }
    }

    /// Tap the widget with `id` on both sides, `gap_ms` after the previous tap.
    pub fn tap_after(&mut self, id: &str, gap_ms: u32) {
        self.now_ms += gap_ms;
        for app in [&mut self.native, &mut self.vm] {
            tap(app, id, self.now_ms);
        }
        self.step();
    }

    /// Tap the widget with `id` on both sides, long after any previous tap.
    pub fn tap(&mut self, id: &str) {
        self.tap_after(id, 10_000);
    }

    /// Text of the widget with `id` on each side.
    pub fn texts(&self, id: &str) -> (Option<String>, Option<String>) {
        (text(&self.native.world, id), text(&self.vm.world, id))
    }

    /// Assert that the widget with `id` shows the same text on both sides and return it.
    pub fn same_text(&self, id: &str) -> String {
        let (native, vm) = self.texts(id);
        assert_eq!(native, vm, "text of `{id}`: native vs vm");
        native.unwrap_or_else(|| panic!("no text widget `{id}`"))
    }

    /// Dump of the widget tree under each root.
    pub fn trees(&self) -> (String, String) {
        (
            dump_tree(&self.native.world, self.native_root),
            dump_tree(&self.vm.world, self.vm_root),
        )
    }

    /// Assert that both widget trees match.
    pub fn same_tree(&self, label: &str) {
        let (native, vm) = self.trees();
        if native != vm {
            panic!("[{label}] widget trees differ\n--- native\n{native}--- vm\n{vm}");
        }
    }

    /// Assert that both framebuffers match byte for byte.
    pub fn same_pixels(&mut self, label: &str) {
        let native = pixels(&mut self.native);
        let vm = pixels(&mut self.vm);
        assert_eq!(native.len(), vm.len(), "[{label}] framebuffer sizes differ");
        let differing = native.iter().zip(&vm).filter(|(a, b)| a != b).count();
        assert_eq!(
            differing, 0,
            "[{label}] {differing} framebuffer bytes differ"
        );
    }

    /// Assert that trees and pixels match.
    pub fn same(&mut self, label: &str) {
        self.same_tree(label);
        self.same_pixels(label);
    }
}

pub fn entity(world: &World, id: &str) -> Option<Entity> {
    world.find_by_id(id)
}

pub fn text(world: &World, id: &str) -> Option<String> {
    let entity = entity(world, id)?;
    world
        .get::<Text>(entity)
        .map(|text| text.resolve(None).into_owned())
}

/// Deliver a tap on `id` at time `now_ms`; taps close in time count as one multi-tap.
pub fn tap(app: &mut Headless, id: &str, now_ms: u32) {
    let target = entity(&app.world, id).unwrap_or_else(|| panic!("no widget `{id}`"));
    mirui::__macro_support::dispatch_entity_gesture(
        &mut app.world,
        &GestureEvent::Tap {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
            target,
        },
        now_ms,
    )
    .expect("dispatch tap");
    mirui::__macro_support::flush_entity_events(&mut app.world).expect("flush events");
    flush_signal_dirty(&mut app.world);
}

/// One line per widget: depth, id, text, layout style and computed rectangle.
pub fn dump_tree(world: &World, root: Entity) -> String {
    let mut out = String::new();
    dump(world, root, 0, &mut out);
    out
}

fn dump(world: &World, entity: Entity, depth: usize, out: &mut String) {
    let _ = write!(out, "{:indent$}-", "", indent = depth * 2);
    if let Some(id) = world.get::<NamedId>(entity) {
        let _ = write!(out, " #{}", id.as_str());
    }
    if let Some(text) = world.get::<Text>(entity) {
        let _ = write!(out, " text={:?}", text.resolve(None));
    }
    if let Some(style) = world.get::<Style>(entity) {
        let _ = write!(out, " layout={:?}", style.layout);
    }
    if let Some(rect) = world.get::<ComputedRect>(entity) {
        let _ = write!(out, " rect={:?}", rect.0);
    }
    out.push('\n');
    if let Some(children) = world.get::<Children>(entity) {
        for &child in &children.0 {
            dump(world, child, depth + 1, out);
        }
    }
}

pub fn pixels(app: &mut Headless) -> Vec<u8> {
    app.step();
    app.step();
    let texture = app
        .snapshot()
        .expect("snapshot render")
        .expect("root present");
    texture
        .pixels()
        .expect("pixels")
        .expect("cpu pixels")
        .bytes()
        .to_vec()
}
