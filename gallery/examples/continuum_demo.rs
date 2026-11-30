use mirui_continuum::{CameraMode, SpeedUnit, StyleId, UiLang, WorldId};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let compact = args.iter().any(|a| a == "--compact");
    let manual = args.iter().any(|a| a == "--manual");
    let mph = args.iter().any(|a| a == "--mph");
    let zh = args.iter().any(|a| a == "--zh");
    let world_arg = args.iter().find_map(|a| a.strip_prefix("--world="));
    let style_arg = args.iter().find_map(|a| a.strip_prefix("--style="));
    let cam_arg = args.iter().find_map(|a| a.strip_prefix("--cam="));

    let (width, height) = if compact {
        mirui_continuum::COMPACT_VIEWPORT
    } else {
        mirui_continuum::VIEWPORT
    };

    gallery::run("mirui — Continuum", width, height, |setup| {
        #[cfg(all(any(feature = "sdl", feature = "sdl-gpu"), not(target_arch = "wasm32")))]
        setup.app.add_plugin(mirui::app::plugins::AudioPlugin::new(
            mirui::audio::SdlAudioSink::new(),
            mirui_continuum::audio_bank(),
        ));
        let parent = setup.app.spawn_root().id();
        let model = if compact {
            mirui_continuum::setup_compact_app(setup.app, parent)
        } else {
            mirui_continuum::setup_app(setup.app, parent)
        };
        if manual {
            model.set_autopilot(false);
        }
        if mph {
            model.set_unit(SpeedUnit::Mph);
        }
        if zh {
            model.set_lang(UiLang::Zh);
        }
        if let Some(slug) = world_arg
            && let Some(world) = WorldId::ALL.into_iter().find(|w| w.spec().slug == slug)
        {
            model.jump_to_world(world);
        }
        if let Some(name) = style_arg {
            let style = match name {
                "voxel" => Some(StyleId::Voxel),
                "ink" => Some(StyleId::Ink),
                "qianjiang" => Some(StyleId::Qianjiang),
                "blueprint" | "cad" => Some(StyleId::Blueprint),
                "cel" => Some(StyleId::Cel),
                "woodblock" | "print" => Some(StyleId::Woodblock),
                "pixel" => Some(StyleId::Pixel),
                "dither" | "eink" => Some(StyleId::Dither),
                _ => None,
            };
            if let Some(style) = style {
                model.select_style(style);
            }
        }
        if let Some(name) = cam_arg {
            let mode = match name {
                "chase" => Some(CameraMode::Chase),
                "director" | "dir" => Some(CameraMode::Director),
                "drone" => Some(CameraMode::Drone),
                "side" | "scroll" => Some(CameraMode::SideScroll),
                "low" => Some(CameraMode::Low),
                "front" => Some(CameraMode::Front),
                "hood" => Some(CameraMode::Hood),
                "diorama" => Some(CameraMode::Diorama),
                "surveyor" => Some(CameraMode::Surveyor),
                _ => None,
            };
            if let Some(mode) = mode {
                model.set_camera(mode);
            }
        }
        parent
    });
}
