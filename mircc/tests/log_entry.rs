//! A module's log records reach the same sinks through the same gate as a
//! native log macro's: `__macro_support::log_enabled` and `log`.

use std::rc::Rc;
use std::sync::{Arc, Mutex};

use mircc::new_pipeline::{self, Input};
use mirui::app::App;
use mirui::core::log::{Event, Level, Sink};
use mirvm::format::ModuleBuilder;
use mirvm::runtime::{FnId, VmRuntime};
use mirvm::val::Val;

type Records = Arc<Mutex<Vec<(Level, &'static str, String)>>>;

struct Capture {
    records: Records,
    thread: std::thread::ThreadId,
}

impl Sink for Capture {
    fn enabled(&self, _: Level, target: &'static str) -> bool {
        target.starts_with("log_entry") && std::thread::current().id() == self.thread
    }

    fn emit(&self, event: &Event<'_>) {
        self.records.lock().unwrap().push((
            event.meta.level,
            event.meta.target,
            format!("{}", event.args),
        ));
    }
}

const SOURCE: &str = r#"
use mirui::core::log::Level;

fn probe() -> i32 {
    let target = "log_entry::module";
    let n = 7;
    if mirui::__macro_support::log_enabled(Level::Warn, target) {
        mirui::__macro_support::log(Level::Warn, target, &format!("n = {}", n));
    }
    let debug = mirui::__macro_support::log_enabled(Level::Debug, target);
    mirui::__macro_support::log(Level::Debug, target, "hidden");
    debug as i32
}
"#;

fn run(source: &str) -> i32 {
    let apis = new_pipeline::catalog_apis(&[]);
    let input = Input::Text {
        path: std::path::Path::new("log_entry.rs"),
        text: source,
    };
    let program = new_pipeline::program(&input, &apis).unwrap_or_else(|e| panic!("{e}"));
    let module = new_pipeline::codegen(&program, &apis).unwrap_or_else(|e| panic!("{e}"));
    let index = module
        .functions
        .iter()
        .position(|f| f.name == "probe" || f.name.ends_with("::probe"))
        .expect("probe");
    let mut builder = ModuleBuilder::new().with_module_name("log_entry");
    module.emit_into(&mut builder, 0).unwrap();
    let mut app = App::headless(16, 16);
    app.world.insert_resource(VmRuntime::new());
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(builder.encode())).expect("load");
    let mut out = [Val::UNIT];
    VmRuntime::call_slots(&mut app.world, id, FnId(index as u16), &[], &mut out).expect("call");
    out[0].data as i32
}

#[test]
fn module_records_match_the_native_macro() {
    let records = Records::default();
    mirui::core::log::install_sink(Box::new(Capture {
        records: records.clone(),
        thread: std::thread::current().id(),
    }));
    mirui::core::log::set_max_level(Level::Info);

    let n = 7;
    mirui::warn!(target: "log_entry::native", "n = {}", n);
    mirui::debug!(target: "log_entry::native", "hidden");
    assert_eq!(run(SOURCE), 0, "Debug is above the runtime level");

    let records = records.lock().unwrap();
    assert_eq!(
        *records,
        vec![
            (Level::Warn, "log_entry::native", String::from("n = 7")),
            (Level::Warn, "log_entry::module", String::from("n = 7")),
        ]
    );
}
