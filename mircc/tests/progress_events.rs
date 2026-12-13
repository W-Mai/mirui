use mircc::Compiler;
use mirui::app::{App, AppConfig};
use mirui::input::event::gesture::GestureEvent;
use mirui::prelude::{EventCapacity, Fixed};
use mirui::surface::framebuf::FramebufSurface;
use mirui::ui::widgets::progress_bar::ValueChanged;
use mirui::ui::{ComputedRect, IdMap};
use mirvm::{MirvmAppExt, Module, Val, VmRuntime};

const SOURCE: &str = r#"
    use mirui::ui::widgets::progress_bar::ValueChanged;

    #[model(export)]
    struct Seen {
        #[observe]
        value: Fixed,
        #[observe]
        previous: Fixed,
    }

    #[model]
    impl Seen {
        fn record(&mut self, value: Fixed, previous: Fixed) {
            self.value = value;
            self.previous = previous;
        }
    }

    #[event]
    fn changed(seen: model!(Seen), input: event!(ValueChanged)) {
        seen.record(input.new, input.old);
    }

    #[compose(export)]
    fn panel(seen: model!(Seen)) -> Entity {
        ui! {
            ProgressBar (id: "bar", width: 100, height: 8)
                on ValueChanged(changed::callback(seen.clone()))
        }
    }
"#;

#[test]
fn progress_bar_binds_value_changed() {
    let module =
        Module::from_mrvm(Compiler::new().compile_str(SOURCE).unwrap().mrvm_bytes).unwrap();
    let mut app = App::builder(FramebufSurface::headless(100, 8))
        .with_config(
            AppConfig::default().with_event_capacity(
                EventCapacity::new()
                    .commands(mirui::ecs::CommandCapacity::new().emit::<ValueChanged>(1))
                    .notifications::<ValueChanged>(1)
                    .flush_limit(1),
            ),
        )
        .build();
    app.with_default_systems();
    let root = app.spawn_root().id();
    let id = app.load_module(&module).unwrap().id();
    let slot = app.module_model_slot(id, "Seen").unwrap();
    VmRuntime::mount(&mut app.world, root, id, "panel", &[]).unwrap();
    app.step();

    let bar = app.world.resource::<IdMap>().unwrap().get("bar").unwrap();
    let rect = app.world.get::<ComputedRect>(bar).unwrap().0;
    mirui::__macro_support::dispatch_entity_gesture(
        &mut app.world,
        &GestureEvent::Tap {
            x: rect.x + rect.w / Fixed::from_int(4),
            y: rect.y,
            target: bar,
        },
        1,
    )
    .unwrap();
    app.step();

    assert_eq!(
        app.read_model_field(slot, "value").unwrap(),
        Val::fixed(Fixed::from_ratio(1, 4))
    );
    assert_eq!(
        app.read_model_field(slot, "previous").unwrap(),
        Val::fixed(Fixed::ZERO)
    );
}
