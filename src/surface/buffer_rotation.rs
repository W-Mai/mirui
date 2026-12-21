use crate::render::RenderError;

#[derive(Default)]
pub(super) struct BufferRotation {
    pub drawing: usize,
    scanout: usize,
    pub pending: bool,
}

impl BufferRotation {
    pub fn prepare(&mut self, count: usize) -> Result<(), RenderError> {
        if self.pending {
            return Err(RenderError::SurfaceUnavailable);
        }
        if count > 1 && self.drawing == self.scanout {
            self.drawing = (self.drawing + 1) % count;
        }
        Ok(())
    }

    pub fn complete(&mut self) {
        self.scanout = self.drawing;
        self.pending = false;
    }
}

#[cfg(test)]
#[path = "../../tests/unit/surface/buffer_rotation.rs"]
mod tests;
