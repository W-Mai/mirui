use super::{MIRUI_KANI_SHARDS, check_mirui_kani_shards};
use std::fs;
use std::path::PathBuf;

#[test]
fn mirui_kani_shards_partition_every_kani_module_exactly_once() {
    let root = PathBuf::from(crate::project_root());
    check_mirui_kani_shards(&root)
        .expect("every mirui kani_proofs module must belong to one shard");
}

#[test]
fn verify_workflow_schedules_every_mirui_kani_shard() {
    let root = PathBuf::from(crate::project_root());
    let workflow = fs::read_to_string(root.join(".github/workflows/verify.yml"))
        .expect("read .github/workflows/verify.yml");
    for shard in MIRUI_KANI_SHARDS {
        assert!(
            workflow.contains(shard.name),
            "verify.yml is missing Kani shard `{}`",
            shard.name
        );
    }
}
