//! Re-export of [`crate::stub`] stateful `.mrapi` offline stubbing for desktop preview.

pub use crate::stub::{
    StubApiHandler, StubModelStore, StubValue, StubbedExtension, load_stubbed_extension,
    stub_extension_from_description,
};
