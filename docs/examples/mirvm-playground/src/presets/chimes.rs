use mirui::audio::{AudioHandle, AudioTone, Waveform};
use mirui::prelude::*;
use mirui::ui::widgets::Button;

const KEY: StylePreset<Button> = style! {
    grow: 1,
    height: Dimension::FULL,
    padding: 0,
    font_size: 18,
    border_radius: 10,
    border: (ColorToken::Outline, 1),
    normal_color: ColorToken::Surface,
    text_color: ColorToken::OnSurface,
    pressed_color: ColorToken::Primary,
    pressed_text_color: ColorToken::OnPrimary,
};

#[event]
fn chime(pitch: u8, audio: res!(AudioHandle)) {
    audio.tone(AudioTone::new(pitch, Waveform::Sine, 240, 128));
    audio.tone(AudioTone::new(pitch + 12, Waveform::Triangle, 180, 60).with_delay_ms(80));
}

#[compose(export)]
pub fn keys() -> Entity {
    ui! {
        Row (width: Dimension::FULL, height: Dimension::FULL, gap: 6, padding: 8) {
            Button ("C", style: KEY) on Tap(chime::callback(60))
            Button ("E", style: KEY) on Tap(chime::callback(64))
            Button ("G", style: KEY) on Tap(chime::callback(67))
        }
    }
}

#[preview(name = "Chimes", size = (208, 104))]
pub fn preview() -> Entity {
    ui! {
        keys ()
    }
}
