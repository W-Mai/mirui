#![allow(dead_code, unused_imports)]

use std::collections::VecDeque;

use mirui::render::texture::Texture;
use mirui::surface::framebuf::FramebufSurface;
use mirui::surface::{DisplayInfo, FramebufferAccess, InputEvent, SafeAreaInsets, Surface};
use mirui::types::{Fixed, PhysicalRect, Viewport};

#[cfg(not(feature = "sync"))]
pub use mirui_test_support::sync_cells::local as source_cells;
#[cfg(feature = "sync")]
pub use mirui_test_support::sync_cells::sync as source_cells;

/// Cloneable in-memory persistence store shared by persistence integration tests.
#[cfg(feature = "persistence")]
#[derive(Clone, Default)]
pub struct SharedStore(pub std::rc::Rc<std::cell::RefCell<mirui::core::storage::MemoryStorage>>);

#[cfg(feature = "persistence")]
impl mirui::core::storage::Storage for SharedStore {
    fn read(&self, key: &str) -> Result<Option<Vec<u8>>, mirui::core::storage::StorageError> {
        self.0.borrow().read(key)
    }

    fn write(
        &mut self,
        key: &str,
        value: &[u8],
    ) -> Result<mirui::core::storage::WriteOutcome, mirui::core::storage::StorageError> {
        self.0.borrow_mut().write(key, value)
    }

    fn remove(&mut self, key: &str) -> Result<(), mirui::core::storage::StorageError> {
        self.0.borrow_mut().remove(key)
    }
}

/// Configurable headless [`Surface`] with a queued input stream and optional
/// deferred viewport / safe-area updates.
pub struct QueuedSurface {
    pub framebuffer: FramebufSurface<fn(&[u8], PhysicalRect)>,
    pub events: VecDeque<InputEvent>,
    pub viewport: Viewport,
    pub safe_area: SafeAreaInsets,
    pub pending_geometry: Option<(Viewport, SafeAreaInsets)>,
}

impl QueuedSurface {
    pub fn new(width: u16, height: u16, events: impl IntoIterator<Item = InputEvent>) -> Self {
        Self {
            framebuffer: FramebufSurface::new(width, height, |_, _| {}),
            events: events.into_iter().collect(),
            viewport: Viewport::new(width, height, Fixed::ONE),
            safe_area: SafeAreaInsets::default(),
            pending_geometry: None,
        }
    }
}

impl Surface for QueuedSurface {
    fn display_info(&self) -> DisplayInfo {
        let (width, height) = self.viewport.logical_size();
        DisplayInfo {
            width,
            height,
            scale: self.viewport.scale(),
            ..self.framebuffer.display_info()
        }
    }

    fn physical_size(&self) -> (u32, u32) {
        let (width, height) = self.viewport.physical_size();
        (u32::from(width), u32::from(height))
    }

    fn viewport(&self) -> Viewport {
        self.viewport
    }

    fn safe_area_insets(&self) -> SafeAreaInsets {
        self.safe_area
    }

    fn flush(&mut self, area: PhysicalRect) -> Result<(), mirui::render::RenderError> {
        self.framebuffer.flush(area)
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        if let Some((viewport, safe_area)) = self.pending_geometry.take() {
            self.viewport = viewport;
            self.safe_area = safe_area;
        }
        self.events.pop_front()
    }
}

impl mirui::render::DefaultRenderer for QueuedSurface {
    type Factory = mirui::render::SwRendererFactory;

    fn default_renderer(&self) -> Self::Factory {
        mirui::render::SwRendererFactory::platform_default()
    }
}

impl FramebufferAccess for QueuedSurface {
    fn framebuffer(&mut self) -> Texture<'_> {
        self.framebuffer.framebuffer()
    }
}
