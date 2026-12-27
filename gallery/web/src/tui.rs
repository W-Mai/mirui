//! Live WebAssembly TUI bridge: runs real `mirui::app::App<MemoryTuiSurface, TuiRendererFactory>`
//! sessions and streams real `AnsiDiffEncoder` VT100/SGR bytes to `xterm.js` while decoding
//! `xterm.js` `onData` keyboard + SGR-1006 mouse sequences back into `mirui::surface::InputEvent`.

use alloc::collections::VecDeque;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use core::cell::RefCell;

use gallery::mirui::app::App;
use gallery::mirui::core::i18n::{I18n, Locale};
use gallery::mirui::gallery::demos::workbench::{self, WorkbenchSession};
use gallery::mirui::input::event::input::InputEvent;
use gallery::mirui::render::backends::tui::TuiRendererFactory;
use gallery::mirui::surface::framebuf::InputSource;
use gallery::mirui::surface::{
    CellGrid, MemoryTuiSurface, TuiColor, TuiGraphics, TuiSurfaceBuilder,
};
use gallery::tui_vt_input::VtInputDecoder;
use wasm_bindgen::prelude::*;

struct WasmTuiInput {
    queue: Rc<RefCell<VecDeque<InputEvent>>>,
}

impl InputSource for WasmTuiInput {
    fn poll(&mut self) -> Option<InputEvent> {
        self.queue.borrow_mut().pop_front()
    }
}

#[derive(Default)]
struct AnsiCapture {
    frame: String,
    last_bytes: usize,
    total_bytes: u64,
    frames: u64,
    idle_frames: u64,
}

struct CaptureFlush {
    capture: Rc<RefCell<AnsiCapture>>,
}

impl gallery::mirui::surface::TuiFlushHandler for CaptureFlush {
    fn on_flush(
        &mut self,
        _grid: CellGrid<'_>,
        ansi: &[u8],
    ) -> Result<(), gallery::mirui::render::RenderError> {
        if let Ok(text) = core::str::from_utf8(ansi) {
            let mut cap = self.capture.borrow_mut();
            cap.frame.push_str(text);
        }
        Ok(())
    }
}

type WasmTuiSurface = MemoryTuiSurface<WasmTuiInput, CaptureFlush>;
type WasmTuiApp = App<WasmTuiSurface, TuiRendererFactory>;

struct ActiveTuiSession {
    app: WasmTuiApp,
    input_queue: Rc<RefCell<VecDeque<InputEvent>>>,
    decoder: VtInputDecoder,
    capture: Rc<RefCell<AnsiCapture>>,
    cols: u16,
    rows: u16,
}

thread_local! {
    static TUI_SESSION: RefCell<Option<ActiveTuiSession>> = const { RefCell::new(None) };
}

fn parse_color_mode(mode: &str) -> TuiColor {
    match mode {
        "ansi256" | "256" => TuiColor::Ansi256,
        "ansi16" | "16" => TuiColor::Ansi16,
        "mono" | "monochrome" => TuiColor::Monochrome,
        _ => TuiColor::TrueColor,
    }
}

fn parse_graphics_mode(mode: &str) -> TuiGraphics {
    match mode {
        "braille" => TuiGraphics::Braille,
        "off" => TuiGraphics::Off,
        "placeholder" => TuiGraphics::Placeholder,
        _ => TuiGraphics::HalfBlock,
    }
}

fn take_captured_frame(session: &mut ActiveTuiSession) -> String {
    let mut cap = session.capture.borrow_mut();
    let out = core::mem::take(&mut cap.frame);
    let len = out.len();
    cap.last_bytes = len;
    cap.frames = cap.frames.saturating_add(1);
    if len == 0 {
        cap.idle_frames = cap.idle_frames.saturating_add(1);
    } else {
        cap.total_bytes = cap.total_bytes.saturating_add(len as u64);
    }
    out
}

pub(crate) fn sync_locale(locale: Locale) {
    TUI_SESSION.with(|slot| {
        if let Some(session) = slot.borrow().as_ref()
            && let Some(i18n) = session.app.world.resource::<I18n>()
        {
            i18n.set_locale(locale);
        }
    });
}

pub(crate) fn sync_theme(dark: bool) {
    TUI_SESSION.with(|slot| {
        if let Some(session) = slot.borrow_mut().as_mut()
            && let Some(id) = gallery::appearance_theme_id(session.app.theme().id().as_str(), dark)
        {
            let _ = session.app.set_theme(id);
        }
    });
}

#[wasm_bindgen]
pub fn tui_start(
    slug: &str,
    cols: u16,
    rows: u16,
    dark: bool,
    color_mode: &str,
    graphics_mode: &str,
) -> String {
    start_terminal(slug, cols, rows, dark, color_mode, graphics_mode, None)
}

/// Start both native views of the manual's split workbench in this frame.
#[wasm_bindgen]
pub fn workbench_compare_start(cols: u16, rows: u16, dark: bool) -> String {
    let session = WorkbenchSession::new();
    if !super::replace_canvas(|backend| {
        backend.set_logical_size(Some(workbench::VIEWPORT));
        let mut app =
            gallery::demo_app_with_renderer("workbench", backend, gallery::configured_factory());
        let root = app.spawn_root().id();
        session.setup_app(&mut app, root);
        app.set_root(root);
        super::apply_locale(&app);
        super::apply_appearance(&mut app);
        app.prepare_text_layout().expect("prepare workbench layout");
        app
    }) {
        return String::new();
    }
    start_terminal(
        "tui_ops",
        cols,
        rows,
        dark,
        "truecolor",
        "halfblock",
        Some(&session),
    )
}

fn start_terminal(
    slug: &str,
    cols: u16,
    rows: u16,
    dark: bool,
    color_mode: &str,
    graphics_mode: &str,
    comparison: Option<&WorkbenchSession>,
) -> String {
    // Always clear any prior TUI session first so an unknown slug or error can
    // never leave a previous demo ticking or responding to stale resize events.
    TUI_SESSION.with(|slot| {
        let _ = slot.borrow_mut().take();
    });

    let cols = cols.clamp(40, 240);
    let rows = rows.clamp(12, 80);
    let input_queue = Rc::new(RefCell::new(VecDeque::with_capacity(64)));
    let capture = Rc::new(RefCell::new(AnsiCapture::default()));

    let surface = MemoryTuiSurface::builder(cols, rows)
        .color(parse_color_mode(color_mode))
        .graphics(parse_graphics_mode(graphics_mode))
        .input(WasmTuiInput {
            queue: input_queue.clone(),
        })
        .flush_handler(CaptureFlush {
            capture: capture.clone(),
        })
        .record_ansi_log(false)
        .build();

    let mut app = gallery::demo_app(slug, surface);
    let root = if let Some(session) = comparison {
        let root = app.spawn_root().id();
        session.setup_app(&mut app, root);
        root
    } else if let Some(root) = gallery::setup_demo(slug, &mut app) {
        root
    } else {
        return String::new();
    };
    app.set_root(root);

    let locale = super::current_locale();
    if let Some(i18n) = app.world.resource::<I18n>() {
        i18n.set_locale(locale);
    }
    if let Some(id) = gallery::appearance_theme_id(app.theme().id().as_str(), dark) {
        let _ = app.set_theme(id);
    }
    let _ = app.prepare_text_layout();

    // Prime initial reactive layout and render the first full ANSI frame.
    let _ = app.try_step();
    if capture.borrow().frame.is_empty() {
        let _ = app.render();
    }

    let mut session = ActiveTuiSession {
        app,
        input_queue,
        decoder: VtInputDecoder::new(),
        capture,
        cols,
        rows,
    };
    let first_frame = take_captured_frame(&mut session);
    TUI_SESSION.with(|slot| *slot.borrow_mut() = Some(session));
    first_frame
}

#[wasm_bindgen]
pub fn tui_stop() {
    TUI_SESSION.with(|slot| {
        let _ = slot.borrow_mut().take();
    });
}

#[wasm_bindgen]
pub fn tui_is_active() -> bool {
    TUI_SESSION.with(|slot| slot.borrow().is_some())
}

#[wasm_bindgen]
pub fn tui_feed_input(data: &str) {
    if data.is_empty() {
        return;
    }
    TUI_SESSION.with(|slot| {
        if let Some(session) = slot.borrow_mut().as_mut() {
            let mut queue = session.input_queue.borrow_mut();
            session.decoder.decode(data, &mut queue);
        }
    });
}

#[wasm_bindgen]
pub fn tui_tick() -> String {
    TUI_SESSION.with(|slot| {
        let mut guard = slot.borrow_mut();
        let Some(session) = guard.as_mut() else {
            return String::new();
        };
        let outcome = session.app.try_step();
        let frame = take_captured_frame(session);
        if matches!(outcome, Ok(gallery::mirui::app::StepOutcome::Quit)) {
            *guard = None;
        }
        frame
    })
}

#[wasm_bindgen]
pub fn tui_resize(cols: u16, rows: u16) -> String {
    let cols = cols.clamp(40, 240);
    let rows = rows.clamp(12, 80);
    TUI_SESSION.with(|slot| {
        let mut guard = slot.borrow_mut();
        let Some(session) = guard.as_mut() else {
            return String::new();
        };
        session.cols = cols;
        session.rows = rows;
        session.app.backend.set_size(cols, rows);
        let _ = session.app.try_step();
        if session.capture.borrow().frame.is_empty() {
            let _ = session.app.render();
        }
        take_captured_frame(session)
    })
}

#[wasm_bindgen]
pub fn tui_set_theme(dark: bool) -> String {
    TUI_SESSION.with(|slot| {
        let mut guard = slot.borrow_mut();
        let Some(session) = guard.as_mut() else {
            return String::new();
        };
        if let Some(id) = gallery::appearance_theme_id(session.app.theme().id().as_str(), dark) {
            let _ = session.app.set_theme(id);
            let _ = session.app.render();
        }
        take_captured_frame(session)
    })
}

#[wasm_bindgen]
pub fn tui_set_color(mode: &str) -> String {
    let color = parse_color_mode(mode);
    TUI_SESSION.with(|slot| {
        let mut guard = slot.borrow_mut();
        let Some(session) = guard.as_mut() else {
            return String::new();
        };
        session.app.backend.set_color(color);
        let _ = session.app.render();
        take_captured_frame(session)
    })
}

#[wasm_bindgen]
pub fn tui_set_graphics(mode: &str) -> String {
    let graphics = parse_graphics_mode(mode);
    TUI_SESSION.with(|slot| {
        let mut guard = slot.borrow_mut();
        let Some(session) = guard.as_mut() else {
            return String::new();
        };
        session.app.backend.set_graphics(graphics);
        let _ = session.app.render();
        take_captured_frame(session)
    })
}

#[wasm_bindgen]
pub fn tui_appearance_dark() -> Option<bool> {
    TUI_SESSION.with(|slot| {
        let guard = slot.borrow();
        let session = guard.as_ref()?;
        let id = session.app.theme().id().as_str();
        gallery::appearance_theme_id(id, true).map(|dark| dark == id)
    })
}

#[wasm_bindgen]
pub fn tui_stats_json() -> String {
    TUI_SESSION.with(|slot| {
        let guard = slot.borrow();
        let Some(session) = guard.as_ref() else {
            return String::from(
                "{\"cols\":0,\"rows\":0,\"lastBytes\":0,\"totalBytes\":0,\"idle\":true,\"frames\":0}",
            );
        };
        let cap = session.capture.borrow();
        format!(
            "{{\"cols\":{},\"rows\":{},\"lastBytes\":{},\"totalBytes\":{},\"idle\":{},\"frames\":{}}}",
            session.cols,
            session.rows,
            cap.last_bytes,
            cap.total_bytes,
            if cap.last_bytes == 0 { "true" } else { "false" },
            cap.frames,
        )
    })
}
