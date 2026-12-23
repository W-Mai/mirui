use super::IntegrityTable;

#[kani::proof]
#[kani::unwind(4)]
fn proof_integrity_table_open_and_intersecting_untrusted() {
    let raw: [u8; 24] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= raw.len());

    let Ok(table) = IntegrityTable::open(&raw[..len]) else {
        return;
    };
    assert_eq!(table.len(), len / super::INTEGRITY_RECORD_LEN);
    if table.len() == 2 {
        let r0 = table.get(0).unwrap().range();
        let r1 = table.get(1).unwrap().range();
        assert!(r0.start < r0.end);
        assert!(r1.start < r1.end);
        assert!(r0.end <= r1.start);
    }
    let start: u32 = kani::any();
    let end: u32 = kani::any();
    kani::assume(start <= end);
    let mut hits = table.intersecting(start..end);
    if let Some(item) = hits.next() {
        let r = item.range();
        assert!(r.end > start && r.start < end);
    }
}
