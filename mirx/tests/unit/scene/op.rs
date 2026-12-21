use super::{Scene, SceneOp};

#[test]
fn push_appends_and_chains() {
    let mut scene = Scene::new();
    scene.push(SceneOp::GroupEnd).push(SceneOp::PopClip);

    assert_eq!(scene.ops, [SceneOp::GroupEnd, SceneOp::PopClip]);
}
