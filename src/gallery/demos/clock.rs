use crate::ecs::MonoClock;

#[mirui_macros::compose]
pub(super) fn ensure_clock() {
    let installed = res!(optional MonoClock).with(|clock| clock.is_some());
    if !installed {
        res!().insert(MonoClock::from_time_source());
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/clock.rs"]
mod tests;
