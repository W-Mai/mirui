use super::*;

#[test]
fn insertion_and_heapsort_match_std_across_sizes() {
    for len in [0, 1, 2, 3, 15, 16, 17, 64, 129] {
        let mut data: alloc::vec::Vec<u32> = (0..len as u32)
            .map(|i| i.wrapping_mul(2_654_435_761) ^ (i >> 3))
            .collect();
        let mut expected = data.clone();
        expected.sort();

        let mut ins = data.clone();
        insertion_sort_by(&mut ins, |a, b| a.cmp(b));
        assert_eq!(ins, expected, "insertion_sort failed for len={len}");

        heapsort_by(&mut data, |a, b| a.cmp(b));
        assert_eq!(data, expected, "heapsort failed for len={len}");
    }
}

#[test]
fn sort_entities_orders_by_id_then_generation() {
    let mut entities = [
        Entity {
            id: 4,
            generation: 2,
        },
        Entity {
            id: 1,
            generation: 3,
        },
        Entity {
            id: 4,
            generation: 1,
        },
        Entity {
            id: 1,
            generation: 0,
        },
    ];
    sort_entities(&mut entities);
    assert_eq!(
        entities,
        [
            Entity {
                id: 1,
                generation: 0,
            },
            Entity {
                id: 1,
                generation: 3,
            },
            Entity {
                id: 4,
                generation: 1,
            },
            Entity {
                id: 4,
                generation: 2,
            },
        ]
    );
}
