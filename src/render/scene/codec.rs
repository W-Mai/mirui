use alloc::vec::Vec;

use crate::render::scene::SceneOp;

pub use mirx::scene::{CodecError, VectorEncodeError, VectorLoadError, VectorReadError};

pub fn encode_scene(ops: &[SceneOp]) -> Result<Vec<u8>, VectorEncodeError> {
    let mirx_ops: alloc::vec::Vec<mirx::scene::SceneOp> =
        ops.iter().cloned().map(Into::into).collect();
    mirx::scene::Scene::from_ops(mirx_ops).encode()
}

pub fn decode_scene(payload: &[u8]) -> Result<Vec<SceneOp>, VectorReadError> {
    decode_scene_with(payload, &crate::render::mirx::default_payload_limits())
}

pub fn decode_scene_with(
    payload: &[u8],
    limits: &mirx::reader::PayloadLimits,
) -> Result<Vec<SceneOp>, VectorReadError> {
    let scene = mirx::scene::Scene::decode_with_limits(payload, limits)?;
    Ok(scene.ops.into_iter().map(Into::into).collect())
}

pub fn load_scene_from_mirx(
    bytes: &[u8],
    limits: &mirx::reader::PayloadLimits,
) -> Result<Vec<SceneOp>, VectorLoadError> {
    let scene = mirx::scene::Scene::from_mirx_with_limits(bytes, limits)?;
    Ok(scene.ops.into_iter().map(Into::into).collect())
}

#[cfg(test)]
#[path = "../../../tests/unit/render/scene/codec.rs"]
mod tests;
