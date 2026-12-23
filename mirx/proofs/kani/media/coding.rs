use super::CodingTable;

#[kani::proof]
#[kani::unwind(5)]
fn proof_coding_table_open_untrusted() {
    let raw: [u8; 20] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= raw.len());

    if let Ok(table) = CodingTable::open(&raw[..len]) {
        assert!(!table.is_empty());
        assert_eq!(table.byte_len(), len);
        let i: usize = kani::any();
        kani::assume(i < table.len());
        let rec = table.get(i).unwrap();
        assert!(rec.params().len() <= len);
        assert_eq!(table.get(table.len()), None);
        assert_eq!(table.get(usize::MAX), None);
    }
}
