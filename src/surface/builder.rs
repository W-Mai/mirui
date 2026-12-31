//! Composable capability traits and shared option blocks for surface builders.
//!
//! Shared properties across a family of surfaces live on small capability traits
//! ([`WindowSurfaceBuilder`], [`WakeLockSurfaceBuilder`],
//! [`VsyncSurfaceBuilder`], [`MsaaSurfaceBuilder`],
//! [`PresentationSurfaceBuilder`], `DisplayDeviceBuilder`) so unsupported
//! options fail to compile immediately instead of being silently ignored at
//! runtime. Backend-specific knobs stay as inherent methods on each concrete
//! `*SurfaceBuilder`.

use super::scale::{PresentFilter, ScalePolicy};

/// Shared presentation scaling and resampling options for surfaces that present
/// a backing framebuffer (`SdlSurface`, `SoftwareUploadSurface`,
/// `WebCanvasSurface`).
///
/// Implements [`PresentationSurfaceBuilder`] itself so applications can prepare
/// one `PresentationOptions` value and pass it via
/// [`PresentationSurfaceBuilder::presentation`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[must_use]
pub struct PresentationOptions {
    pub scale_policy: ScalePolicy,
    pub present_filter: PresentFilter,
}

impl PresentationOptions {
    pub const fn new() -> Self {
        Self {
            scale_policy: ScalePolicy::Native,
            present_filter: PresentFilter::Linear,
        }
    }
}

/// Shared chainable presentation scaling and filtering configuration for
/// composited framebuffer surfaces (`SdlSurfaceBuilder`,
/// `SoftwareUploadSurfaceBuilder`, `WebCanvasSurfaceBuilder`).
pub trait PresentationSurfaceBuilder: Sized {
    fn presentation_options_mut(&mut self) -> &mut PresentationOptions;

    /// Select how the logical viewport and backing physical resolution adapt to
    /// host drawable size and device pixel ratio.
    fn scale_policy(mut self, policy: ScalePolicy) -> Self {
        self.presentation_options_mut().scale_policy = policy;
        self
    }

    /// Select the resampling filter used when presenting a scaled framebuffer.
    fn present_filter(mut self, filter: PresentFilter) -> Self {
        self.presentation_options_mut().present_filter = filter;
        self
    }

    /// Apply a prepared [`PresentationOptions`] block.
    fn presentation(mut self, options: PresentationOptions) -> Self {
        *self.presentation_options_mut() = options;
        self
    }
}

impl PresentationSurfaceBuilder for PresentationOptions {
    fn presentation_options_mut(&mut self) -> &mut PresentationOptions {
        self
    }
}

#[cfg(feature = "std")]
mod desktop {
    use alloc::string::String;

    /// Window presentation mode for desktop windowed surfaces.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum WindowMode {
        #[default]
        Windowed,
        FullscreenDesktop,
    }

    /// Window frame and titlebar chrome style for desktop windowed surfaces.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub enum WindowChrome {
        /// Platform-native titlebar and frame (default).
        #[default]
        Standard,
        /// Full-bleed content view extending into the titlebar band.
        ///
        /// On macOS keeps native traffic lights, rounded window glass, and shadow;
        /// on Windows and Linux X11 removes system titlebar chrome while preserving
        /// resizing and [`crate::ui::WindowDragRegion`] dragging across both winit
        /// and SDL2 backends. On Linux Wayland, winit backends (`WgpuSurface`,
        /// `WgpuHost`, `SoftbufferHost`) support interactive move/resize natively;
        /// SDL2 backends do not expose Wayland `xdg_toplevel` move/resize serials.
        Integrated {
            /// Desired logical titlebar height (`None` uses platform default: 38 lpx).
            titlebar_height: Option<u16>,
            /// Optional macOS traffic-light origin `(x, y)` in logical pixels from top-left.
            traffic_light_offset: Option<(i16, i16)>,
        },
        /// Undecorated window with no system titlebar or caption buttons.
        Borderless,
    }

    impl WindowChrome {
        /// Default integrated titlebar height in logical pixels when none is specified.
        pub const DEFAULT_TITLEBAR_HEIGHT: u16 = 38;

        /// Full-bleed integrated titlebar using platform-standard height and traffic-light position.
        #[inline]
        pub const fn integrated() -> Self {
            Self::Integrated {
                titlebar_height: None,
                traffic_light_offset: None,
            }
        }

        /// Full-bleed integrated titlebar with an explicit logical height.
        #[inline]
        pub const fn integrated_height(height: u16) -> Self {
            Self::Integrated {
                titlebar_height: Some(height),
                traffic_light_offset: None,
            }
        }

        /// Full-bleed integrated titlebar with explicit logical height and macOS traffic-light origin.
        #[inline]
        pub const fn integrated_with_offset(height: u16, x: i16, y: i16) -> Self {
            Self::Integrated {
                titlebar_height: Some(height),
                traffic_light_offset: Some((x, y)),
            }
        }

        /// Pure undecorated window.
        #[inline]
        pub const fn borderless() -> Self {
            Self::Borderless
        }

        /// Resolved logical titlebar height (`0` for [`Self::Standard`] and [`Self::Borderless`]).
        #[inline]
        pub const fn effective_titlebar_height(self) -> u16 {
            match self {
                Self::Integrated {
                    titlebar_height, ..
                } => match titlebar_height {
                    Some(h) if h > 0 => h,
                    _ => Self::DEFAULT_TITLEBAR_HEIGHT,
                },
                Self::Standard | Self::Borderless => 0,
            }
        }
    }

    /// Unified multisample anti-aliasing request across GPU backends.
    ///
    /// Replaces divergent raw integer conventions (`0 = off` vs `1 = off`).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Msaa {
        Off,
        Samples(u8),
    }

    impl Msaa {
        /// Convert to WGPU sample count (`Off` -> `1`, `Samples(n)` -> `n`).
        #[cfg(feature = "wgpu")]
        pub(crate) const fn wgpu_sample_count(self) -> u32 {
            match self {
                Self::Off => 1,
                Self::Samples(count) => count as u32,
            }
        }

        /// Convert to SDL GL sample count (`Off` -> `0`, `Samples(n)` -> `n`).
        #[cfg(feature = "sdl-gpu")]
        pub(crate) const fn sdl_sample_count(self) -> u8 {
            match self {
                Self::Off => 0,
                Self::Samples(count) => count,
            }
        }
    }

    /// Reusable desktop window geometry and title options.
    ///
    /// Implements [`WindowSurfaceBuilder`] itself so applications can prepare
    /// one `WindowOptions` value and pass it to any desktop backend via
    /// [`WindowSurfaceBuilder::window`].
    #[derive(Clone, Debug, PartialEq, Eq)]
    #[must_use]
    pub struct WindowOptions {
        pub title: String,
        pub width: u16,
        pub height: u16,
        pub resizable: bool,
        pub min_size: Option<(u16, u16)>,
        pub max_size: Option<(u16, u16)>,
        pub mode: WindowMode,
        pub chrome: WindowChrome,
    }

    impl Default for WindowOptions {
        fn default() -> Self {
            Self {
                title: String::from("mirui"),
                width: 800,
                height: 600,
                resizable: true,
                min_size: None,
                max_size: None,
                mode: WindowMode::Windowed,
                chrome: WindowChrome::Standard,
            }
        }
    }

    impl WindowOptions {
        pub fn new() -> Self {
            Self::default()
        }
    }

    /// Shared chainable window configuration for desktop window surfaces
    /// (`WgpuSurfaceBuilder`, `SdlGpuSurfaceBuilder`, `SdlSurfaceBuilder`,
    /// `SoftbufferHost`).
    pub trait WindowSurfaceBuilder: Sized {
        fn window_options_mut(&mut self) -> &mut WindowOptions;

        fn title(mut self, title: impl Into<String>) -> Self {
            self.window_options_mut().title = title.into();
            self
        }

        fn size(mut self, width: u16, height: u16) -> Self {
            let opts = self.window_options_mut();
            opts.width = width;
            opts.height = height;
            self
        }

        fn resizable(mut self, resizable: bool) -> Self {
            self.window_options_mut().resizable = resizable;
            self
        }

        fn min_size(mut self, width: u16, height: u16) -> Self {
            self.window_options_mut().min_size = Some((width, height));
            self
        }

        fn max_size(mut self, width: u16, height: u16) -> Self {
            self.window_options_mut().max_size = Some((width, height));
            self
        }

        fn window_mode(mut self, mode: WindowMode) -> Self {
            self.window_options_mut().mode = mode;
            self
        }

        fn window_chrome(mut self, chrome: WindowChrome) -> Self {
            self.window_options_mut().chrome = chrome;
            self
        }

        fn window(mut self, options: WindowOptions) -> Self {
            *self.window_options_mut() = options;
            self
        }
    }

    impl WindowSurfaceBuilder for WindowOptions {
        fn window_options_mut(&mut self) -> &mut WindowOptions {
            self
        }
    }

    /// Display wake-lock / screen-saver inhibition for surfaces that support
    /// preventing display sleep natively (`Sdl`, `SdlGpu`).
    pub trait WakeLockSurfaceBuilder: Sized {
        fn keep_screen_on(self, enabled: bool) -> Self;
    }

    /// Vertical-sync control for surfaces backed by an explicit swapchain or
    /// presenter toggle (`Wgpu`, `SdlGpu`, `Sdl`).
    pub trait VsyncSurfaceBuilder: Sized {
        fn vsync(self, enabled: bool) -> Self;
    }

    /// Multisample anti-aliasing control for GPU-accelerated surfaces (`Wgpu`, `SdlGpu`).
    pub trait MsaaSurfaceBuilder: Sized {
        fn msaa(self, msaa: Msaa) -> Self;
    }
}

#[cfg(feature = "std")]
pub use desktop::{
    Msaa, MsaaSurfaceBuilder, VsyncSurfaceBuilder, WakeLockSurfaceBuilder, WindowChrome,
    WindowMode, WindowOptions, WindowSurfaceBuilder,
};

#[cfg(any(
    test,
    all(any(feature = "linux-fb", feature = "linux-drm"), target_os = "linux"),
    all(feature = "nuttx", target_os = "nuttx"),
))]
mod device_display {
    pub use crate::surface::scale::ScaleMode;

    /// Shared calibration options for direct OS framebuffer/DRM display devices.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    #[must_use]
    pub struct DisplayDeviceOptions {
        pub overscan_inset_percent: u8,
        pub scale: ScaleMode,
    }

    /// Shared chainable configuration for OS display device builders
    /// (`LinuxFbSurfaceBuilder`, `LinuxDrmSurfaceBuilder`, `NuttxFbSurfaceBuilder`).
    pub trait DisplayDeviceBuilder: Sized {
        fn display_device_options_mut(&mut self) -> &mut DisplayDeviceOptions;

        /// Inset the active viewport by `percent` on each side (capped at 25%).
        fn overscan_inset(mut self, percent: u8) -> Self {
            self.display_device_options_mut().overscan_inset_percent = percent;
            self
        }

        /// Override the display DPI scaling policy.
        fn scale(mut self, scale: ScaleMode) -> Self {
            self.display_device_options_mut().scale = scale;
            self
        }
    }

    impl DisplayDeviceBuilder for DisplayDeviceOptions {
        fn display_device_options_mut(&mut self) -> &mut DisplayDeviceOptions {
            self
        }
    }
}

#[cfg(any(
    test,
    all(any(feature = "linux-fb", feature = "linux-drm"), target_os = "linux"),
    all(feature = "nuttx", target_os = "nuttx"),
))]
pub use device_display::{DisplayDeviceBuilder, DisplayDeviceOptions};

#[cfg(all(test, feature = "std"))]
#[path = "../../tests/unit/surface/builder.rs"]
mod tests;
