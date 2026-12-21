//! Gallery shared runner. Backend chosen by feature flag (priority:
//! `web-canvas` on wasm32 > `wgpu` > `sdl-gpu` > `sdl`).
//!
//! ```no_run
//! use gallery::prelude::*;
//!
//! fn main() {
//!     gallery::run("my demo", 480, 320, |setup| {
//!         setup.app.spawn_root()
//!             .bg_color(Color::rgb(30, 30, 46))
//!             .id()
//!     });
//! }
//! ```

pub mod prelude {
    pub use mirui::prelude::*;
}

#[doc(hidden)]
pub mod backend_parity;

pub use mirui;

#[cfg(any(feature = "web-canvas", feature = "snapshot"))]
mod demo_sources;

use mirui::app::{App, RendererFactory};
use mirui::ecs::Entity;
use mirui::surface::Surface;

pub struct SetupGeneric<'a, B: Surface, F: RendererFactory<B>> {
    pub app: &'a mut App<B, F>,
}

pub struct DemoEntry {
    pub slug: &'static str,
    pub label: &'static str,
    pub category: &'static str,
    pub size: mirui::gallery::DemoSize,
    pub preferred_size: Option<(u16, u16)>,
    pub setup: fn(&mut Setup<'_>) -> Entity,
    pub source: &'static str,
}

/// Select the host appearance within the active demo's theme family. Custom palettes remain under demo control.
pub fn appearance_theme_id(active: &str, dark: bool) -> Option<&'static str> {
    match active {
        "dark" | "light" => Some(if dark { "dark" } else { "light" }),
        mirui::gallery::showcase_theme::DARK_ID | mirui::gallery::showcase_theme::LIGHT_ID => {
            Some(if dark {
                mirui::gallery::showcase_theme::DARK_ID
            } else {
                mirui::gallery::showcase_theme::LIGHT_ID
            })
        }
        mirui::gallery::showcase_theme::SAMPLE_DARK_ID
        | mirui::gallery::showcase_theme::SAMPLE_LIGHT_ID => Some(if dark {
            mirui::gallery::showcase_theme::SAMPLE_DARK_ID
        } else {
            mirui::gallery::showcase_theme::SAMPLE_LIGHT_ID
        }),
        mirui::gallery::demos::iris::DARK_ID | mirui::gallery::demos::iris::LIGHT_ID => {
            Some(if dark {
                mirui::gallery::demos::iris::DARK_ID
            } else {
                mirui::gallery::demos::iris::LIGHT_ID
            })
        }
        _ => None,
    }
}

const FOCUS_START: &str = "//~focus-start";
const FOCUS_END: &str = "//~focus-end";

/// Returns the lines inside `//~focus-start` / `//~focus-end` pairs,
/// dedented to their shallowest common indentation. Sources without
/// any marker fall back to the full text so annotation stays opt-in.
pub fn extract_focus(src: &str) -> String {
    let mut regions: Vec<&str> = Vec::new();
    let mut in_focus = false;
    for line in src.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with(FOCUS_START) {
            in_focus = true;
            continue;
        }
        if trimmed.starts_with(FOCUS_END) {
            in_focus = false;
            continue;
        }
        if in_focus {
            regions.push(line);
        }
    }

    if regions.is_empty() {
        return src.to_string();
    }

    let min_indent = regions
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);

    let mut out = String::new();
    for (i, line) in regions.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if line.trim().is_empty() {
            continue;
        }
        out.push_str(&line[min_indent..]);
    }
    out
}

#[doc(hidden)]
pub mod demos {
    pub use mirui::gallery::demos::*;

    #[cfg(feature = "flux-run")]
    pub mod flux_run {
        pub use mirui_flux_run::{audio_bank, setup_app};
        pub const DEMO_SIZE: mirui::gallery::DemoSize =
            mirui::gallery::DemoSize::at_least(320, 300);
    }

    #[cfg(feature = "flux-run")]
    pub mod flux_run_compact {
        pub use mirui_flux_run::{audio_bank, setup_compact_app as setup_app};
        pub const DEMO_SIZE: mirui::gallery::DemoSize =
            mirui::gallery::DemoSize::at_least(128, 128);
    }

    #[cfg(feature = "continuum")]
    pub mod continuum {
        pub use mirui_continuum::{audio_bank, setup_app};
        pub const DEMO_SIZE: mirui::gallery::DemoSize =
            mirui::gallery::DemoSize::at_least(320, 220);
    }

    #[cfg(feature = "continuum")]
    pub mod continuum_compact {
        pub use mirui_continuum::{audio_bank, setup_compact_app as setup_app};
        pub const DEMO_SIZE: mirui::gallery::DemoSize =
            mirui::gallery::DemoSize::at_least(128, 128);
    }

    #[cfg(feature = "pixel-flight")]
    pub mod pixel_flight {
        pub use mirui_pixel_flight::setup_app;
        pub const DEMO_SIZE: mirui::gallery::DemoSize =
            mirui::gallery::DemoSize::at_least(128, 128);
    }

    #[cfg(feature = "pixel-flight")]
    pub mod pixel_flight_compact {
        pub use mirui_pixel_flight::setup_compact_app as setup_app;
        pub const DEMO_SIZE: mirui::gallery::DemoSize = mirui::gallery::DemoSize::at_least(64, 64);
    }
}

#[macro_export]
macro_rules! register_demos {
    (@preferred) => { None };
    (@preferred $size:expr) => { Some($size) };
    (@source $module:ident) => {
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../src/gallery/demos/",
            stringify!($module),
            ".rs"
        ))
    };
    (@source $module:ident, $source:expr) => {
        $source
    };
    ( $( ($slug:literal, $label:literal, $category:literal, $module:ident $(, source = $source:expr)? $(, preferred_size = $preferred:expr)? $(, builder = $builder:ident)?) ),* $(,)? ) => {
        pub const DEMOS: &[$crate::DemoEntry] = &[
            $(
                $crate::DemoEntry {
                    slug: $slug,
                    label: $label,
                    category: $category,
                    size: $crate::demos::$module::DEMO_SIZE,
                    preferred_size: $crate::register_demos!(@preferred $($preferred)?),
                    setup: |setup| {
                        let parent = setup.app.spawn_root().id();
                        $crate::demos::$module::setup_app(setup.app, parent);
                        parent
                    },
                    source: $crate::register_demos!(@source $module $(, $source)?),
                },
            )*
        ];

        pub fn lookup_demo(slug: &str) -> Option<&'static $crate::DemoEntry> {
            DEMOS.iter().find(|d| d.slug == slug)
        }

        /// Use the demo's startup resources on any host surface.
        pub fn demo_builder<B: $crate::mirui::surface::Surface>(
            slug: &str, surface: B,
        ) -> $crate::mirui::app::AppBuilder<B> {
            match slug {
                $( $( $slug => $crate::demos::$module::$builder(surface), )? )*
                _ => $crate::mirui::app::App::builder(surface),
            }
        }

        pub fn setup_demo<B, F>(
            slug: &str,
            app: &mut $crate::mirui::app::App<B, F>,
        ) -> Option<$crate::mirui::ecs::Entity>
        where
            B: $crate::mirui::surface::Surface,
            F: $crate::mirui::app::RendererFactory<B>,
        {
            match slug {
                $(
                    $slug => {
                        let parent = app.spawn_root().id();
                        $crate::demos::$module::setup_app(app, parent);
                        Some(parent)
                    }
                )*
                _ => None,
            }
        }
    };
}

#[cfg(any(feature = "web-canvas", feature = "snapshot"))]
register_demos! {
    ("orbit_console",        "Orbit Console",        "Showcase",    orbit_console, source = demo_sources::ORBIT_CONSOLE),
    ("iris",                 "Iris",                 "Showcase",    iris, source = demo_sources::IRIS),
    ("chord_prompter",       "Chord Prompter",       "Music",       chord_prompter, source = demo_sources::CHORD_PROMPTER, preferred_size = mirui::gallery::demos::chord_prompter::VIEWPORT, builder = app_builder),
    ("layout_lab",           "Layout Lab",           "Showcase",    layout_lab, source = demo_sources::LAYOUT_LAB),
    ("typography_lab",       "Typography Lab",       "Showcase",    typography_lab, source = demo_sources::TYPOGRAPHY_LAB),
    ("curve_text",           "Kinetic Type",         "Showcase",    curve_text, source = demo_sources::KINETIC_TYPE),
    ("curve_text_compact",   "Curve Text Compact",   "Showcase",    curve_text_compact, source = demo_sources::CURVE_TEXT_COMPACT),
    ("interaction_lab",      "Interaction Lab",      "Showcase",    interaction_lab, source = demo_sources::INTERACTION_LAB),
    ("editor_lab",           "Editor Lab",           "Components",  editor_lab, source = demo_sources::EDITOR_LAB),
    ("glass_light_toggle",    "Glass Light Toggle",    "Showcase",    glass_light_toggle, source = demo_sources::GLASS_LIGHT_TOGGLE),
    ("pixel_flight",          "Pixel Flight",          "Play",        pixel_flight, source = demo_sources::PIXEL_FLIGHT, preferred_size = mirui_pixel_flight::VIEWPORT),
    ("pixel_flight_compact",  "Pixel Flight Compact",  "Play",        pixel_flight_compact, source = demo_sources::PIXEL_FLIGHT, preferred_size = mirui_pixel_flight::COMPACT_VIEWPORT),
    ("flux_run",              "Flux Run",              "Play",        flux_run, source = demo_sources::FLUX_RUN, preferred_size = mirui_flux_run::VIEWPORT),
    ("flux_run_compact",      "Flux Run Compact",      "Play",        flux_run_compact, source = demo_sources::FLUX_RUN, preferred_size = mirui_flux_run::COMPACT_VIEWPORT),
    ("continuum",             "Continuum",             "Play",        continuum, source = demo_sources::CONTINUUM, preferred_size = mirui_continuum::VIEWPORT),
    ("continuum_compact",     "Continuum Compact",     "Play",        continuum_compact, source = demo_sources::CONTINUUM, preferred_size = mirui_continuum::COMPACT_VIEWPORT),
    ("page_studio",          "Page Studio",          "Showcase",    page_studio, source = demo_sources::PAGE_STUDIO, builder = app_builder),
    ("kinetic_console",      "Kinetic Console",      "Showcase",    kinetic_console, source = demo_sources::KINETIC_CONSOLE),

    ("signal_scope",         "Signal Scope",         "Product",     signal_scope, source = demo_sources::SIGNAL_SCOPE),
    ("nearby",               "Nearby",               "Product",     nearby, source = demo_sources::NEARBY, builder = app_builder),

    (
        "marble_play",
        "Marble Play",
        "Play",
        marble_play,
        source = demo_sources::MARBLE_PLAY
    ),
    ("lumen_lab",            "Lumen Lab",            "Play",        lumen_lab, source = demo_sources::LUMEN_LAB),
    ("pixel_loom",           "Pixel Loom",           "Play",        pixel_loom, source = demo_sources::PIXEL_LOOM),
    ("moss_study",           "Moss Study",           "Play",        moss_study, source = demo_sources::MOSS_STUDY),
    ("pocket_post",          "Pocket Post",          "Play",        pocket_post, source = demo_sources::POCKET_POST),
    ("logic_circuit",        "Logic Circuit",        "Play",        logic_circuit, source = demo_sources::LOGIC_CIRCUIT),
    ("module_factory",       "Module Factory",       "Play",        module_factory, source = demo_sources::MODULE_FACTORY),
    ("orbital_mission",      "Orbital Mission",      "Play",        orbital_mission, source = demo_sources::ORBITAL_MISSION),
    ("tidal_atlas",          "Tidal Atlas",          "Play",        tidal_atlas, source = demo_sources::TIDAL_ATLAS),
    ("echo_walker",          "Echo Walker",          "Play",        echo_walker, source = demo_sources::ECHO_WALKER),
    ("twin_beacons",         "Twin Beacons",         "Play",        twin_beacons, source = demo_sources::TWIN_BEACONS),
    ("folding_ark",          "Folding Ark",          "Play",        folding_ark, source = demo_sources::FOLDING_ARK),
    ("atlas_restoration",    "Atlas Restoration",    "Play",        atlas_restoration, source = demo_sources::ATLAS_RESTORATION),

    ("niche",                "niche slots (@name)",  "Basics",      niche, source = demo_sources::NICHE),
    ("i18n",                 "i18n locale toggle",   "Basics",      i18n, source = demo_sources::I18N),

    ("animation",            "tween + ping pong",    "Animation",   animation, source = demo_sources::ANIMATION),
    ("three_body",           "three body",           "Animation",   three_body, source = demo_sources::THREE_BODY),
    ("life",                 "game of life",         "Animation",   life, source = demo_sources::LIFE),
    ("life_compact",         "life compact",         "Animation",   life_compact),
    ("particles",            "particles",            "Animation",   particles, source = demo_sources::PARTICLES),
    ("butterfly",            "butterfly",            "Animation",   butterfly, source = demo_sources::BUTTERFLY),
    ("shapes",               "shapes",               "Animation",   shapes, source = demo_sources::SHAPES),
    ("subpixel",             "subpixel motion",      "Animation",   subpixel, source = demo_sources::SUBPIXEL),
    ("spatial_anim",         "spatial anim",         "Animation",   spatial_anim, source = demo_sources::SPATIAL_ANIM),
    ("transform",            "transform",            "Animation",   transform, source = demo_sources::TRANSFORM),
    ("image_flip",           "image flip 3d",        "Animation",   image_flip, source = demo_sources::IMAGE_FLIP),
    ("flip_card",            "flip card",            "Animation",   flip_card, source = demo_sources::FLIP_CARD),
    ("book_flip",            "book flip",            "Animation",   book_flip, source = demo_sources::BOOK_FLIP),

    ("effect_panels",        "effect panels",        "Effects",     effect_panels, source = demo_sources::EFFECT_PANELS, builder = app_builder),
    ("effect_glass",         "effect glass",         "Effects",     effect_glass, source = demo_sources::EFFECT_GLASS, builder = app_builder),
    ("offscreen",            "offscreen render",     "Effects",     offscreen, source = demo_sources::OFFSCREEN, builder = app_builder),
    ("offscreen_modal",      "offscreen modal",      "Effects",     offscreen_modal, source = demo_sources::OFFSCREEN_MODAL, builder = app_builder),
    ("custom_view",          "custom view (Diamond)","Effects",     custom_view, source = demo_sources::CUSTOM_VIEW),
    ("vector_mandala",       "vector mandala",       "Effects",     vector_mandala, source = demo_sources::VECTOR_MANDALA),
    ("icon",                 "icon set",             "Effects",     icon, source = demo_sources::ICON),
    ("composite",            "blit composite modes", "Effects",     composite),
    ("gradient",             "gradient paint",       "Effects",     gradient, source = demo_sources::GRADIENT),
    ("stroke_styles",        "stroke styles",        "Effects",     stroke_styles),
    ("clip_path",            "clip path",            "Effects",     clip_path, source = demo_sources::CLIP_PATH),
    ("fill_rules",           "fill rules",           "Effects",     fill_rules, source = demo_sources::FILL_RULES),
    ("blur_filter",          "blur filter",          "Effects",     blur_filter, source = demo_sources::BLUR_FILTER),
    ("render_showcase",      "render showcase",      "Effects",     render_showcase, source = demo_sources::RENDER_SHOWCASE),

    ("pinch_rotate",         "pinch + rotate",       "Interaction", pinch_rotate, source = demo_sources::PINCH_ROTATE),

    ("state_counter",        "reactive counter",     "State",       state_counter, source = demo_sources::STATE_COUNTER),
    ("state_computed",       "reactive computed",    "State",       state_computed),
    ("state_effect",         "reactive effect",      "State",       state_effect),
    ("state_form",           "reactive form",        "State",       state_form),
    ("state_todo",           "reactive todo",        "State",       state_todo, source = demo_sources::STATE_TODO),
    ("state_show",           "reactive if / match",  "State",       state_show, source = demo_sources::STATE_SHOW),
    ("state_list",           "reactive walk list",   "State",       state_list, source = demo_sources::STATE_LIST),
    ("state_keyed",          "keyed walk reorder",   "State",       state_keyed),
    ("persistence_counter",  "persistence counter",  "State",       persistence_counter, source = demo_sources::PERSISTENCE_COUNTER),
    ("persistence_settings", "reader settings",      "State",       persistence_settings, source = demo_sources::PERSISTENCE_SETTINGS),

    ("scroll",               "scroll",               "Scroll",      scroll),
    ("nested_scroll",        "nested scroll",        "Scroll",      nested_scroll),
    ("lazy_list",            "lazy list",            "Scroll",      lazy_list, source = demo_sources::LAZY_LIST),
    ("cover_flow",           "cover flow",           "Scroll",      cover_flow, source = demo_sources::COVER_FLOW),

    ("canvas",               "canvas 2d",            "Components",  canvas),
    ("slider_value_changed", "slider valueChanged",  "Components",  slider_value_changed),
    ("tabbar",               "tabbar",               "Components",  tabbar),
    ("text_input",           "text input",           "Components",  text_input),
    ("theme_swap",           "theme swap",           "Components",  theme_swap, source = demo_sources::THEME_SWAP),
    ("widgets",              "widgets",              "Components",  widgets, source = demo_sources::WIDGETS, builder = app_builder),
    ("widgets_compact",      "widgets compact",      "Components",  widgets_compact, source = demo_sources::WIDGETS_COMPACT),
    ("builder_form",         "builder API (no DSL)", "Components",  builder_form),
}

#[cfg(all(feature = "web-canvas", target_arch = "wasm32"))]
mod backend {
    use super::*;
    use mirui::render::ProjectiveFallback;
    use mirui::render::web_canvas::WebCanvasRendererFactory;
    use mirui::surface::web_canvas::WebCanvasSurface;
    use wasm_bindgen::JsCast;

    const DEMO_PROJECTIVE_RGBA_BYTES: usize = 2 * 1024 * 1024;

    pub type ActiveSurface = WebCanvasSurface;
    pub type ActiveFactory = WebCanvasRendererFactory;

    pub fn configured_factory() -> ActiveFactory {
        WebCanvasRendererFactory::new()
            .with_projective_fallback(ProjectiveFallback::new(vec![0; DEMO_PROJECTIVE_RGBA_BYTES]))
    }

    pub fn build_app(
        _title: &str,
        w: u16,
        h: u16,
        make: super::AppSetup,
    ) -> App<ActiveSurface, ActiveFactory> {
        let canvas = web_sys::window()
            .expect("window")
            .document()
            .expect("document")
            .get_element_by_id("mirui")
            .expect("canvas element with id=\"mirui\"")
            .dyn_into::<web_sys::HtmlCanvasElement>()
            .expect("element is not <canvas>");
        // Demo's logical size drives the canvas CSS box; `index.html`
        // ships a default that any demo other than `dsl` overrides.
        let style = canvas.style();
        let _ = style.set_property("width", &format!("{w}px"));
        let _ = style.set_property("height", &format!("{h}px"));
        let backend = WebCanvasSurface::new(canvas);
        assemble_app(make(backend), configured_factory())
    }

    pub fn grab_canvas() -> WebCanvasSurface {
        let canvas = web_sys::window()
            .expect("window")
            .document()
            .expect("document")
            .get_element_by_id("mirui")
            .expect("canvas element with id=\"mirui\"")
            .dyn_into::<web_sys::HtmlCanvasElement>()
            .expect("element is not <canvas>");
        WebCanvasSurface::new(canvas)
    }

    /// A second application, such as the homepage's game pane, needs its own canvas.
    pub fn grab_canvas_by_id(id: &str) -> Option<WebCanvasSurface> {
        let canvas = web_sys::window()?
            .document()?
            .get_element_by_id(id)?
            .dyn_into::<web_sys::HtmlCanvasElement>()
            .ok()?;
        Some(WebCanvasSurface::new(canvas))
    }

    pub fn assemble_app(
        builder: mirui::app::AppBuilder<ActiveSurface>,
        factory: ActiveFactory,
    ) -> App<ActiveSurface, ActiveFactory> {
        let mut app = builder.with_factory(factory).build();
        app.with_default_systems();
        app
    }
}

#[cfg(all(feature = "web-canvas", target_arch = "wasm32"))]
pub use backend::{assemble_app, configured_factory, grab_canvas, grab_canvas_by_id};

#[cfg(all(
    feature = "snapshot",
    not(feature = "wgpu"),
    not(feature = "sdl-gpu"),
    not(feature = "sdl"),
    not(feature = "linux-fb"),
    not(feature = "linux-drm"),
    not(all(feature = "web-canvas", target_arch = "wasm32")),
))]
mod backend {
    use super::*;
    use mirui::app::SwRendererFactory;
    use mirui::render::texture::ColorFormat;
    use mirui::surface::framebuf::FramebufSurface;
    use mirui::types::PhysicalRect;

    pub type ActiveSurface = FramebufSurface<fn(&[u8], PhysicalRect)>;
    pub type ActiveFactory = SwRendererFactory;

    pub fn build_app(
        _title: &str,
        width: u16,
        height: u16,
        make: super::AppSetup,
    ) -> App<ActiveSurface> {
        let flush: fn(&[u8], PhysicalRect) = |_, _| {};
        let backend = FramebufSurface::with_format(width, height, ColorFormat::RGBA8888, flush);
        let mut app = make(backend).build();
        app.with_default_systems();
        app
    }
}

#[cfg(all(
    feature = "wgpu",
    not(all(feature = "web-canvas", target_arch = "wasm32"))
))]
mod backend {
    use super::*;
    use mirui::render::wgpu::WgpuRendererFactory;
    use mirui::surface::wgpu_surface::WgpuSurface;

    const DEMO_TARGET_EDIT_BYTES: usize = 2 * 1024 * 1024;

    pub type ActiveSurface = WgpuSurface;
    pub type ActiveFactory = WgpuRendererFactory;

    pub fn build_app(
        title: &str,
        w: u16,
        h: u16,
        make: super::AppSetup,
    ) -> App<ActiveSurface, ActiveFactory> {
        let backend = WgpuSurface::new(title, w, h).expect("WGPU surface initialization");
        let factory = WgpuRendererFactory::new().with_target_edit_budget(DEMO_TARGET_EDIT_BYTES);
        let mut app = make(backend).with_factory(factory).build();
        app.with_default_systems();
        app
    }
}

#[cfg(all(
    feature = "sdl-gpu",
    not(feature = "wgpu"),
    not(all(feature = "web-canvas", target_arch = "wasm32")),
))]
mod backend {
    use super::*;
    use mirui::render::ProjectiveFallback;
    use mirui::render::sdl_gpu::SdlGpuRendererFactory;
    use mirui::surface::sdl_gpu::SdlGpuSurface;

    const DEMO_PROJECTIVE_RGBA_BYTES: usize = 2 * 1024 * 1024;

    pub type ActiveSurface = SdlGpuSurface;
    pub type ActiveFactory = SdlGpuRendererFactory;

    pub fn build_app(
        title: &str,
        w: u16,
        h: u16,
        make: super::AppSetup,
    ) -> App<ActiveSurface, ActiveFactory> {
        let backend = SdlGpuSurface::new(title, w, h).expect("SDL GPU surface");
        let factory = SdlGpuRendererFactory::new()
            .with_projective_fallback(ProjectiveFallback::new(vec![0; DEMO_PROJECTIVE_RGBA_BYTES]));
        let mut app = make(backend).with_factory(factory).build();
        app.with_default_systems();
        app
    }
}

#[cfg(all(
    feature = "sdl",
    not(feature = "wgpu"),
    not(feature = "sdl-gpu"),
    not(all(feature = "web-canvas", target_arch = "wasm32")),
))]
mod backend {
    use super::*;
    use mirui::app::SwRendererFactory;
    use mirui::surface::sdl::SdlSurface;

    pub type ActiveSurface = SdlSurface;
    pub type ActiveFactory = SwRendererFactory;

    pub fn build_app(
        title: &str,
        w: u16,
        h: u16,
        make: super::AppSetup,
    ) -> App<ActiveSurface, ActiveFactory> {
        let backend = SdlSurface::new(title, w, h);
        let mut app = make(backend).build();
        app.with_default_systems();
        app
    }
}

#[cfg(all(
    feature = "linux-fb",
    target_os = "linux",
    not(feature = "wgpu"),
    not(feature = "sdl-gpu"),
    not(feature = "sdl"),
    not(feature = "linux-drm"),
    not(all(feature = "web-canvas", target_arch = "wasm32")),
))]
mod backend {
    use super::*;
    use mirui::app::SwRendererFactory;
    use mirui::surface::linux::{self, LinuxFbSurface};

    pub type ActiveSurface = LinuxFbSurface;
    pub type ActiveFactory = SwRendererFactory;

    pub fn build_app(
        _title: &str,
        _w: u16,
        _h: u16,
        make: super::AppSetup,
    ) -> App<ActiveSurface, ActiveFactory> {
        // fbdev resolution comes from the kernel; demo `w` / `h` are
        // honoured only on backends that own a window.
        // `MIRUI_OVERSCAN_INSET=<n>` per-side inset in %; HDMI panels eat the edges.
        let inset = std::env::var("MIRUI_OVERSCAN_INSET")
            .ok()
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(0);
        let backend = linux::init(linux::LinuxConfig {
            overscan_inset_percent: inset,
            ..linux::LinuxConfig::default()
        })
        .expect("open /dev/fb0");
        let mut app = make(backend)
            .with_factory(SwRendererFactory::projective())
            .build();
        app.with_default_systems();
        app
    }
}

#[cfg(all(
    feature = "linux-drm",
    target_os = "linux",
    not(feature = "wgpu"),
    not(feature = "sdl-gpu"),
    not(feature = "sdl"),
    not(all(feature = "web-canvas", target_arch = "wasm32")),
))]
mod backend {
    use super::*;
    use mirui::app::SwRendererFactory;
    use mirui::surface::linux::{self, LinuxDrmSurface};

    pub type ActiveSurface = LinuxDrmSurface;
    pub type ActiveFactory = SwRendererFactory;

    pub fn build_app(
        _title: &str,
        _w: u16,
        _h: u16,
        make: super::AppSetup,
    ) -> App<ActiveSurface, ActiveFactory> {
        let inset = std::env::var("MIRUI_OVERSCAN_INSET")
            .ok()
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(0);
        let card_path = std::env::var("MIRUI_DRM_CARD").unwrap_or_else(|_| "/dev/dri/card0".into());
        let connector_filter = std::env::var("MIRUI_DRM_CONNECTOR").ok();
        let buffer_count = std::env::var("MIRUI_DRM_BUFFERS")
            .ok()
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(2);
        // MIRUI_DRM_MODE=WxH forces a panel mode the connector reports.
        let mode = std::env::var("MIRUI_DRM_MODE").ok().and_then(|raw| {
            let parsed = raw
                .split_once('x')
                .and_then(|(w, h)| Some((w.parse::<u16>().ok()?, h.parse::<u16>().ok()?)));
            if parsed.is_none() {
                eprintln!(
                    "mirui::gallery: MIRUI_DRM_MODE={raw:?} not WxH; falling back to connector default"
                );
            }
            parsed
        });
        let backend = linux::init_drm(linux::LinuxDrmConfig {
            card_path: &card_path,
            connector_filter: connector_filter.as_deref(),
            overscan_inset_percent: inset,
            buffer_count,
            mode,
            ..linux::LinuxDrmConfig::default()
        })
        .expect("open DRM card");
        let mut app = make(backend)
            .with_factory(SwRendererFactory::projective())
            .build();
        app.with_default_systems();
        app
    }
}

/// Active-backend setup passed to gallery demos.
pub type Setup<'a> = SetupGeneric<'a, backend::ActiveSurface, backend::ActiveFactory>;
pub use backend::{ActiveFactory, ActiveSurface};

type AppSetup = fn(ActiveSurface) -> mirui::app::AppBuilder<ActiveSurface>;

/// Run a demo on the selected backend. Returns on wasm32 so the
/// browser keeps driving frames.
pub fn run<F>(title: &str, w: u16, h: u16, build: F)
where
    F: FnOnce(&mut Setup<'_>) -> Entity,
{
    run_configured(title, w, h, App::builder, build)
}

/// Run a demo with surface-specific setup before the backend constructs the app.
pub fn run_configured<F>(title: &str, w: u16, h: u16, make: AppSetup, build: F)
where
    F: FnOnce(&mut Setup<'_>) -> Entity,
{
    let mut app = backend::build_app(title, w, h, make);

    // Every native backend (SDL / SDL-GPU / wgpu / linux-fb) skips
    // `present`/`flush` on idle frames, which is also where vsync
    // would have waited — without a cap the loop hits 60k+ fps and
    // tears against the host compositor. Web canvas runs ticks from
    // `requestAnimationFrame`, so the browser already paces it.
    // 120 covers ProMotion / 120 Hz panels; override with
    // `MIRUI_FPS_CAP=<n>`. 0 disables the cap for benchmarks.
    #[cfg(not(all(feature = "web-canvas", target_arch = "wasm32")))]
    {
        app.add_plugin(mirui::app::plugins::StdInstantClockPlugin);
        let cap = std::env::var("MIRUI_FPS_CAP")
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(120);
        if cap > 0 {
            app.add_plugin(mirui::app::plugins::FrameRateCapPlugin::new(cap));
        }
    }

    let root = {
        let mut setup = Setup { app: &mut app };
        build(&mut setup)
    };
    app.set_root(root);
    app.prepare_text_layout()
        .expect("prepare Gallery text layout capacity");

    #[cfg(not(all(feature = "web-canvas", target_arch = "wasm32")))]
    app.run();

    #[cfg(all(feature = "web-canvas", target_arch = "wasm32"))]
    app.into_runner().start_animation_frame();
}

#[cfg(test)]
mod tests {
    use super::extract_focus;

    #[cfg(any(feature = "web-canvas", feature = "snapshot"))]
    #[test]
    fn demo_catalog_has_unique_slugs_and_valid_bounds() {
        use super::DEMOS;
        use std::collections::HashSet;

        assert!(!DEMOS.is_empty());
        let mut slugs = HashSet::new();
        for demo in DEMOS {
            assert!(slugs.insert(demo.slug), "duplicate slug: {}", demo.slug);
            assert!(!demo.label.is_empty());
            assert!(!demo.category.is_empty());
            assert!(
                demo.size.min_width.is_some()
                    || demo.size.min_height.is_some()
                    || demo.size.max_width.is_some()
                    || demo.size.max_height.is_some()
            );
            if let (Some(min), Some(max)) = (demo.size.min_width, demo.size.max_width) {
                assert!(min <= max, "invalid width bounds for {}", demo.slug);
            }
            if let (Some(min), Some(max)) = (demo.size.min_height, demo.size.max_height) {
                assert!(min <= max, "invalid height bounds for {}", demo.slug);
            }
        }
    }

    #[cfg(any(feature = "web-canvas", feature = "snapshot"))]
    #[test]
    fn split_demo_sources_include_child_modules() {
        for &(slug, modules, implementation, catalog_source) in super::demo_sources::CASES {
            let source = super::lookup_demo(slug)
                .expect("split demo is registered")
                .source;
            assert_eq!(
                source, catalog_source,
                "{slug} source differs from its catalog"
            );
            for module in modules {
                assert!(source.contains(module), "{slug} source omits {module}");
            }
            assert!(
                source.contains(implementation),
                "{slug} source omits implementation marker {implementation}"
            );
        }
    }

    #[test]
    fn no_markers_returns_full_source() {
        let src = "fn main() {\n    let x = 1;\n}\n";
        assert_eq!(extract_focus(src), src);
    }

    #[test]
    fn single_region_dedented() {
        let src = "use foo;\n//~focus-start\nfn core() {\n    let x = 1;\n}\n//~focus-end\nfn tail() {}\n";
        assert_eq!(extract_focus(src), "fn core() {\n    let x = 1;\n}");
    }

    #[test]
    fn nested_region_keeps_relative_indent() {
        let src = "//~focus-start\n        ui! {\n            row () {}\n        }\n//~focus-end\n";
        assert_eq!(extract_focus(src), "ui! {\n    row () {}\n}");
    }

    #[test]
    fn multiple_regions_joined() {
        let src = "//~focus-start\n    a();\n//~focus-end\nnoise();\n//~focus-start\n    b();\n//~focus-end\n";
        assert_eq!(extract_focus(src), "a();\nb();");
    }

    #[test]
    fn blank_lines_preserved_without_indent() {
        let src = "//~focus-start\n    a();\n\n    b();\n//~focus-end\n";
        assert_eq!(extract_focus(src), "a();\n\nb();");
    }

    #[test]
    fn mixed_depth_dedents_to_shallowest() {
        let src = "//~focus-start\n    a();\n        b();\n//~focus-end\n";
        assert_eq!(extract_focus(src), "a();\n    b();");
    }

    #[test]
    fn start_without_end_runs_to_eof() {
        let src = "head();\n//~focus-start\n    a();\n    b();\n";
        assert_eq!(extract_focus(src), "a();\nb();");
    }

    #[test]
    fn lone_end_is_ignored() {
        let src = "a();\n//~focus-end\nb();\n";
        assert_eq!(extract_focus(src), src);
    }
}

#[cfg(test)]
mod appearance_tests {
    #[test]
    fn host_appearance_keeps_custom_palettes_and_selects_only_registered_family_members() {
        let mut app = mirui::gallery::demos::nearby::app_builder(
            mirui::surface::framebuf::FramebufSurface::headless(640, 480),
        )
        .build();
        for dark in [false, true] {
            let id = super::appearance_theme_id(app.theme().id().as_str(), dark).unwrap();
            assert!(app.themes().get(id).is_some());
            app.set_theme(id).unwrap();
        }
        mirui::gallery::showcase_theme::install(&mut app);
        for dark in [false, true] {
            let id = super::appearance_theme_id(app.theme().id().as_str(), dark).unwrap();
            assert!(app.themes().get(id).is_some());
            app.set_theme(id).unwrap();
        }
        app.with_default_systems();
        let iris = app.spawn_root().id();
        mirui::gallery::demos::iris::setup_app(&mut app, iris);
        for dark in [false, true] {
            let id = super::appearance_theme_id(app.theme().id().as_str(), dark).unwrap();
            assert!(app.themes().get(id).is_some());
            app.set_theme(id).unwrap();
            assert_eq!(app.theme().id().as_str(), id);
        }
        let root = app.spawn_root().id();
        mirui::gallery::demos::nearby::setup_app(&mut app, root);
        assert_eq!(app.theme().id().as_str(), "forest");
        assert_eq!(
            super::appearance_theme_id(app.theme().id().as_str(), true),
            None
        );
        assert_eq!(
            super::appearance_theme_id(app.theme().id().as_str(), false),
            None
        );
    }
}
