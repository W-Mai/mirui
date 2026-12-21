use super::*;

#[test]
fn lru_picks_oldest() {
    let mut s = LruState::default();
    Lru::on_insert(&mut s, 1);
    Lru::on_insert(&mut s, 2);
    Lru::on_insert(&mut s, 3);
    assert_eq!(Lru::pick_victim(&s), Some(1));

    Lru::on_access(&mut s, 1);
    assert_eq!(Lru::pick_victim(&s), Some(2));
}

#[test]
fn lru_remove_middle() {
    let mut s = LruState::default();
    Lru::on_insert(&mut s, 1);
    Lru::on_insert(&mut s, 2);
    Lru::on_insert(&mut s, 3);
    Lru::on_remove(&mut s, 2);
    assert_eq!(Lru::pick_victim(&s), Some(1));
    Lru::on_remove(&mut s, 1);
    assert_eq!(Lru::pick_victim(&s), Some(3));
    Lru::on_remove(&mut s, 3);
    assert_eq!(Lru::pick_victim(&s), None);
}
