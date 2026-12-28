mod model;
mod templates;
mod types;

#[cfg(test)]
#[path = "../../../../tests/unit/gallery/play/pixel/tests.rs"]
mod tests;

pub(crate) use model::PixelModel;
#[cfg(feature = "persistence")]
pub(crate) use model::{PixelSave, SAVE_LEN};
#[allow(unused_imports)]
pub(crate) use types::{
    COLOR_COUNT, FRAME_COUNT, GRID_HEIGHT, GRID_WIDTH, PixelClipboardStatus, PixelFrame,
    PixelFrames, PixelModal, PixelTool, TEMPLATE_COUNT,
};
