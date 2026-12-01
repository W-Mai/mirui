//! Built-in animation easing curve identifiers.

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EaseId {
    Linear = 0,
    EaseIn = 1,
    EaseOut = 2,
    EaseInOut = 3,
    EaseInQuad = 4,
    EaseOutQuad = 5,
    EaseInOutQuad = 6,
    EaseInCubic = 7,
    EaseOutCubic = 8,
    EaseInOutCubic = 9,
    EaseOutBack = 10,
    EaseOutBounce = 11,
}

pub const BUILTIN_EASES: &[(EaseId, &str)] = &[
    (EaseId::Linear, "linear"),
    (EaseId::EaseIn, "ease_in"),
    (EaseId::EaseOut, "ease_out"),
    (EaseId::EaseInOut, "ease_in_out"),
    (EaseId::EaseInQuad, "ease_in_quad"),
    (EaseId::EaseOutQuad, "ease_out_quad"),
    (EaseId::EaseInOutQuad, "ease_in_out_quad"),
    (EaseId::EaseInCubic, "ease_in_cubic"),
    (EaseId::EaseOutCubic, "ease_out_cubic"),
    (EaseId::EaseInOutCubic, "ease_in_out_cubic"),
    (EaseId::EaseOutBack, "ease_out_back"),
    (EaseId::EaseOutBounce, "ease_out_bounce"),
];

pub fn ease_by_name(name: &str) -> Option<EaseId> {
    BUILTIN_EASES
        .iter()
        .find_map(|(id, n)| (*n == name).then_some(*id))
}

pub fn ease_by_id(id: EaseId) -> Option<&'static str> {
    BUILTIN_EASES
        .iter()
        .find_map(|(i, n)| (*i == id).then_some(*n))
}
