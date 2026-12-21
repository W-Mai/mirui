mod chapters;
mod model;
mod rules;
mod solver;
mod types;

#[cfg(test)]
#[path = "../../../../tests/unit/gallery/play/fold/tests.rs"]
mod tests;

pub(crate) use chapters::{CHAPTER_MECHANICS, CHAPTER_NAMES, CHAPTER_TIPS};
pub(crate) use model::FoldModel;
#[cfg(any(feature = "persistence", test))]
#[allow(unused_imports)]
pub(crate) use model::SAVE_LEN;
pub(crate) use types::{FoldBoard, FoldMessage, HullPose};
