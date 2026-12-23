use vstd::prelude::*;

use super::Layout;

verus! {

pub open spec fn spec_layout_u8(layout: Layout) -> u8 {
    match layout {
        Layout::Flat => 0x00u8,
        Layout::Chunk => 0x01u8,
    }
}

pub open spec fn spec_layout_from_u8(b: u8) -> Option<Layout> {
    if b == 0x00u8 {
        Some(Layout::Flat)
    } else if b == 0x01u8 {
        Some(Layout::Chunk)
    } else {
        None
    }
}

pub proof fn lemma_layout_bijection(layout: Layout, b: u8)
    ensures
        spec_layout_from_u8(spec_layout_u8(layout)) == Some(layout),
        match spec_layout_from_u8(b) {
            Some(l) => spec_layout_u8(l) == b,
            None => b != 0x00u8 && b != 0x01u8,
        },
{
}

} // verus!
