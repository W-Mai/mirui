//! Built-in theme colour token identifiers.

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorTokenId {
    Surface = 0,
    SurfaceVariant = 1,
    OnSurface = 2,
    OnSurfaceVariant = 3,
    Primary = 4,
    OnPrimary = 5,
    Secondary = 6,
    OnSecondary = 7,
    Tertiary = 8,
    OnTertiary = 9,
    Success = 10,
    Warning = 11,
    Error = 12,
    Outline = 13,
    Shadow = 14,
}

pub const BUILTIN_COLOR_TOKENS: &[(ColorTokenId, &str)] = &[
    (ColorTokenId::Surface, "Surface"),
    (ColorTokenId::SurfaceVariant, "SurfaceVariant"),
    (ColorTokenId::OnSurface, "OnSurface"),
    (ColorTokenId::OnSurfaceVariant, "OnSurfaceVariant"),
    (ColorTokenId::Primary, "Primary"),
    (ColorTokenId::OnPrimary, "OnPrimary"),
    (ColorTokenId::Secondary, "Secondary"),
    (ColorTokenId::OnSecondary, "OnSecondary"),
    (ColorTokenId::Tertiary, "Tertiary"),
    (ColorTokenId::OnTertiary, "OnTertiary"),
    (ColorTokenId::Success, "Success"),
    (ColorTokenId::Warning, "Warning"),
    (ColorTokenId::Error, "Error"),
    (ColorTokenId::Outline, "Outline"),
    (ColorTokenId::Shadow, "Shadow"),
];

pub fn color_token_by_name(name: &str) -> Option<ColorTokenId> {
    BUILTIN_COLOR_TOKENS
        .iter()
        .find_map(|(id, n)| (*n == name).then_some(*id))
}

pub fn color_token_by_id(id: ColorTokenId) -> Option<&'static str> {
    BUILTIN_COLOR_TOKENS
        .iter()
        .find_map(|(i, n)| (*i == id).then_some(*n))
}
