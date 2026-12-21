use crate::core::persistence::EncodeOutcome;
use crate::core::persistence::{ModelCodec, PersistenceError, PersistencePlugin};
use crate::gallery::play::post::{PostModel, PostProgress, SAVE_LEN};
use crate::prelude::{App, RendererFactory, Surface};

/// Keeps the stars and best score of every shift, and the shift in play.
pub(super) struct PostArchive;

impl ModelCodec for PostArchive {
    type Model = PostModel;
    type Prepared = PostProgress;

    fn encode(
        &self,
        model: &PostModel,
        output: &mut alloc::vec::Vec<u8>,
    ) -> Result<EncodeOutcome, PersistenceError> {
        output.clear();
        output
            .try_reserve_exact(SAVE_LEN)
            .map_err(|_| PersistenceError::Capacity)?;
        output.resize(SAVE_LEN, 0);
        model
            .encode_into(output)
            .map_err(|_| PersistenceError::Encoding)?;
        Ok(EncodeOutcome::Encoded)
    }

    fn prepare(&self, _: &PostModel, bytes: &[u8]) -> Result<PostProgress, PersistenceError> {
        PostModel::decode_progress(bytes).map_err(|_| PersistenceError::InvalidArchive)
    }

    fn apply(&self, model: &mut PostModel, progress: PostProgress) {
        model.restore(progress);
    }
}

pub(super) fn install_persistence<B, F>(app: &mut App<B, F>)
where
    B: Surface,
    F: RendererFactory<B>,
{
    use crate::gallery::play::storage::gallery_storage;

    let storage = match gallery_storage("mirui_pocket_post.bin") {
        Ok(storage) => storage,
        Err(error) => {
            crate::warn!("pocket_post progress is not saved: {error}");
            return;
        }
    };
    app.add_plugin(
        PersistencePlugin::new(storage)
            .codec(PostArchive)
            .autosave(1000),
    );
}

#[cfg(test)]
#[path = "../../../../tests/unit/gallery/demos/pocket_post/persistence.rs"]
mod tests;
