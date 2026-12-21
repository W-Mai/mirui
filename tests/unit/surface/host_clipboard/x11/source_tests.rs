use super::*;

#[test]
fn timestamp_order_wraps_and_transfer_metadata_stays_bounded() {
    assert!(precedes(u32::MAX - 1, 2));
    assert!(!precedes(2, u32::MAX - 1));
    assert!(!precedes(x11rb::CURRENT_TIME, 2));
    assert!(!precedes(2, 2));
    let bytes = core::mem::size_of::<Transfer>() * TRANSFERS;
    assert!(bytes <= 2048);
    println!("X11 sender transfer metadata: {bytes} bytes");
}
