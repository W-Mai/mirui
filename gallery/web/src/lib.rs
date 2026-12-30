#![cfg(target_arch = "wasm32")]

use gallery::{DEMOS, lookup_demo};
use wasm_bindgen::prelude::*;

extern crate alloc;

mod chord;
mod tui;

use alloc::rc::Rc;
use core::cell::RefCell;
use gallery::mirui::audio::{AudioHandle, AudioOutputState};
use gallery::mirui::core::i18n::{I18n, Locale};

type WebApp = gallery::mirui::app::App<gallery::ActiveSurface, gallery::ActiveFactory>;
const DEFAULT_DEMO: &str = "orbit_console";
const HOME_DEMO: &str = "iris";

thread_local! {
    static APP: RefCell<Option<Rc<RefCell<Option<WebApp>>>>> = const { RefCell::new(None) };
    /// Parked main canvas application while an interactive TUI demo occupies focus mode.
    static APP_PARKED: RefCell<Option<WebApp>> = const { RefCell::new(None) };
    /// The homepage's game pane runs a second application on its own canvas.
    static PLAY: RefCell<Option<Rc<RefCell<Option<WebApp>>>>> = const { RefCell::new(None) };
    /// The game pane's application while paused; its frame loop idles without it.
    static PLAY_PARKED: RefCell<Option<WebApp>> = const { RefCell::new(None) };
    static DARK: core::cell::Cell<bool> = const { core::cell::Cell::new(true) };
    /// The page language; every application follows it.
    static LOCALE: core::cell::Cell<Locale> = const { core::cell::Cell::new(Locale::EnUs) };
}

pub(crate) fn current_locale() -> Locale {
    LOCALE.with(|locale| locale.get())
}

fn apply_locale(app: &WebApp) {
    if let Some(i18n) = app.world.resource::<I18n>() {
        i18n.set_locale(LOCALE.with(|locale| locale.get()));
    }
}

fn apply_appearance(app: &mut WebApp) {
    if let Some(id) =
        gallery::appearance_theme_id(app.theme().id().as_str(), DARK.with(|v| v.get()))
    {
        app.set_theme(id)
            .expect("active appearance family is registered");
    }
}

fn build_app_for(demo: &gallery::DemoEntry, backend: gallery::ActiveSurface) -> WebApp {
    let mut app =
        gallery::demo_app_with_renderer(demo.slug, backend, gallery::configured_factory());
    let audio_bank = match demo.slug {
        "shell_town" => Some(gallery::mirui::gallery::demos::shell_town::audio_bank()),
        "marble_workshop" => Some(gallery::mirui::gallery::demos::marble_workshop::audio_bank()),
        "marble_play" => Some(gallery::mirui::gallery::demos::marble_play::audio_bank()),
        "nearby" => Some(gallery::mirui::gallery::demos::nearby::audio_bank()),
        "flux_run" | "flux_run_compact" => Some(gallery::demos::flux_run::audio_bank()),
        "continuum" | "continuum_compact" => Some(gallery::demos::continuum::audio_bank()),
        _ => None,
    };
    if let Some(bank) = audio_bank {
        app.add_plugin(gallery::mirui::app::plugins::AudioPlugin::new(
            gallery::mirui::audio::WebAudioSink::new(),
            bank,
        ));
    }
    let root = {
        apply_locale(&app);
        let mut setup = gallery::Setup { app: &mut app };
        (demo.setup)(&mut setup)
    };
    app.set_root(root);
    apply_appearance(&mut app);
    // A demo may install its own translation table while it sets up.
    apply_locale(&app);
    app.prepare_text_layout()
        .expect("prepare Web Gallery text layout capacity");
    app
}

fn build_backend_parity_app(backend: gallery::ActiveSurface) -> WebApp {
    let mut app = gallery::assemble_app(
        gallery::mirui::app::App::builder(backend),
        gallery::configured_factory(),
    );
    gallery::backend_parity::build(&mut app);
    app
}

fn prefers_dark() -> bool {
    web_sys::window()
        .and_then(|w| w.match_media("(prefers-color-scheme: dark)").ok().flatten())
        .map(|m| m.matches())
        .unwrap_or(true)
}

/// The language the page shell chose: `<html lang>`, set before the wasm loads.
fn page_locale() -> Locale {
    web_sys::window()
        .and_then(|window| window.document())
        .and_then(|document| document.document_element())
        .and_then(|root| root.get_attribute("lang"))
        .and_then(|tag| Locale::from_tag(&tag))
        .unwrap_or(Locale::EnUs)
}

/// Switches every running application to the page language (`zh` or `en`).
#[wasm_bindgen]
pub fn set_locale(tag: &str) {
    let Some(locale) = Locale::from_tag(tag) else {
        return;
    };
    LOCALE.with(|slot| slot.set(locale));
    for cell in [APP.with(|slot| slot.borrow().clone()), play_cell()]
        .into_iter()
        .flatten()
    {
        if let Some(app) = cell.borrow().as_ref() {
            apply_locale(app);
        }
    }
    PLAY_PARKED.with(|slot| {
        if let Some(app) = slot.borrow().as_ref() {
            apply_locale(app);
        }
    });
    APP_PARKED.with(|slot| {
        if let Some(app) = slot.borrow().as_ref() {
            apply_locale(app);
        }
    });
    tui::sync_locale(locale);
}

#[wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();

    if web_sys::window()
        .and_then(|window| window.location().pathname().ok())
        .is_some_and(|path| path.trim_end_matches('/').ends_with("/chord-prompter"))
    {
        return;
    }

    DARK.with(|d| d.set(prefers_dark()));
    LOCALE.with(|locale| locale.set(page_locale()));
    let slug = read_demo_query().unwrap_or_else(|| HOME_DEMO.to_string());
    let backend = gallery::grab_canvas();
    let app = if backend_parity_enabled() {
        build_backend_parity_app(backend)
    } else {
        let requested = lookup_demo(&slug);
        let initial_canvas_demo = requested
            .filter(|demo| demo.category != "TUI")
            .unwrap_or_else(|| lookup_demo(HOME_DEMO).expect("home demo registered"));
        build_app_for(initial_canvas_demo, backend)
    };
    let cell = Rc::new(RefCell::new(Some(app)));
    APP.with(|slot| *slot.borrow_mut() = Some(cell.clone()));
    gallery::mirui::app::Runner::<gallery::ActiveSurface, gallery::ActiveFactory>::drive_animation_frame(cell);
}

#[wasm_bindgen]
pub fn default_demo_slug() -> String {
    DEFAULT_DEMO.to_string()
}

#[wasm_bindgen]
pub fn home_demo_slug() -> String {
    HOME_DEMO.to_string()
}

#[wasm_bindgen]
pub fn set_theme(theme_id: &str) {
    let theme_id = match theme_id {
        "dark" => "dark",
        "light" => "light",
        gallery::mirui::gallery::showcase_theme::DARK_ID => {
            gallery::mirui::gallery::showcase_theme::DARK_ID
        }
        gallery::mirui::gallery::showcase_theme::LIGHT_ID => {
            gallery::mirui::gallery::showcase_theme::LIGHT_ID
        }
        _ => return,
    };
    DARK.with(|dark| dark.set(matches!(theme_id, "dark" | "showcase-dark")));
    for cell in [APP.with(|slot| slot.borrow().clone()), play_cell()]
        .into_iter()
        .flatten()
    {
        if let Some(app) = cell.borrow_mut().as_mut() {
            apply_appearance(app);
        }
    }
    PLAY_PARKED.with(|slot| {
        if let Some(app) = slot.borrow_mut().as_mut() {
            apply_appearance(app);
        }
    });
    APP_PARKED.with(|slot| {
        if let Some(app) = slot.borrow_mut().as_mut() {
            apply_appearance(app);
        }
    });
    tui::sync_theme(matches!(theme_id, "dark" | "showcase-dark"));
}

fn play_cell() -> Option<Rc<RefCell<Option<WebApp>>>> {
    PLAY.with(|slot| slot.borrow().clone())
}

/// Starts a demo on another canvas, next to the main application.
#[wasm_bindgen]
pub fn play_start(canvas_id: &str, slug: &str) -> bool {
    if play_cell().is_some() {
        return play_switch(slug);
    }
    let Some(demo) = lookup_demo(slug) else {
        return false;
    };
    let Some(backend) = gallery::grab_canvas_by_id(canvas_id) else {
        return false;
    };
    let cell = Rc::new(RefCell::new(Some(build_app_for(demo, backend))));
    PLAY.with(|slot| *slot.borrow_mut() = Some(cell.clone()));
    gallery::mirui::app::Runner::<gallery::ActiveSurface, gallery::ActiveFactory>::drive_animation_frame(cell);
    true
}

/// Replaces the game pane's demo, keeping it paused if it was.
#[wasm_bindgen]
pub fn play_switch(slug: &str) -> bool {
    let Some(demo) = lookup_demo(slug) else {
        return false;
    };
    let Some(cell) = play_cell() else {
        return false;
    };
    let parked = PLAY_PARKED.with(|slot| slot.borrow_mut().take());
    let paused = parked.is_some();
    let Some(old) = parked.or_else(|| cell.borrow_mut().take()) else {
        return false;
    };
    let mut backend = old.into_backend();
    backend.reset_size_control();
    let app = build_app_for(demo, backend);
    if paused {
        PLAY_PARKED.with(|slot| *slot.borrow_mut() = Some(app));
    } else {
        *cell.borrow_mut() = Some(app);
    }
    true
}

#[wasm_bindgen]
pub fn play_set_logical_size(width: u16, height: u16) {
    let size = (width > 0 && height > 0).then_some((width, height));
    if let Some(cell) = play_cell()
        && let Some(app) = cell.borrow().as_ref()
    {
        app.backend.set_logical_size(size);
        return;
    }
    PLAY_PARKED.with(|slot| {
        if let Some(app) = slot.borrow().as_ref() {
            app.backend.set_logical_size(size);
        }
    });
}

/// Paused, the game pane keeps its last frame and stops ticking.
#[wasm_bindgen]
pub fn play_set_paused(paused: bool) {
    let Some(cell) = play_cell() else {
        return;
    };
    PLAY_PARKED.with(|slot| {
        let mut parked = slot.borrow_mut();
        if paused {
            if parked.is_none() {
                *parked = cell.borrow_mut().take();
            }
        } else if let Some(app) = parked.take() {
            *cell.borrow_mut() = Some(app);
        }
    });
}

/// Paused, the main canvas keeps its last frame and stops ticking (used while an interactive
/// TUI terminal session occupies the stage).
#[wasm_bindgen]
pub fn canvas_set_paused(paused: bool) {
    let Some(cell) = APP.with(|slot| slot.borrow().clone()) else {
        return;
    };
    APP_PARKED.with(|slot| {
        let mut parked = slot.borrow_mut();
        if paused {
            if parked.is_none() {
                *parked = cell.borrow_mut().take();
            }
        } else if let Some(app) = parked.take() {
            *cell.borrow_mut() = Some(app);
        }
    });
}

#[wasm_bindgen]
pub fn switch_demo(slug: &str) {
    let Some(demo) = lookup_demo(slug) else {
        return;
    };
    if demo.category == "TUI" {
        return;
    }
    replace_canvas(|backend| build_app_for(demo, backend));
}

fn replace_canvas(build: impl FnOnce(gallery::ActiveSurface) -> WebApp) -> bool {
    let cell = APP.with(|slot| slot.borrow().clone());
    let Some(cell) = cell else { return false };
    let parked = APP_PARKED.with(|slot| slot.borrow_mut().take());
    let paused = parked.is_some();
    let Some(old) = parked.or_else(|| cell.borrow_mut().take()) else {
        return false;
    };
    let mut backend = old.into_backend();
    backend.reset_size_control();
    let app = build(backend);
    if paused {
        APP_PARKED.with(|slot| *slot.borrow_mut() = Some(app));
    } else {
        *cell.borrow_mut() = Some(app);
    }
    true
}

#[wasm_bindgen]
pub fn set_canvas_logical_size(width: u16, height: u16) {
    let size = (width > 0 && height > 0).then_some((width, height));
    if let Some(cell) = APP.with(|slot| slot.borrow().clone())
        && let Some(app) = cell.borrow().as_ref()
    {
        app.backend.set_logical_size(size);
        return;
    }
    APP_PARKED.with(|slot| {
        if let Some(app) = slot.borrow().as_ref() {
            app.backend.set_logical_size(size);
        }
    });
}

/// Immediately advance and paint one frame on the active main GUI canvas so
/// View Transitions (`TUI -> GUI` or `home -> focus`) capture the freshly
/// rendered canvas instead of a stale or blank buffer.
#[wasm_bindgen]
pub fn render_canvas_now() {
    let _ = with_active_app(|app| {
        let _ = app.try_step();
    });
}

fn with_active_app<R>(f: impl FnOnce(&mut WebApp) -> R) -> Option<R> {
    let cell = APP.with(|slot| slot.borrow().clone())?;
    let mut app = cell.borrow_mut();
    let app = app.as_mut()?;
    Some(f(app))
}

/// The primary application's own appearance: `Some(true)` on the dark member
/// of a host family, `Some(false)` on the light one, `None` on a custom
/// palette. The page polls it to follow a demo that switches theme itself,
/// such as Glass Light Toggle flipped by hand.
#[wasm_bindgen]
pub fn app_appearance_dark() -> Option<bool> {
    with_active_app(|app| {
        let id = app.theme().id().as_str();
        gallery::appearance_theme_id(id, true).map(|dark| dark == id)
    })
    .flatten()
}

fn with_audio<R>(f: impl FnOnce(AudioHandle) -> R) -> Option<R> {
    with_active_app(|app| app.audio().map(f))?
}

#[wasm_bindgen]
pub fn audio_available() -> bool {
    with_active_app(|app| app.audio().is_some()).unwrap_or(false)
}

#[wasm_bindgen]
pub fn audio_muted() -> bool {
    with_audio(|audio| audio.state().is_some_and(|state| state.muted)).unwrap_or(false)
}

#[wasm_bindgen]
pub fn audio_ready() -> bool {
    with_audio(|audio| {
        audio
            .state()
            .is_some_and(|state| state.output == AudioOutputState::Ready)
    })
    .unwrap_or(false)
}

#[wasm_bindgen]
pub fn notify_audio_interaction() {
    let _ = with_active_app(|app| app.notify_host_interaction());
}

#[wasm_bindgen]
pub fn set_audio_muted(muted: bool) -> bool {
    with_active_app(|app| {
        if !muted {
            app.notify_host_interaction();
        }
        if let Some(audio) = app.audio() {
            let _ = audio.set_muted(muted);
        }
        app.audio()
            .and_then(|audio| audio.state())
            .is_some_and(|state| state.muted)
    })
    .unwrap_or(false)
}

#[wasm_bindgen]
pub fn toggle_audio_muted() -> bool {
    with_active_app(|app| {
        let muted = app
            .audio()
            .and_then(|audio| audio.state())
            .is_some_and(|state| state.muted);
        if muted {
            app.notify_host_interaction();
        }
        if let Some(audio) = app.audio() {
            let _ = audio.set_muted(!muted);
        }
        app.audio()
            .and_then(|audio| audio.state())
            .is_some_and(|state| state.muted)
    })
    .unwrap_or(false)
}

fn read_demo_query() -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    let trimmed = search.trim_start_matches('?');
    for pair in trimmed.split('&') {
        let mut parts = pair.splitn(2, '=');
        if parts.next() == Some("demo")
            && let Some(value) = parts.next()
        {
            return js_sys::decode_uri_component(value)
                .ok()
                .map(|s| s.as_string().unwrap_or_default());
        }
    }
    None
}

fn backend_parity_enabled() -> bool {
    let Some(search) = web_sys::window().and_then(|window| window.location().search().ok()) else {
        return false;
    };
    search.trim_start_matches('?').split('&').any(|pair| {
        let mut parts = pair.splitn(2, '=');
        parts.next() == Some("backend_parity") && parts.next() == Some("1")
    })
}

#[wasm_bindgen]
pub fn demo_source(slug: &str) -> String {
    lookup_demo(slug)
        .map(|d| d.source.to_string())
        .unwrap_or_default()
}

#[wasm_bindgen]
pub fn demo_source_focus(slug: &str) -> String {
    lookup_demo(slug)
        .map(|d| gallery::extract_focus(d.source))
        .unwrap_or_default()
}

#[wasm_bindgen]
pub fn demo_catalog_json() -> String {
    let mut out = String::from("[");
    for (index, demo) in DEMOS.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let (dark_theme, light_theme) = ("dark", "light");
        let bound = |value: Option<u16>| {
            value
                .map(|value| value.to_string())
                .unwrap_or_else(|| "null".to_string())
        };
        out.push_str(&alloc::format!(
            "{{\"slug\":\"{}\",\"label\":\"{}\",\"category\":\"{}\",\"isTui\":{},\"minWidth\":{},\"minHeight\":{},\"maxWidth\":{},\"maxHeight\":{},\"preferredWidth\":{},\"preferredHeight\":{},\"darkTheme\":\"{}\",\"lightTheme\":\"{}\"}}",
            json_escape(demo.slug),
            json_escape(demo.label),
            json_escape(demo.category),
            if demo.category == "TUI" { "true" } else { "false" },
            bound(demo.size.min_width),
            bound(demo.size.min_height),
            bound(demo.size.max_width),
            bound(demo.size.max_height),
            bound(demo.preferred_size.map(|size| size.0)),
            bound(demo.preferred_size.map(|size| size.1)),
            json_escape(dark_theme),
            json_escape(light_theme),
        ));
    }
    out.push(']');
    out
}

fn json_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if ch.is_control() => {
                use core::fmt::Write;
                let _ = write!(out, "\\u{:04x}", ch as u32);
            }
            ch => out.push(ch),
        }
    }
    out
}
