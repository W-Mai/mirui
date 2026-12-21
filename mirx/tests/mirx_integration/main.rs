mirui_test_support::install_tracking_allocator!();

#[path = "../support/mod.rs"]
mod support;

mod allocation_invariants;
mod compatibility_fixtures;
mod custom_codec;
mod encoded_images;
mod extensions_and_macros;
mod public_surface;
mod rewrite_invariants;
mod sectioned_image;
mod stream_read_at;
