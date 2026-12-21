mirui_test_support::install_tracking_allocator!();

#[path = "../support/mod.rs"]
pub(crate) mod support;

mod model_in_place;
mod model_init;
mod model_list;
#[cfg(feature = "persistence")]
mod model_map_set;
#[cfg(feature = "persistence")]
mod model_persist;
mod model_watch;
mod value_model;
