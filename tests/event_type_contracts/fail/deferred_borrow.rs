use mirui::__macro_support::{AppContext, DeferredCommands, deferred_event_callback};
use mirui::input::event::input::Key;
use std::cell::RefCell;

fn main() {
    let retained: RefCell<Option<DeferredCommands<'static>>> = RefCell::new(None);
    unsafe {
        let _ = deferred_event_callback::<Key, AppContext, (), ()>(
            "escape-commands",
            &[],
            move |(), _, (), _scope, commands| *retained.borrow_mut() = Some(commands),
        );
    }
}
