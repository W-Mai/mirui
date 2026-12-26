use super::{Fixed, Rect, SplitDirection, resolve_split};

fn any_bounded_fixed(min_px: i16, max_px: i16) -> Fixed {
    let v: i16 = kani::any();
    kani::assume((min_px..=max_px).contains(&v));
    Fixed::from_int(i32::from(v))
}

#[kani::proof]
fn proof_resolve_split_partition_clamping_and_panic_free() {
    let direction = if kani::any() {
        SplitDirection::Horizontal
    } else {
        SplitDirection::Vertical
    };
    let content = Rect::new(
        any_bounded_fixed(-1024, 1024),
        any_bounded_fixed(-1024, 1024),
        any_bounded_fixed(-16, 2048),
        any_bounded_fixed(-16, 2048),
    );
    let ratio_bits: i32 = kani::any();
    kani::assume((-512..=1024).contains(&ratio_bits));
    let ratio = Fixed::from_bits(ratio_bits);

    let min_first = any_bounded_fixed(-16, 2048);
    let min_second = any_bounded_fixed(-16, 2048);
    let handle_size = any_bounded_fixed(-16, 2048);
    let first_visible: bool = kani::any();
    let second_visible: bool = kani::any();
    let snap_cells: bool = kani::any();

    let geom = resolve_split(
        content,
        direction,
        ratio,
        min_first,
        min_second,
        handle_size,
        first_visible,
        second_visible,
        snap_cells,
    );

    match (first_visible, second_visible) {
        (false, false) => {
            assert!(geom.collapsed);
            assert_eq!(geom.first, Rect::ZERO);
            assert_eq!(geom.handle, Rect::ZERO);
            assert_eq!(geom.second, Rect::ZERO);
        }
        (true, false) => {
            assert!(geom.collapsed);
            assert_eq!(geom.first, content);
            assert_eq!(geom.handle, Rect::ZERO);
            assert_eq!(geom.second, Rect::ZERO);
        }
        (false, true) => {
            assert!(geom.collapsed);
            assert_eq!(geom.first, Rect::ZERO);
            assert_eq!(geom.handle, Rect::ZERO);
            assert_eq!(geom.second, content);
        }
        (true, true) => {
            assert!(!geom.collapsed);
            let (
                origin,
                total,
                first_pos,
                first_len,
                handle_pos,
                handle_len,
                second_pos,
                second_len,
            ) = match direction {
                SplitDirection::Horizontal => (
                    content.x,
                    content.w.max(Fixed::ZERO),
                    geom.first.x,
                    geom.first.w,
                    geom.handle.x,
                    geom.handle.w,
                    geom.second.x,
                    geom.second.w,
                ),
                SplitDirection::Vertical => (
                    content.y,
                    content.h.max(Fixed::ZERO),
                    geom.first.y,
                    geom.first.h,
                    geom.handle.y,
                    geom.handle.h,
                    geom.second.y,
                    geom.second.h,
                ),
            };

            assert!(first_len >= Fixed::ZERO);
            assert!(handle_len >= Fixed::ZERO);
            assert!(second_len >= Fixed::ZERO);
            assert_eq!(first_len + handle_len + second_len, total);
            assert_eq!(first_pos, origin);
            assert_eq!(handle_pos, first_pos + first_len);
            assert_eq!(second_pos, handle_pos + handle_len);

            let avail = (total - handle_len).max(Fixed::ZERO);
            let min1 = min_first.max(Fixed::ZERO);
            let min2 = min_second.max(Fixed::ZERO);
            if !snap_cells && min1 + min2 <= avail {
                assert!(first_len >= min1);
                assert!(second_len >= min2);
            }
        }
    }
}
