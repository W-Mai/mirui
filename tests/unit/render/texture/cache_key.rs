use super::*;

#[test]
fn key_collides_when_buffer_view_matches() {
    let buf = [0u8; 16];
    let a = Texture::from_ref(&buf, 2, 2, ColorFormat::RGBA8888).expect("valid pixel storage");
    let b = Texture::from_ref(&buf, 2, 2, ColorFormat::RGBA8888).expect("valid pixel storage");
    assert_eq!(TextureKey::from(&a), TextureKey::from(&b));
}

#[test]
fn key_separates_strides_over_one_buffer() {
    let buf = [0u8; 24];
    let a = Texture::from_ref(&buf, 2, 2, ColorFormat::RGBA8888).expect("valid pixel storage");
    let mut b = Texture::from_ref(&buf, 2, 2, ColorFormat::RGBA8888).expect("valid pixel storage");
    b.stride = 12;
    assert_ne!(TextureKey::from(&a), TextureKey::from(&b));
}

#[test]
fn key_separates_content_revisions_over_one_buffer() {
    let buf = [0u8; 16];
    let a = Texture::from_ref(&buf, 2, 2, ColorFormat::RGBA8888).expect("valid pixel storage");
    let b = Texture::from_ref(&buf, 2, 2, ColorFormat::RGBA8888)
        .expect("valid pixel storage")
        .with_cache_revision(7);
    assert_ne!(TextureKey::from(&a), TextureKey::from(&b));
}

#[test]
fn key_separates_storage_layouts_over_one_buffer() {
    let buf = [0u8; 16];
    let base = Texture::from_ref(&buf, 2, 2, ColorFormat::RGBA8888).expect("valid pixel storage");
    for other in [
        Texture::from_ref(&buf, 1, 4, ColorFormat::RGBA8888).expect("valid pixel storage"),
        Texture::from_ref(&buf, 2, 2, ColorFormat::BGRA8888).expect("valid pixel storage"),
        Texture::from_ref(&buf[..8], 2, 1, ColorFormat::RGBA8888).expect("valid pixel storage"),
    ] {
        assert_ne!(TextureKey::from(&base), TextureKey::from(&other));
    }
}

#[test]
fn mutable_and_borrowed_storage_requires_explicit_cache_policy() {
    let buf = [0u8; 16];
    let borrowed =
        Texture::from_ref(&buf, 2, 2, ColorFormat::RGBA8888).expect("valid pixel storage");
    assert!(TextureKey::cacheable(&borrowed).is_none());

    let revised = Texture::from_ref(&buf, 2, 2, ColorFormat::RGBA8888)
        .expect("valid pixel storage")
        .with_cache_revision(7);
    assert_eq!(
        TextureKey::cacheable(&revised),
        Some(TextureKey::from(&revised))
    );

    let owned = Texture::owned(2, 2, ColorFormat::RGBA8888).expect("valid pixel storage");
    assert!(TextureKey::cacheable(&owned).is_none());

    let mut pixels = [0u8; 16];
    let mutable =
        Texture::new(&mut pixels, 2, 2, ColorFormat::RGBA8888).expect("valid pixel storage");
    assert!(TextureKey::cacheable(&mutable).is_none());

    static STATIC_PIXELS: [u8; 16] = [0; 16];
    let stable = Texture::from_static(&STATIC_PIXELS, 2, 2, ColorFormat::RGBA8888)
        .expect("valid pixel storage");
    assert_eq!(
        TextureKey::cacheable(&stable),
        Some(TextureKey::from(&stable))
    );
}

#[test]
fn repaletted_indexed_and_decoded_textures_produce_distinct_keys_per_palette() {
    use super::super::{IndexedFormat, IndexedPalette};

    let pal_a = [255, 0, 0, 255, 0, 255, 0, 255];
    let pal_b = [0, 0, 255, 255, 255, 255, 0, 255];
    let samples = [0b1010_0000u8, 0b0101_0000u8];
    let base = Texture::from_indexed(&samples, 4, 2, IndexedFormat::I1, &pal_a).unwrap();

    let view_a = base
        .repaletted(IndexedPalette::from_rgba_bytes(&pal_a).unwrap())
        .unwrap();
    let view_b = base
        .repaletted(IndexedPalette::from_rgba_bytes(&pal_b).unwrap())
        .unwrap();
    assert_eq!(TextureKey::from(&base), TextureKey::from(&view_a));
    assert_ne!(TextureKey::from(&view_a), TextureKey::from(&view_b));

    #[cfg(feature = "std")]
    {
        use crate::app::{
            App,
            plugins::{ImageResourcesPlugin, ResourcePlugin},
        };
        use crate::core::resource::{
            AssetBuffer, AssetCacheConfig, AssetReader, ReadComplete, ReadPosition, ReadProgress,
            ResourceManager, SourceAccess, SourceConsistency, SourceInfo,
        };
        use crate::surface::framebuf::FramebufSurface;
        use crate::types::PhysicalRect;
        use core::task::{Context, Waker};
        use mirx::image::{ColorDescription, RawImageAsset, SampleLayout, SurfaceDescriptor};

        struct MemFile(crate::core::threading::Shared<alloc::vec::Vec<u8>>);
        impl AssetReader for MemFile {
            type Read = core::future::Ready<ReadComplete>;
            fn info(&self) -> SourceInfo {
                SourceInfo {
                    len: Some(self.0.len() as u64),
                    access: SourceAccess::Random,
                    consistency: SourceConsistency::Stable,
                }
            }
            fn read(&self, position: ReadPosition, mut buffer: AssetBuffer) -> Self::Read {
                let ReadPosition::At(offset) = position else {
                    panic!("random source");
                };
                let bytes = &self.0[offset as usize..];
                let filled = bytes.len().min(buffer.len());
                buffer.as_mut_slice()[..filled].copy_from_slice(&bytes[..filled]);
                core::future::ready(ReadComplete {
                    buffer,
                    result: Ok(ReadProgress {
                        filled,
                        eof: filled == bytes.len(),
                    }),
                })
            }
        }

        let desc = SurfaceDescriptor::new(4, 2, SampleLayout::I1, ColorDescription::SRGB).unwrap();
        let mut doc = mirx::Document::new();
        let chunk = doc
            .push_image(&RawImageAsset::new(desc, &[&samples]).with_color_table(&pal_a))
            .unwrap();
        doc.set_primary(chunk).unwrap();
        let bytes = crate::core::threading::Shared::new(
            doc.encode(&mirx::document::EncodeOptions::new()).unwrap(),
        );

        type TestApp = App<FramebufSurface<fn(&[u8], PhysicalRect)>>;
        let mut app: TestApp = App::headless(4, 4);
        app.add_plugin(
            ImageResourcesPlugin::empty()
                .with_decode_budget(4096)
                .with_source("file", |_| Some("idx".into())),
        );
        app.add_plugin(
            ResourcePlugin::new()
                .with_cache(AssetCacheConfig::new().block_size(64).max_requests(1))
                .with_source("file", move |_| {
                    core::future::ready(Ok(MemFile(bytes.clone())))
                }),
        );
        app.tick();
        let images = app
            .world
            .resource::<ResourceManager<Texture<'static>>>()
            .unwrap();
        let mut decoded = images.resolve("idx");
        for _ in 0..32 {
            if decoded.width() == 4 {
                break;
            }
            images.poll_pending(&mut Context::from_waker(Waker::noop()));
            decoded = images.resolve("idx");
        }
        assert_eq!(decoded.width(), 4);

        let dec_a = decoded
            .repaletted(IndexedPalette::from_rgba_bytes(&pal_a).unwrap())
            .unwrap();
        let dec_b = decoded
            .repaletted(IndexedPalette::from_rgba_bytes(&pal_b).unwrap())
            .unwrap();
        assert_ne!(TextureKey::from(&decoded), TextureKey::from(&dec_a));
        assert_ne!(TextureKey::from(&dec_a), TextureKey::from(&dec_b));
        assert_eq!(
            TextureKey::from(&dec_b),
            TextureKey::from(
                &decoded
                    .repaletted(IndexedPalette::from_rgba_bytes(&pal_b).unwrap())
                    .unwrap()
            )
        );
    }
}
