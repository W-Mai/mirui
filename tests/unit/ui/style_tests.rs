use super::*;
use crate::types::Color;

#[test]
fn default_text_color_tracks_on_surface() {
    let s = Style::default();
    assert_eq!(s.text_color, None);
    assert_eq!(
        Typography::local(&s).text_color,
        ThemedColor::Token(ColorToken::OnSurface)
    );
}

#[test]
fn default_bg_and_border_are_none() {
    let s = Style::default();
    assert!(s.bg_color.is_none());
    assert!(s.border_color.is_none());
}

#[test]
fn set_bg_color_accepts_raw_and_token() {
    let mut s = Style::default();
    s.set_bg_color(Color::rgb(1, 2, 3));
    assert_eq!(s.bg_color, Some(ThemedColor::Raw(Color::rgb(1, 2, 3))));
    s.set_bg_color(ColorToken::Surface);
    assert_eq!(s.bg_color, Some(ThemedColor::Token(ColorToken::Surface)));
}

#[test]
fn clear_bg_color_resets_to_none() {
    let mut s = Style::default();
    s.set_bg_color(Color::rgb(1, 2, 3));
    s.clear_bg_color();
    assert!(s.bg_color.is_none());
}

#[test]
fn font_size_is_optional_and_never_zero() {
    let mut style = Style::default();
    assert_eq!(style.font_size, FontSize::Inherit);
    assert_eq!(style.set_font_size(24).font_size, FontSize::Pixels(24));
    assert_eq!(style.set_font_size(0).font_size, FontSize::Pixels(1));
    assert_eq!(style.clear_font_size().font_size, FontSize::Inherit);
}
