use mirui::audio::{AudioHandle, AudioTone, Waveform};
use mirui::prelude::*;

#[event]
fn chime(pitch: u8, audio: res!(AudioHandle)) {
    audio.tone(AudioTone::new(pitch, Waveform::Sine, 240, 128));
    audio.tone(AudioTone::new(pitch + 12, Waveform::Triangle, 180, 60).with_delay_ms(80));
}

#[compose(export)]
pub fn keys() -> Entity {
    ui! {
        Row (width: Dimension::FULL, height: Dimension::FULL, gap: 6, padding: 8) {
            Button ("C", grow: 1, height: Dimension::FULL) on Tap(chime::callback(60))
            Button ("E", grow: 1, height: Dimension::FULL) on Tap(chime::callback(64))
            Button ("G", grow: 1, height: Dimension::FULL) on Tap(chime::callback(67))
        }
    }
}

#[preview(name = "Chimes", size = (208, 104))]
pub fn preview() -> Entity {
    ui! {
        keys ()
    }
}
