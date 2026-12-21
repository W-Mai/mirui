use alloc::collections::VecDeque;
use std::io;
use std::sync::atomic::Ordering;

use super::fb::FbDevice;
use super::input::{KeyInput, TouchInput};

use super::{fb_path_for_display, signal};
use crate::input::event::input::InputEvent;
use crate::render::texture::Texture;
use crate::surface::scale::{ScaleMode, compute_scale};
use crate::surface::{DisplayInfo, FramebufferAccess, Surface};
use crate::types::Fixed;

#[derive(Debug, Clone)]
pub struct NuttxConfig<'a> {
    pub fb_path: Option<&'a str>,
    pub touch_path: Option<&'a str>,
    pub keyboard_path: Option<&'a str>,
    pub display_index: u8,
    pub overscan_inset_percent: u8,
    /// `AutoDpi` falls back to `Fixed::ONE` here: NuttX doesn't report panel mm.
    pub scale: ScaleMode,
    /// PAN every frame. virtio-gpu needs it (its vsync_loop only flushes on
    /// a queued paninfo); SPI LCD drivers never consume paninfo, so PAN there
    /// fills the ring and any later `FBIO_WAITFORVSYNC` blocks forever.
    /// `None` auto-detects by pixel size: ≥32-bit → on, narrower → off.
    pub use_paninfo: Option<bool>,
}

impl<'a> Default for NuttxConfig<'a> {
    fn default() -> Self {
        Self {
            fb_path: None,
            touch_path: Some("/dev/input0"),
            keyboard_path: None,
            display_index: 0,
            overscan_inset_percent: 0,
            scale: ScaleMode::default(),
            use_paninfo: None,
        }
    }
}

pub struct NuttxFbSurface {
    fb: FbDevice,
    width: u16,
    height: u16,
    line_length: usize,
    view_byte_offset: usize,
    scale: Fixed,
    touch: Option<TouchInput>,
    keyboard: Option<KeyInput>,
    queue: VecDeque<InputEvent>,
}

impl NuttxFbSurface {
    pub fn open(cfg: NuttxConfig<'_>) -> io::Result<Self> {
        let derived;
        let fb_path = match cfg.fb_path {
            Some(p) => p,
            None => {
                derived = fb_path_for_display(cfg.display_index);
                derived.as_str()
            }
        };
        let fb = FbDevice::open(fb_path, cfg.use_paninfo)?;

        let inset = cfg.overscan_inset_percent.min(25) as u32;
        let width = u16::try_from(fb.xres as u32 * (100 - 2 * inset) / 100).unwrap_or(fb.xres);
        let height = u16::try_from(fb.yres as u32 * (100 - 2 * inset) / 100).unwrap_or(fb.yres);
        let bytes_per_pixel = fb.format.bytes_per_pixel();
        let off_x = (fb.xres - width) / 2;
        let off_y = (fb.yres - height) / 2;
        let view_byte_offset = off_y as usize * fb.stride + off_x as usize * bytes_per_pixel;

        let view_span =
            (height as usize).saturating_sub(1) * fb.stride + width as usize * bytes_per_pixel;
        match view_byte_offset.checked_add(view_span) {
            Some(end) if end <= fb.fblen => {}
            _ => return Err(io::Error::other("nuttx fb: view extents exceed fblen")),
        }

        let scale = compute_scale(cfg.scale, fb.xres, fb.yres, 0, 0);
        let (logical_w, logical_h) = crate::surface::logical_from_physical(width, height, scale);

        let touch = match cfg.touch_path {
            Some(p) => match TouchInput::open(p, logical_w, logical_h, width, height, off_x, off_y)
            {
                Ok(t) => Some(t),
                Err(err) => {
                    crate::warn!(target: "mirui::nuttx", "skipping touch {p}: {err}");
                    None
                }
            },
            None => None,
        };

        let keyboard = match cfg.keyboard_path {
            Some(p) => match KeyInput::open(p) {
                Ok(k) => Some(k),
                Err(err) => {
                    crate::warn!(target: "mirui::nuttx", "skipping keyboard {p}: {err}");
                    None
                }
            },
            None => None,
        };

        if let Err(err) = signal::install() {
            crate::error!(target: "mirui::nuttx", "sigaction install failed: {err}");
        }

        Ok(Self {
            fb,
            width,
            height,
            line_length: 0,
            view_byte_offset,
            scale,
            touch,
            keyboard,
            queue: VecDeque::new(),
        }
        .finalize_stride())
    }

    fn finalize_stride(mut self) -> Self {
        self.line_length = self.fb.stride;
        self
    }
}

impl crate::render::factory::DefaultRenderer for NuttxFbSurface {
    type Factory = crate::render::factory::SwRendererFactory;

    fn default_renderer(&self) -> Self::Factory {
        crate::render::factory::SwRendererFactory::platform_default()
    }
}

impl Surface for NuttxFbSurface {
    fn display_info(&self) -> DisplayInfo {
        let (width, height) =
            crate::surface::logical_from_physical(self.width, self.height, self.scale);
        DisplayInfo {
            width,
            height,
            scale: self.scale,
            format: self.fb.format,
        }
    }

    fn physical_size(&self) -> (u32, u32) {
        (self.width as u32, self.height as u32)
    }

    fn flush(
        &mut self,
        area: crate::types::PhysicalRect,
    ) -> Result<(), crate::render::RenderError> {
        let x = area.x().min(self.width);
        let y = area.y().min(self.height);
        let xe = area.right().min(self.width);
        let ye = area.bottom().min(self.height);
        let w = xe.saturating_sub(x);
        let h = ye.saturating_sub(y);
        if w == 0 || h == 0 {
            return Ok(());
        }
        self.fb
            .flush(x, y, w, h)
            .map_err(|_| crate::render::RenderError::BackendFailure)
    }

    fn end_flush(&mut self) -> Result<(), crate::render::RenderError> {
        self.fb
            .pan()
            .map_err(|_| crate::render::RenderError::BackendFailure)?;
        self.fb
            .wait_vsync()
            .map_err(|_| crate::render::RenderError::BackendFailure)
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        if signal::QUIT_FLAG.swap(false, Ordering::Relaxed) {
            return Some(InputEvent::Quit);
        }
        if let Some(ev) = self.queue.pop_front() {
            return Some(ev);
        }
        if let Some(t) = &mut self.touch {
            t.drain_into(&mut self.queue);
        }
        if let Some(k) = &mut self.keyboard {
            k.drain_into(&mut self.queue);
        }
        self.queue.pop_front()
    }
}

impl FramebufferAccess for NuttxFbSurface {
    fn framebuffer(&mut self) -> Texture<'_> {
        // SAFETY: `fbmem`/`fblen` come from FBIOGET_PLANEINFO at open and
        // stay valid for the FbDevice's lifetime; open validated the view
        // span fits within `fblen`, so the subtraction can't underflow.
        // `&mut self` rules out a second live slice into the same memory.
        let slice: &mut [u8] = unsafe {
            core::slice::from_raw_parts_mut(
                self.fb.fbmem.add(self.view_byte_offset),
                self.fb.fblen - self.view_byte_offset,
            )
        };
        let mut tex = Texture::new(slice, self.width, self.height, self.fb.format)
            .expect("valid pixel storage");
        tex.stride = self.line_length;
        tex
    }
}
