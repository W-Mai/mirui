use vstd::prelude::*;

verus! {

pub open spec fn spec_u16_le(b0: u8, b1: u8) -> u16 {
    (b0 as u16) | ((b1 as u16) << 8)
}

pub open spec fn spec_u32_le(b0: u8, b1: u8, b2: u8, b3: u8) -> u32 {
    (b0 as u32) | ((b1 as u32) << 8) | ((b2 as u32) << 16) | ((b3 as u32) << 24)
}

pub proof fn lemma_u16_le_roundtrip(value: u16)
    ensures
        spec_u16_le(value as u8, (value >> 8) as u8) == value,
{
    assert((((value as u8) as u16) | (((value >> 8) as u8) as u16) << 8) == value) by (bit_vector);
}

pub proof fn lemma_u32_le_roundtrip(value: u32)
    ensures
        spec_u32_le(
            value as u8,
            (value >> 8) as u8,
            (value >> 16) as u8,
            (value >> 24) as u8,
        ) == value,
{
    assert(
        (((value as u8) as u32)
            | ((((value >> 8) as u8) as u32) << 8)
            | ((((value >> 16) as u8) as u32) << 16)
            | ((((value >> 24) as u8) as u32) << 24))
            == value
    ) by (bit_vector);
}

} // verus!
