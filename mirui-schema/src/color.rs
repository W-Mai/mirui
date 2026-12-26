//! Built-in theme colour token identifiers, declared in wire-code order.

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ColorTokenId {
    Surface,
    SurfaceVariant,
    OnSurface,
    OnSurfaceVariant,
    Primary,
    OnPrimary,
    Secondary,
    OnSecondary,
    Tertiary,
    OnTertiary,
    Success,
    Error,
    Outline,
    Shadow,
    Focus,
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
    (ColorTokenId::Error, "Error"),
    (ColorTokenId::Outline, "Outline"),
    (ColorTokenId::Shadow, "Shadow"),
    (ColorTokenId::Focus, "Focus"),
];

impl ColorTokenId {
    pub const COUNT: usize = BUILTIN_COLOR_TOKENS.len();

    pub const fn from_u16(raw: u16) -> Option<Self> {
        if (raw as usize) < Self::COUNT {
            Some(BUILTIN_COLOR_TOKENS[raw as usize].0)
        } else {
            None
        }
    }
}

pub fn color_token_by_name(name: &str) -> Option<ColorTokenId> {
    BUILTIN_COLOR_TOKENS
        .iter()
        .find_map(|(id, n)| (*n == name).then_some(*id))
}

pub fn color_token_by_id(id: ColorTokenId) -> Option<&'static str> {
    Some(BUILTIN_COLOR_TOKENS[id as usize].1)
}
