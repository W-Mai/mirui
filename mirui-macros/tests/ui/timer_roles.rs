use mirui::app::App;
use mirui::ecs::Component;
use mirui_macros::{model, timer};

struct Marker;

impl Component for Marker {}

#[model]
struct Counter {
    value: u32,
}

#[model]
impl Counter {
    fn advance(&mut self) {
        self.value += 1;
    }
}

#[timer(after = 10)]
#[doc = "A typed timer."]
#[cfg_attr(all(), cfg(all()), doc = "Timer callback.", inline)]
fn once(timer: entity!(), commands: commands!()) {
    commands.insert(timer, Marker);
}

#[timer(every = 20, export)]
fn periodic(counter: model!(Counter), timer: entity!(), commands: commands!()) {
    counter.advance();
    commands.remove::<Marker>(timer);
}

mod nested {
    const PERIOD: u32 = 20;

    #[mirui::timer(every = self::PERIOD)]
    pub fn relative(counter: model!(super::Counter), timer: entity!()) {
        counter.advance();
        let _ = timer;
    }
}

#[timer(repeat = (3, 30), export)]
fn bounded_count() {}

#[timer(until = (120, 40))]
fn bounded_deadline() {}

#[timer(after = 10)]
#[cfg_attr(all(), cfg(any()), doc = "Disabled timer.", inline)]
fn disabled(counter: model!(UnknownType)) {
    unresolved_when_enabled(counter);
}

fn main() {
    let mut app = App::headless(32, 32);
    let counter = app.add_model(Counter { value: 0 }).finish();
    app.add_timer(once::timer());
    app.add_timer(periodic::timer(counter));
    let counter = app.add_model(Counter { value: 0 }).finish();
    app.add_timer(nested::relative::timer(counter));
    app.add_timer(bounded_count::timer());
    app.add_timer(bounded_deadline::timer());
}
