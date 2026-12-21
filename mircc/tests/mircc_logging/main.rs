//! The log macros in a typed module record what the native macros record:
//! the same level, target (`module_path!()` unless `target:` names one)
//! and text, through the same gate, which skips a disabled level.

pub(crate) static LOG_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

mod log_entry;

use std::rc::Rc;
use std::sync::{Arc, Mutex};

use mircc::frontend::{self, Input};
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
        target.starts_with("mircc_logging") && std::thread::current().id() == self.thread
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
use mirui::{debug, error, info, trace, warn};

fn probe() -> i32 {
    let n = 7;
    warn!("n = {}", n);
    error!(target: "mircc_logging::errors", "n = {n}");
    info!("plain");
    debug!(target: "mircc_logging", "{:?}", n);
    trace!("{}", n,);
    inner::note(n);
    n
}

mod inner {
    pub fn note(n: i32) {
        mirui::warn!("inner {}", n);
    }
}
"#;

mod inner {
    pub fn note(n: i32) {
        mirui::warn!("inner {}", n);
    }
}

fn run(source: &str) -> i32 {
    let apis = frontend::catalog_apis(&[]);
    let input = Input::Text {
        path: std::path::Path::new("mircc_logging.rs"),
        text: source,
    };
    let program = frontend::program(&input, &apis).unwrap_or_else(|e| panic!("{e}"));
    let module = frontend::codegen(&program, &apis).unwrap_or_else(|e| panic!("{e}"));
    let index = module
        .functions
        .iter()
        .position(|f| f.name == "probe" || f.name.ends_with("::probe"))
        .expect("probe");
    let mut builder = ModuleBuilder::new().with_module_name("mircc_logging");
    module.emit_into(&mut builder, 0).unwrap();
    let mut app = App::headless(16, 16);
    app.world.insert_resource(VmRuntime::new());
    let id = VmRuntime::load_mrvm(&mut app.world, Rc::from(builder.encode())).expect("load");
    let mut out = [Val::UNIT];
    VmRuntime::call_slots(&mut app.world, id, FnId(index as u16), &[], &mut out).expect("call");
    out[0].data as i32
}

#[test]
fn module_records_match_the_native_macros() {
    let _guard = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let records = Records::default();
    mirui::core::log::install_sink(Box::new(Capture {
        records: records.clone(),
        thread: std::thread::current().id(),
    }));
    mirui::core::log::set_max_level(Level::Info);

    let n = 7;
    mirui::warn!("n = {}", n);
    mirui::error!(target: "mircc_logging::errors", "n = {n}");
    mirui::info!("plain");
    mirui::debug!(target: "mircc_logging", "{:?}", n);
    mirui::trace!("{}", n,);
    inner::note(n);
    let native = std::mem::take(&mut *records.lock().unwrap());
    assert_eq!(
        native.len(),
        4,
        "Debug and Trace are above the runtime level"
    );

    assert_eq!(run(SOURCE), 7);
    assert_eq!(*records.lock().unwrap(), native);
}
