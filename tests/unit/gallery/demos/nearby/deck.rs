use super::*;
#[test]
fn reversing_the_deck_keeps_position_and_retained_viewport_shares() {
    let mut deck = Deck::default();
    deck.advance(true, 200, false);
    let middle = deck.expansion;
    assert!(middle > Fixed::ZERO && middle < Fixed::ONE);
    deck.advance(false, 0, false);
    assert_eq!(deck.expansion, middle);
    deck.advance(false, 540, true);
    assert_eq!(deck.expansion, middle);
    deck.advance(false, 540, false);
    assert_eq!(deck.expansion, Fixed::ZERO);
    for i in 0..=16 {
        let value = Fixed::from_ratio(i, 16);
        assert_eq!(shelf_share(value) + catalog_share(value), Fixed::ONE);
    }
}

#[test]
fn room_panel_retargets_from_its_current_progress() {
    let mut deck = Deck::default();
    deck.advance_panel(true, 100);
    let progress = deck.panel;
    assert!(progress > Fixed::ZERO && progress < Fixed::ONE);
    deck.advance_panel(false, 0);
    assert_eq!(deck.panel, progress);
    deck.advance_panel(false, 100);
    let closing = deck.panel;
    deck.advance_panel(true, 0);
    assert_eq!(deck.panel, closing);
    deck.advance_panel(true, 320);
    assert_eq!(deck.panel, Fixed::ONE);
    deck.advance_panel(false, 320);
    assert_eq!(deck.panel, Fixed::ZERO);
}
