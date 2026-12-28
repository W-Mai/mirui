mod bend;
mod data;
mod model;
mod motion;
mod route;
mod types;

#[cfg(test)]
#[path = "../../../../tests/unit/gallery/play/post/tests.rs"]
mod tests;

#[allow(unused_imports)]
pub(crate) use data::{SHIFT_COUNT, SHIFTS, STATIONS, Shift};
pub(crate) use model::PostModel;
#[cfg(test)]
pub(crate) use model::PostModelHandle;
#[cfg(feature = "persistence")]
pub(crate) use model::{PostProgress, SAVE_LEN};
#[allow(unused_imports)]
pub(crate) use motion::{PostMotion, lever_angle};
#[allow(unused_imports)]
pub(crate) use route::{INLET_X, MAIN_Y, PostRoute, STATION_X, STATION_Y, SWITCH_X};
#[allow(unused_imports)]
pub(crate) use types::{DeliveryEvent, MAX_EVENTS, MAX_PARCELS, PostModal, PostParcel};
