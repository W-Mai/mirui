use clap::CommandFactory;

use super::*;

#[test]
fn standalone_clap_definition_passes_debug_assert() {
    StandaloneLiveCli::command().debug_assert();
}
