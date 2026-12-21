use super::*;

#[test]
fn enchant_names_and_ids_are_unique() {
    assert_eq!(EnchantId::COUNT, BUILTIN_ENCHANTS.len());
    for (i, desc) in BUILTIN_ENCHANTS.iter().enumerate() {
        assert_eq!(desc.id as usize, i);
        assert_eq!(enchant_by_id(i as u16), Some(desc));
        assert_eq!(enchant_by_name(desc.name), Some(desc));
        assert!(
            BUILTIN_ENCHANTS[i + 1..]
                .iter()
                .all(|other| other.name != desc.name)
        );
    }
}
