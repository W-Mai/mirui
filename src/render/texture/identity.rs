if_texture_upload_cache! {
    use crate::core::threading::Shared;

    /// Allocation-backed texture identity used by GPU/WebCanvas upload caches to
    /// prevent ABA pointer-reuse collisions across texture lifetimes.
    pub(super) struct TextureIdentity(Shared<()>);

    impl TextureIdentity {
        pub(super) const HEAP_OVERHEAD_BYTES: usize = 2 * core::mem::size_of::<usize>();

        pub(super) fn new() -> Self {
            Self(Shared::new(()))
        }

        pub(super) fn token(&self) -> Shared<()> {
            Shared::clone(&self.0)
        }
    }
}

if_not_texture_upload_cache! {
    /// Zero-sized identity placeholder when no retained upload-cache backend is compiled.
    pub(super) struct TextureIdentity;

    impl TextureIdentity {
        pub(super) const HEAP_OVERHEAD_BYTES: usize = 0;

        pub(super) const fn new() -> Self {
            Self
        }
    }
}
