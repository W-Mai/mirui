use super::{CmapIndex, GlyphId, GlyphIds};

#[kani::proof]
#[kani::unwind(5)]
fn proof_cmap_open_get_and_lookup_untrusted() {
    let buf: [u8; 12] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= buf.len());

    let Ok(cmap) = CmapIndex::open(&buf[..len]) else {
        return;
    };
    let idx: usize = kani::any();
    assert_eq!(cmap.get(idx).is_some(), idx < cmap.len());

    let scalar: char = kani::any();
    let found = cmap.lookup(scalar);
    let mut linear = None;
    for i in 0..cmap.len() {
        let entry = cmap.get(i).unwrap();
        if entry.scalar() == scalar {
            linear = Some(entry.glyph_id());
        }
    }
    assert_eq!(found, linear);
}

#[kani::proof]
#[kani::unwind(7)]
fn proof_cmap_lookup_interior_binary_search() {
    let buf: [u8; 30] = kani::any();
    let count: usize = kani::any();
    kani::assume(count <= 5);
    let Ok(cmap) = CmapIndex::open(&buf[..count * 6]) else {
        return;
    };

    let scalar: char = kani::any();
    let found = cmap.lookup(scalar);
    let mut linear = None;
    for i in 0..cmap.len() {
        let entry = cmap.get(i).unwrap();
        if entry.scalar() == scalar {
            linear = Some(entry.glyph_id());
        }
    }
    assert_eq!(found, linear);
}

#[kani::proof]
#[kani::unwind(5)]
fn proof_glyph_ids_open_get_and_ordinal_untrusted() {
    let buf: [u8; 6] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= buf.len());

    let Ok(ids) = GlyphIds::open(&buf[..len]) else {
        return;
    };
    let idx: usize = kani::any();
    assert_eq!(ids.get(idx).is_some(), idx < ids.len());

    let target = GlyphId::new(kani::any());
    match ids.ordinal(target) {
        Ok(pos) => assert_eq!(ids.get(pos), Some(target)),
        Err(pos) => {
            assert!(pos <= ids.len());
            if pos > 0 {
                assert!(ids.get(pos - 1).unwrap() < target);
            }
            if pos < ids.len() {
                assert!(ids.get(pos).unwrap() > target);
            }
        }
    }
}
