use super::BoundedVec;
use alloc::rc::Rc;

#[test]
fn push_pop_insert_remove_retain() {
    let mut v: BoundedVec<i32, 4> = BoundedVec::new();
    assert!(v.push(1).is_ok());
    assert!(v.push(3).is_ok());
    assert!(v.insert(1, 2).is_ok());
    assert_eq!(&v[..], &[1, 2, 3]);
    assert!(v.push(4).is_ok());
    assert_eq!(v.push(5), Err(5));
    assert_eq!(v.insert(0, 0), Err(0));
    assert_eq!(v.remove(0), 1);
    v.retain(|x| x % 2 == 0);
    assert_eq!(&v[..], &[2, 4]);
    assert_eq!(v.pop(), Some(4));
    v[0] = 7;
    assert_eq!(v.iter().copied().sum::<i32>(), 7);
    v.clear();
    assert!(v.is_empty());
}

#[test]
fn drops_every_live_element_once() {
    let marker = Rc::new(());
    {
        let mut v: BoundedVec<Rc<()>, 3> = BoundedVec::new();
        for _ in 0..3 {
            assert!(v.push(marker.clone()).is_ok());
        }
        drop(v.swap_remove(0));
        v.retain(|_| false);
        assert!(v.push(marker.clone()).is_ok());
        let copy = v.clone();
        assert_eq!(Rc::strong_count(&marker), 3);
        drop(copy);
    }
    assert_eq!(Rc::strong_count(&marker), 1);
}
