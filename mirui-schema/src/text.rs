//! String forms of the `paragraph` and page transition properties.

use crate::ease::EaseId;
use crate::wire::token_enum;

token_enum!(
    /// Leading segment of a paragraph string, named after the `ParagraphStyle`
    /// constructor it selects.
    ParagraphBase {
        Label => "label",
        LabelStart => "label_start",
        LabelEnd => "label_end",
        Default => "default",
    }
);

impl ParagraphBase {
    /// Resolves a `ParagraphStyle` constructor name.
    pub fn from_constructor(name: &str) -> Option<Self> {
        match name {
            "new" => Some(Self::Default),
            _ => Self::from_token(name),
        }
    }

    /// Resolves the leading segment of a paragraph string.
    pub fn from_segment(segment: &str) -> Option<Self> {
        match segment {
            "body" => Some(Self::Default),
            _ => Self::from_constructor(segment),
        }
    }
}

token_enum!(
    /// Key of a `;key=value` paragraph segment.
    ParagraphKey {
        Wrap => "wrap",
        Align => "align",
        VerticalAlign => "valign",
        Overflow => "overflow",
        MaxLines => "max_lines",
        LineHeight => "line_height",
        Direction => "dir",
    }
);

impl ParagraphKey {
    /// `ParagraphStyle` modifier that writes this key.
    pub const fn method(self) -> &'static str {
        match self {
            Self::Wrap => "with_wrap",
            Self::Align => "with_align",
            Self::VerticalAlign => "with_vertical_align",
            Self::Overflow => "with_overflow",
            Self::MaxLines => "with_max_lines",
            Self::LineHeight => "with_line_height",
            Self::Direction => "with_direction",
        }
    }

    pub fn from_method(method: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|key| key.method() == method)
    }
}

token_enum!(TextWrap {
    NoWrap => "nowrap",
    Word => "word",
    Grapheme => "grapheme",
});
token_enum!(TextAlign {
    Start => "start",
    Center => "center",
    End => "end",
    Justify => "justify",
});
token_enum!(TextVerticalAlign {
    Start => "start",
    Center => "center",
    End => "end",
});
token_enum!(TextOverflow {
    Clip => "clip",
    Ellipsis => "ellipsis",
});
token_enum!(TextDirection {
    Auto => "auto",
    LeftToRight => "ltr",
    RightToLeft => "rtl",
});

token_enum!(
    /// Leading segment of a page transition string.
    PageTransitionKind {
        None => "none",
        Slide => "slide",
        Fade => "fade",
        Custom => "custom",
    }
);

token_enum!(
    /// Trailing segment of a slide transition string. An absent segment, an empty
    /// one, and [`PAGE_DIRECTION_AUTO`] leave the direction to the navigation.
    PageDirection {
        Forward => "forward",
        Backward => "backward",
    }
);

pub const PAGE_DIRECTION_AUTO: &str = "auto";

/// Duration of a slide or fade string without one.
pub const PAGE_TRANSITION_MS: u16 = 200;

/// Easing of a slide or fade string without one.
pub const PAGE_TRANSITION_EASE: EaseId = EaseId::EaseOutCubic;
