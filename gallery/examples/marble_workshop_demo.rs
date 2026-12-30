fn main() {
    let (width, height) = mirui::gallery::demos::marble_workshop::VIEWPORT;
    gallery::run("mirui — Marble Workshop", width, height, |setup| {
        #[cfg(all(any(feature = "sdl", feature = "sdl-gpu"), not(target_arch = "wasm32")))]
        setup.app.add_plugin(mirui::app::plugins::AudioPlugin::new(
            mirui::audio::SdlAudioSink::new(),
            mirui::gallery::demos::marble_workshop::audio_bank(),
        ));
        #[cfg(all(feature = "web-canvas", target_arch = "wasm32"))]
        setup.app.add_plugin(mirui::app::plugins::AudioPlugin::new(
            mirui::audio::WebAudioSink::new(),
            mirui::gallery::demos::marble_workshop::audio_bank(),
        ));
        let parent = setup.app.spawn_root().id();
        mirui::gallery::demos::marble_workshop::setup_app(setup.app, parent);
        parent
    });
}
