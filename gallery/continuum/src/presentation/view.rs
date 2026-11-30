use super::hud::continuum_overlay;
use super::scene::continuum_content;
use crate::app::ContinuumApp;
use core::num::NonZeroU16;
use mirui::prelude::*;
use mirui_sprite_stack::Resolution;

mod compact;
mod desktop;

#[mirui::compose]
pub(crate) fn build(model: model!(ContinuumApp), compact: bool) {
    if !res!(optional MonoClock).with(|clock| clock.is_some()) {
        res!().insert(MonoClock::from_time_source());
    }
    let content = continuum_content(model.clone(), compact);
    let overlay = continuum_overlay(model.clone(), compact);
    if !compact {
        let resolution = Resolution::Integer {
            limit: [480, 280].map(|side| NonZeroU16::new(side).unwrap()),
            minimum: [120, 80],
            scale: NonZeroU16::new(2).unwrap(),
        };
        ui! {
            desktop::desktop_shell (model, resolution, content, overlay)
        };
    } else {
        ui! {
            compact::compact_shell (model, Resolution::Native, content, overlay)
        };
    }
}
