use super::super::{FIELD_OVERLAY_SHIFT, FIELD_STYLE};
use super::{
    RES_KIND_INDEX, Scanner, TAG_BORDER, TAG_EOF, TAG_GLYPH_RUN, TAG_GROUP_BEGIN, TAG_GROUP_END,
    VectorChunkHeader,
};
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

#[kani::proof]
#[kani::unwind(3)]
fn proof_scene_scanner_border_overlay_mask() {
    let overlay: u8 = kani::any();
    kani::assume(overlay < 4);
    let bits = overlay << FIELD_OVERLAY_SHIFT;

    // Payload after TAG_BORDER: bits(1) + rect(16) + width(4) + color(4) + opa(1) = 26 bytes.
    let mut body = [0u8; 26];
    body[0] = bits;

    let mut scanner = Scanner::new(&body, PayloadLimits::EMBEDDED);
    let res = scanner.scan_op(TAG_BORDER);
    assert_eq!(res.is_ok(), overlay <= 2);
    if res.is_ok() {
        assert_eq!(scanner.cursor.pos, body.len());
    }
}

#[kani::proof]
#[kani::unwind(3)]
fn proof_scene_scanner_glyph_run_field_style() {
    let flags: u8 = kani::any();
    let ul_tag: u8 = kani::any();
    let extra_bytes: usize = kani::any();
    kani::assume(extra_bytes <= 4);

    // Payload after TAG_GLYPH_RUN:
    // bits(1) + RES_KIND_INDEX(1)+u32(4) + ppem(2) + pos(8)+color(4)+opa(1) + count=0(1)
    // + flags(1) + ul_tag(1) + [0..=4] optional color bytes.
    let mut buf = [0u8; 28];
    buf[0] = FIELD_STYLE;
    buf[1] = RES_KIND_INDEX;
    // ppem = 16 (non-zero, little-endian)
    buf[6] = 16;
    buf[7] = 0;
    // count = 0 at buf[21]
    buf[22] = flags;
    buf[23] = ul_tag;
    let body = &buf[..24 + extra_bytes];

    let mut scanner = Scanner::new(body, PayloadLimits::EMBEDDED);
    let res = scanner.scan_op(TAG_GLYPH_RUN);

    let flags_ok = (flags & !0x0F) == 0;
    let ul_kind = ul_tag & 0x7F;
    let ul_has_color = (ul_tag & 0x80) != 0;
    let ul_ok = (ul_tag == 0) || (1..=5).contains(&ul_kind);
    let needs_color = (1..=5).contains(&ul_kind) && ul_has_color;
    let color_present = !needs_color || extra_bytes == 4;

    assert_eq!(res.is_ok(), flags_ok && ul_ok && color_present);
    if res.is_ok() {
        assert_eq!(scanner.cursor.pos, if needs_color { 28 } else { 24 });
    }
}
