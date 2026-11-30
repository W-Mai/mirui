use super::scene::flux_content;
use crate::app::FluxRun;
use core::num::NonZeroU16;
use mirui::prelude::*;
use mirui_sprite_stack::Resolution;

mod compact;
mod controls;
mod desktop;

#[mirui::compose]
pub(crate) fn build(model: model!(FluxRun), compact: bool) {
    if !res!(optional MonoClock).with(|clock| clock.is_some()) {
        res!().insert(MonoClock::from_time_source());
    }
    let content = flux_content(model.clone(), compact);
    if !compact {
        let resolution = Resolution::Integer {
            limit: [420, 320].map(|side| NonZeroU16::new(side).unwrap()),
            minimum: [120, 96],
            scale: NonZeroU16::new(2).unwrap(),
        };
        ui! {
            desktop::desktop_shell (model, resolution, content)
        };
    } else {
        let exhibition = Resolution::Integer {
            limit: [NonZeroU16::new(64).unwrap(); 2],
            minimum: [1, 1],
            scale: NonZeroU16::new(2).unwrap(),
        };
        ui! {
            compact::compact_shell (model, Resolution::Native, exhibition, content)
        };
    }
}
