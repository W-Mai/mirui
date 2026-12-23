use super::{Scanner, TAG_EOF, TAG_GROUP_BEGIN, TAG_GROUP_END, VectorChunkHeader};
use crate::reader::PayloadLimits;

#[kani::proof]
#[kani::unwind(4)]
fn proof_scene_scanner_validates_group_skip_target_strictly() {
    let target: u32 = kani::any();
    let t = target.to_le_bytes();
    let body = [
        TAG_GROUP_BEGIN,
        0,
        t[0],
        t[1],
        t[2],
        t[3],
        TAG_GROUP_END,
        TAG_EOF,
    ];
    let payload_len = VectorChunkHeader::SIZE + body.len();

    let res = Scanner::new(&body, PayloadLimits::EMBEDDED).scan(payload_len);
    assert_eq!(res.is_ok(), target == 7);
}

#[kani::proof]
#[kani::unwind(6)]
fn proof_scene_scanner_validates_nested_group_skip_targets() {
    let outer_target: u32 = kani::any();
    let inner_target: u32 = kani::any();
    let ot = outer_target.to_le_bytes();
    let it = inner_target.to_le_bytes();
    let body = [
        TAG_GROUP_BEGIN,
        0,
        ot[0],
        ot[1],
        ot[2],
        ot[3],
        TAG_GROUP_BEGIN,
        0,
        it[0],
        it[1],
        it[2],
        it[3],
        TAG_GROUP_END,
        TAG_GROUP_END,
        TAG_EOF,
    ];
    let payload_len = VectorChunkHeader::SIZE + body.len();

    let res = Scanner::new(&body, PayloadLimits::EMBEDDED).scan(payload_len);
    assert_eq!(res.is_ok(), outer_target == 14 && inner_target == 13);
}
