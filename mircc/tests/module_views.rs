//! A module's views paint as native views do: each entity with a row of the
//! view's component type is painted by the view's function, a change of
//! that row repaints the entity while a change of another type's row does
//! not, a reload re-registers the views of the new module, and an unload
//! takes them out of the registry.

mod support;

use std::cell::Cell;

use mircc::Compiler;
use mirui::app::App;
use mirui::ecs::{Entity, World};
use mirui::prelude::*;
use mirui::surface::framebuf::FramebufSurface;
use mirui::types::PhysicalRect;
use mirui::ui::view::PaintCtx;
use mirui::ui::{IdMap, ViewRegistry};
use mirvm::format::{ViewSchema, replace_views};
use mirvm::runtime::{MirvmAppExt, ModuleId, VmComponentInstance, VmComponentKeys, VmRuntime};
use mirvm::{Module, ModulePackage};
use support::Headless;
use support::conformance::pixels;

macro_rules! paint_fns {
    ($($source:tt)*) => {
        #[allow(dead_code, unused_imports)]
        mod native {
            $($source)*

            pub const SOURCE: &str = stringify!($($source)*);
        }
    };
}

paint_fns! {
    use mirui::ecs::Entity;
    use mirui::render::command::DrawCommand;
    use mirui::types::{Color, Fixed, Point};
    use mirui::ui::view::PaintCtx;

    pub fn mark(ctx: &mut PaintCtx, _entity: Entity) {
        let area = ctx.rect();
        let transform = ctx.transform();
        ctx.draw(&DrawCommand::Fill {
            area,
            transform,
            quad: None,
            color: Color::rgb(200, 30, 40),
            radius: Fixed::from_int(4),
            opa: 255,
        });
        ctx.draw(&DrawCommand::Border {
            area,
            transform,
            quad: None,
            color: Color::rgb(10, 20, 220),
            width: ctx.style().border_width,
            radius: Fixed::from_int(4),
            opa: 200,
        });
    }

    pub fn cross(ctx: &mut PaintCtx, _entity: Entity) {
        ctx.draw(&DrawCommand::Line {
            p1: Point { x: Fixed::from_int(2), y: Fixed::from_int(30) },
            p2: Point { x: Fixed::from_int(30), y: Fixed::from_int(2) },
            transform: ctx.transform(),
            color: Color::rgb(250, 250, 250),
            width: Fixed::from_int(2),
            opa: 255,
        });
    }
}

/// The module: the paint functions, two component types and a compose
/// giving one entity a row of each.
fn source() -> String {
    format!(
        "{}\n{}",
        native::SOURCE,
        stringify! {
            use mirui::prelude::*;

            #[component]
            pub struct Mark {
                pub size: i32,
            }

            #[component]
            pub struct Other {
                pub size: i32,
            }

            #[compose(export)]
            pub fn scene() -> Entity {
                ui! {
                    View (width: 48, height: 48) {
                        View (id: "mark", width: 32, height: 32, border_width: 3) [
                            Mark { size: 1 },
                            Other { size: 1 },
                        ]
                    }
                }
            }
        }
    )
}

/// The module compiled from [`source`], declaring a view over `Mark`
/// painted by each function of `painters`.
fn module(painters: &[&str]) -> Module {
    let out = Compiler::new()
        .with_new_pipeline()
        .compile_str(&source())
        .unwrap_or_else(|error| panic!("{error}"));
    let compiled = Module::from_mrvm(out.mrvm_bytes.clone()).expect("verify module");
    let view = compiled.view().expect("a module");
    let views: Vec<_> = painters
        .iter()
        .map(|name| {
            let fn_idx = view.find_function(name).expect("compiled");
            ViewSchema {
                name_str_idx: view.get_function(fn_idx).expect("function").name_str_idx,
                component: 0,
                fn_idx,
                priority: 70,
                invalidation: ViewSchema::VISUAL,
                query_deps: Vec::new(),
                watches: Vec::new(),
            }
        })
        .collect();
    let bytes = replace_views(&out.mrvm_bytes, &views).expect("views");
    let mirx = ModulePackage::new(bytes)
        .encode_mirx()
        .expect("package module");
    Module::from_mirx(mirx).expect("verify module")
}

#[mirui::component]
struct Probe;

/// A native paint function of the same shape.
type NativePaint = fn(&mut PaintCtx<'_>, Entity);

thread_local! {
    static PAINTER: Cell<Option<NativePaint>> = const { Cell::new(None) };
    /// Whether the surface was flushed since last taken.
    static FLUSHED: Cell<bool> = const { Cell::new(false) };
}

fn render(_: &World, entity: Entity, paint: &mut PaintCtx<'_>) {
    if let Some(painter) = PAINTER.with(Cell::get) {
        painter(paint, entity);
    }
}

fn flush(_: &[u8], _: PhysicalRect) {
    FLUSHED.with(|flushed| flushed.set(true));
}

#[mirui::compose]
fn scene() {
    ui! {
        View (width: 48, height: 48) {
            View (width: 32, height: 32, border_width: 3) [ Probe ]
        }
    };
}

/// What the native view draws with `painter`.
fn native(painter: Option<NativePaint>) -> Vec<u8> {
    let mut app: Headless = App::headless(48, 48);
    app.with_default_widgets()
        .with_widget(mirui::__macro_support::assemble_view::<Probe>(
            mirui::__macro_support::ViewDescriptor {
                name: "Probe",
                paint: Some((70, render)),
                attach: None,
                input: None,
                observation: None,
                query_dependencies: &[],
                systems: &[],
                invalidation: mirui::ui::ViewInvalidation::Visual,
            },
        ));
    let root = app.spawn_root().id();
    app.compose(root, scene());
    PAINTER.with(|p| p.set(painter));
    let out = pixels(&mut app);
    PAINTER.with(|p| p.set(None));
    out
}

fn registered(app: &Headless) -> usize {
    app.world
        .resource::<ViewRegistry>()
        .expect("registry")
        .len()
}

/// Change `entity`'s row of the module's component type `type_id`.
fn touch(app: &mut Headless, module: ModuleId, type_id: u16, entity: Entity) {
    let key = app
        .world
        .resource::<VmComponentKeys>()
        .expect("keys")
        .key(module, type_id)
        .expect("a key");
    let row = app
        .world
        .get_dynamic_mut::<VmComponentInstance>(entity, key)
        .expect("a row");
    row.fields.as_mut_slice()[0] = mirvm::Val::i32(2);
}

/// Whether a frame drawn now flushes anything.
fn repaints(app: &mut Headless) -> bool {
    FLUSHED.with(|flushed| flushed.set(false));
    app.render_dirty().expect("render");
    FLUSHED.with(Cell::take)
}

#[test]
fn module_views_paint_repaint_and_follow_reload_and_unload() {
    let blank = native(None);
    let marked = native(Some(native::mark));
    let crossed = native(Some(native::cross));
    assert_ne!(marked, blank);
    assert_ne!(crossed, blank);

    let mut vm: Headless = App::new(FramebufSurface::new(48, 48, flush));
    vm.with_default_widgets();
    let root = vm.spawn_root().id();
    let builtins = registered(&vm);
    let id = vm.load_module(&module(&["mark"])).expect("load").id();
    assert_eq!(registered(&vm), builtins + 1);
    VmRuntime::mount(&mut vm.world, root, id, "scene", &[]).expect("mount");
    assert!(
        pixels(&mut vm) == marked,
        "the view paints as the native one"
    );

    let entity = vm.world.resource::<IdMap>().unwrap().get("mark").unwrap();
    assert!(!repaints(&mut vm), "settled");
    touch(&mut vm, id, 1, entity);
    assert!(!repaints(&mut vm), "a row of another type does not repaint");
    touch(&mut vm, id, 0, entity);
    assert!(repaints(&mut vm), "a row of the view's type repaints");

    VmRuntime::reload_module(&mut vm.world, id, &module(&["cross"])).expect("reload");
    assert_eq!(registered(&vm), builtins + 1);
    assert!(
        pixels(&mut vm) == crossed,
        "the reloaded module's view paints"
    );
    VmRuntime::reload_module(&mut vm.world, id, &module(&[])).expect("reload");
    assert_eq!(registered(&vm), builtins);
    assert!(
        pixels(&mut vm) == blank,
        "a view the module dropped is gone"
    );

    VmRuntime::reload_module(&mut vm.world, id, &module(&["mark", "cross"])).expect("reload");
    assert_eq!(registered(&vm), builtins + 2);
    assert!(VmRuntime::unload(&mut vm.world, id));
    assert_eq!(registered(&vm), builtins);
}
