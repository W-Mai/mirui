use super::*;

#[test]
fn window_options_chains_via_window_surface_builder_trait() {
    fn configure<B: WindowSurfaceBuilder>(b: B) -> B {
        b.title("Gallery")
            .size(1024, 768)
            .resizable(false)
            .min_size(320, 240)
            .max_size(1920, 1080)
            .window_mode(WindowMode::FullscreenDesktop)
    }

    let opts = configure(WindowOptions::new());
    assert_eq!(opts.title, "Gallery");
    assert_eq!((opts.width, opts.height), (1024, 768));
    assert!(!opts.resizable);
    assert_eq!(opts.min_size, Some((320, 240)));
    assert_eq!(opts.max_size, Some((1920, 1080)));
    assert_eq!(opts.mode, WindowMode::FullscreenDesktop);
}

#[test]
fn display_device_options_chains_via_display_device_builder_trait() {
    use crate::surface::scale::ScaleMode;
    use crate::types::Fixed;

    fn calibrate<B: DisplayDeviceBuilder>(b: B) -> B {
        b.overscan_inset(5)
            .scale(ScaleMode::Fixed(Fixed::from_int(2)))
    }

    let opts = calibrate(DisplayDeviceOptions::default());
    assert_eq!(opts.overscan_inset_percent, 5);
    assert_eq!(opts.scale, ScaleMode::Fixed(Fixed::from_int(2)));
}

#[test]
fn presentation_options_chains_via_presentation_surface_builder_trait() {
    use crate::surface::{PresentFilter, ScalePolicy, VirtualFit};

    fn configure<B: PresentationSurfaceBuilder>(b: B) -> B {
        b.scale_policy(ScalePolicy::virtual_contain(480, 270))
            .present_filter(PresentFilter::Nearest)
    }

    let opts = configure(PresentationOptions::new());
    assert_eq!(
        opts.scale_policy,
        ScalePolicy::Virtual {
            size: (480, 270),
            fit: VirtualFit::Contain,
        }
    );
    assert_eq!(opts.present_filter, PresentFilter::Nearest);
    assert_eq!(
        PresentationOptions::default().scale_policy,
        ScalePolicy::Native
    );
    assert_eq!(
        PresentationOptions::default().present_filter,
        PresentFilter::Linear
    );
}

#[test]
fn desktop_builders_expose_exact_capability_matrix() {
    trait Fallback {
        const HAS: bool = false;
    }
    impl<T> Fallback for T {}

    struct HasWindow<T>(core::marker::PhantomData<T>);
    #[allow(dead_code)]
    impl<T: WindowSurfaceBuilder> HasWindow<T> {
        const HAS: bool = true;
    }
    struct HasVsync<T>(core::marker::PhantomData<T>);
    #[allow(dead_code)]
    impl<T: VsyncSurfaceBuilder> HasVsync<T> {
        const HAS: bool = true;
    }
    struct HasMsaa<T>(core::marker::PhantomData<T>);
    #[allow(dead_code)]
    impl<T: MsaaSurfaceBuilder> HasMsaa<T> {
        const HAS: bool = true;
    }
    struct HasPresentation<T>(core::marker::PhantomData<T>);
    #[allow(dead_code)]
    impl<T: PresentationSurfaceBuilder> HasPresentation<T> {
        const HAS: bool = true;
    }
    struct HasWakeLock<T>(core::marker::PhantomData<T>);
    #[allow(dead_code)]
    impl<T: WakeLockSurfaceBuilder> HasWakeLock<T> {
        const HAS: bool = true;
    }

    assert!(HasWindow::<WindowOptions>::HAS);
    assert!(!HasVsync::<WindowOptions>::HAS);
    assert!(!HasMsaa::<WindowOptions>::HAS);
    assert!(!HasPresentation::<WindowOptions>::HAS);
    assert!(!HasWakeLock::<WindowOptions>::HAS);
    assert!(HasPresentation::<PresentationOptions>::HAS);

    #[cfg(feature = "softbuffer")]
    {
        use crate::surface::softbuffer::SoftbufferHost;
        assert!(HasWindow::<SoftbufferHost>::HAS);
        assert!(!HasVsync::<SoftbufferHost>::HAS);
        assert!(!HasMsaa::<SoftbufferHost>::HAS);
        assert!(!HasPresentation::<SoftbufferHost>::HAS);
        assert!(!HasWakeLock::<SoftbufferHost>::HAS);
    }

    #[cfg(feature = "sdl")]
    {
        use crate::surface::sdl::SdlSurfaceBuilder;
        assert!(HasWindow::<SdlSurfaceBuilder>::HAS);
        assert!(HasVsync::<SdlSurfaceBuilder>::HAS);
        assert!(!HasMsaa::<SdlSurfaceBuilder>::HAS);
        assert!(HasPresentation::<SdlSurfaceBuilder>::HAS);
        assert!(HasWakeLock::<SdlSurfaceBuilder>::HAS);
        let _ = SdlSurfaceBuilder::default().keep_screen_on(true);
    }

    #[cfg(all(feature = "wgpu", not(any(target_os = "android", target_os = "ios"))))]
    {
        use crate::surface::wgpu_surface::WgpuSurfaceBuilder;
        assert!(HasWindow::<WgpuSurfaceBuilder>::HAS);
        assert!(HasVsync::<WgpuSurfaceBuilder>::HAS);
        assert!(HasMsaa::<WgpuSurfaceBuilder>::HAS);
        assert!(!HasPresentation::<WgpuSurfaceBuilder>::HAS);
        assert!(!HasWakeLock::<WgpuSurfaceBuilder>::HAS);
    }

    #[cfg(feature = "sdl-gpu")]
    {
        use crate::surface::sdl_gpu::SdlGpuSurfaceBuilder;
        assert!(HasWindow::<SdlGpuSurfaceBuilder>::HAS);
        assert!(HasVsync::<SdlGpuSurfaceBuilder>::HAS);
        assert!(HasMsaa::<SdlGpuSurfaceBuilder>::HAS);
        assert!(!HasPresentation::<SdlGpuSurfaceBuilder>::HAS);
        assert!(HasWakeLock::<SdlGpuSurfaceBuilder>::HAS);
        let _ = SdlGpuSurfaceBuilder::default().keep_screen_on(true);
    }
}
