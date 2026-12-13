fn main() {
    gallery::run_configured(
        "mirui — Nearby · F2: Simulation",
        640,
        480,
        mirui::gallery::demos::nearby::app_builder,
        |setup| {
            #[cfg(all(any(feature = "sdl", feature = "sdl-gpu"), not(target_arch = "wasm32")))]
            setup.app.add_plugin(mirui::app::plugins::AudioPlugin::new(
                mirui::audio::SdlAudioSink::new(),
                mirui::gallery::demos::nearby::audio_bank(),
            ));
            #[cfg(all(feature = "web-canvas", target_arch = "wasm32"))]
            setup.app.add_plugin(mirui::app::plugins::AudioPlugin::new(
                mirui::audio::WebAudioSink::new(),
                mirui::gallery::demos::nearby::audio_bank(),
            ));
            let parent = setup.app.spawn_root().id();
            mirui::gallery::demos::nearby::setup_app(setup.app, parent);
            parent
        },
    );
}
