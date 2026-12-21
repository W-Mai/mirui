mirui_test_support::install_tracking_allocator!();

#[path = "../support/mod.rs"]
pub(crate) mod support;

mod model_cached_branch_render;
mod model_collection_effects;
mod model_collection_walk;
mod model_collections;
#[deny(unused_variables)]
mod model_compose_bind;
mod model_effects;
mod model_owned_observation;
mod model_persistence;
mod model_registration;
mod model_transaction_contract;
mod model_view_api;
mod nested_model_contract;
#[cfg(feature = "persistence")]
mod persistence_sources;
