use mirui::prelude::*;
use mirui::surface::framebuf::FramebufSurface;

#[event]
fn lifecycle() {}

#[event]
fn fallback() -> bool {
    false
}

#[event]
fn deferred(commands: commands!()) -> bool {
    commands.insert_resource(7_u32);
    true
}

fn main() {
    const CAPACITY: EventCapacity =
        EventCapacity::new().commands(CommandCapacity::new().insert_resource::<u32>(1));
    let mut app = App::builder(FramebufSurface::headless(16, 16))
        .with_config(AppConfig::default().with_event_capacity(CAPACITY))
        .build();
    app.on_event(Started::EVENT, lifecycle::callback())
        .on_event(Suspended::EVENT, lifecycle::callback())
        .on_event(Resumed::EVENT, lifecycle::callback())
        .on_event(MemoryWarning::EVENT, lifecycle::callback())
        .on_event(HostInteraction::EVENT, lifecycle::callback())
        .on_event(Quit::EVENT, lifecycle::callback())
        .on_event(Key::EVENT, deferred::callback())
        .on_event(TextCommitted::EVENT, fallback::callback())
        .on_event(Wheel::EVENT, fallback::callback())
        .on_event(Rotary::EVENT, fallback::callback());
}
