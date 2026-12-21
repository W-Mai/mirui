use super::*;

#[test]
fn damage_ring_accumulates_missed_frames_without_full_repack() {
    let full = PhysicalRect::from_size(3840, 2160);
    let d_a = DamageRects::from_rect(PhysicalRect::new(100, 100, 640, 480).unwrap());
    let d_b = DamageRects::from_rect(PhysicalRect::new(200, 200, 640, 480).unwrap());
    let mut ring = DamageRing::<3>::new();

    // Frame 0: allocates slot 0, packs full.
    ring.record_damage(&d_a);
    assert_eq!(ring.choose_slot(|_| false), None);
    let s0 = ring.push_slot(full);
    assert_eq!(ring.take_slot_damage(s0, full).as_slice(), &[full]);

    // Frame 1: slot 0 was just presented -> allocates slot 1, packs full; slot 0 records d_b.
    ring.record_damage(&d_b);
    assert_eq!(ring.choose_slot(|_| false), None);
    let s1 = ring.push_slot(full);
    assert_eq!(ring.take_slot_damage(s1, full).as_slice(), &[full]);

    // Frame 2: slot 0 is idle -> reuses slot 0, packs ONLY d_b U d_a (never full 4K).
    ring.record_damage(&d_a);
    assert_eq!(ring.choose_slot(|_| false), Some(0));
    assert_eq!(
        ring.take_slot_damage(0, full).as_slice(),
        &[d_b.as_slice()[0].union(d_a.as_slice()[0])]
    );

    // Frame 3: slot 1 is idle -> reuses slot 1, packs ONLY d_a.
    ring.record_damage(&d_a);
    assert_eq!(ring.choose_slot(|_| false), Some(1));
    assert_eq!(ring.take_slot_damage(1, full), d_a);
}

#[test]
fn damage_ring_preserves_disjoint_opposite_corner_regions() {
    let full = PhysicalRect::from_size(2880, 1800);
    let top_toast = PhysicalRect::new(10, 72, 240, 58).unwrap();
    let bottom_dock = PhysicalRect::new(1026, 1690, 828, 104).unwrap();
    let mut frame = DamageRects::new();
    frame.push(top_toast);
    frame.push(bottom_dock);
    assert_eq!(frame.as_slice().len(), 2);
    assert_eq!(
        frame.total_pixels(),
        240 * 58 + 828 * 104,
        "opposite-corner regions must stay disjoint instead of uniting into 61% of the screen"
    );

    let mut ring = DamageRing::<3>::new();
    let s0 = ring.push_slot(full);
    ring.take_slot_damage(s0, full);
    let s1 = ring.push_slot(full);
    ring.take_slot_damage(s1, full);

    ring.record_damage(&frame);
    let taken = ring.take_slot_damage(0, full);
    assert_eq!(taken.as_slice().len(), 2);
    assert_eq!(taken.total_pixels(), 240 * 58 + 828 * 104);
}

#[test]
fn damage_ring_allocates_third_slot_when_earlier_slots_busy_and_falls_back_round_robin() {
    let full = PhysicalRect::from_size(1920, 1080);
    let d0 = DamageRects::from_rect(PhysicalRect::new(10, 10, 100, 100).unwrap());
    let mut ring = DamageRing::<3>::new();

    let s0 = ring.push_slot(full);
    ring.take_slot_damage(s0, full);
    let s1 = ring.push_slot(full);
    ring.take_slot_damage(s1, full);

    // Slot 0 still busy on GPU -> asks for slot 2.
    assert_eq!(ring.choose_slot(|idx| idx == 0), None);
    let s2 = ring.push_slot(full);
    ring.take_slot_damage(s2, full);
    assert_eq!(s2, 2);

    // All 3 slots busy -> round-robin fallback picks (last_presented + 1) % 3 = 0 != 2.
    ring.record_damage(&d0);
    assert_eq!(ring.choose_slot(|_| true), Some(0));
}

#[test]
fn damage_history_covers_single_double_triple_and_quad_buffer_ages() {
    let full = PhysicalRect::from_size(3840, 2160);
    let r0 = PhysicalRect::new(10, 10, 100, 100).unwrap();
    let r1 = PhysicalRect::new(200, 10, 100, 100).unwrap();
    let r2 = PhysicalRect::new(400, 10, 100, 100).unwrap();
    let r3 = PhysicalRect::new(600, 10, 100, 100).unwrap();
    let r4 = PhysicalRect::new(800, 10, 100, 100).unwrap();
    let d0 = DamageRects::from_rect(r0);
    let d1 = DamageRects::from_rect(r1);
    let d2 = DamageRects::from_rect(r2);
    let d3 = DamageRects::from_rect(r3);
    let d4 = DamageRects::from_rect(r4);

    let mut history = DamageHistory::<4>::new();
    // Brand-new buffer (age 0) always repacks full.
    assert_eq!(history.pack_rects(0, &d0, full).as_slice(), &[full]);
    // Insufficient history for age 2 falls back safely to full.
    assert_eq!(history.pack_rects(2, &d0, full).as_slice(), &[full]);
    history.record_presented(&d0);

    // Single-buffered (age 1): packs only current damage.
    assert_eq!(history.pack_rects(1, &d1, full).as_slice(), &[r1]);
    // Double-buffered (age 2): keeps disjoint r1 and r0 separate (no wasted gap!).
    assert_eq!(history.pack_rects(2, &d1, full).as_slice(), &[r1, r0]);
    // Triple-buffered (age 3) with only 1 prior frame -> falls back to full.
    assert_eq!(history.pack_rects(3, &d1, full).as_slice(), &[full]);
    history.record_presented(&d1);

    // Triple-buffered (age 3) now has 2 prior frames (d1, d0).
    assert_eq!(history.pack_rects(3, &d2, full).as_slice(), &[r2, r1, r0]);
    history.record_presented(&d2);

    // Quad-buffered (age 4) covers r3 + r2 + r1 + r0 disjointly.
    assert_eq!(
        history.pack_rects(4, &d3, full).as_slice(),
        &[r3, r2, r1, r0]
    );
    history.record_presented(&d3);

    // Age 5 uses all 4 tracked frames; age 6 exceeds DEPTH + 1 -> full.
    assert_eq!(
        history.pack_rects(5, &d4, full).as_slice(),
        &[r4, r3, r2, r1, r0]
    );
    assert_eq!(history.pack_rects(6, &d4, full).as_slice(), &[full]);

    // Reset clears history after resize.
    history.reset();
    assert_eq!(history.pack_rects(2, &d4, full).as_slice(), &[full]);
}

#[test]
fn pack_strided_supports_both_xrgb_and_opaque_bgra_and_rejects_oob() {
    let mut src = [0u8; 4 * 2 * 4];
    // Pixel (1, 1) = RGBA(0x12, 0x34, 0x56, 0x80)
    src[5 * 4..5 * 4 + 4].copy_from_slice(&[0x12, 0x34, 0x56, 0x80]);
    // Pixel (2, 1) = RGBA(0xAB, 0xCD, 0xEF, 0x40)
    src[6 * 4..6 * 4 + 4].copy_from_slice(&[0xAB, 0xCD, 0xEF, 0x40]);

    let rect = PhysicalRect::new(1, 1, 2, 1).unwrap();

    // XRGB (OPAQUE_ALPHA = false), packed stride = 4.
    let mut xrgb = [0xDEAD_BEEFu32; 8];
    assert!(pack_rgba8888_rect_to_bgra_strided::<false>(
        &src, 4, &mut xrgb, 4, rect
    ));
    assert_eq!(xrgb[4], 0xDEAD_BEEF);
    assert_eq!(xrgb[5], 0x0012_3456);
    assert_eq!(xrgb[6], 0x00AB_CDEF);
    assert_eq!(xrgb[7], 0xDEAD_BEEF);

    // Opaque BGRA (OPAQUE_ALPHA = true), padded dst stride = 6 (row 1 starts at 6).
    let mut bgra = [0xDEAD_BEEFu32; 12];
    assert!(pack_rgba8888_rect_to_bgra_strided::<true>(
        &src, 4, &mut bgra, 6, rect
    ));
    assert_eq!(bgra[6], 0xDEAD_BEEF);
    assert_eq!(bgra[7], 0xFF12_3456);
    assert_eq!(bgra[8], 0xFFAB_CDEF);
    assert_eq!(bgra[9], 0xDEAD_BEEF);

    // Out-of-bounds rect rejected without panicking or mutating dst.
    let mut tiny = [0x1122_3344u32; 2];
    assert!(!pack_rgba8888_rect_to_bgra_strided::<true>(
        &src, 4, &mut tiny, 4, rect
    ));
    assert_eq!(tiny, [0x1122_3344; 2]);
}
