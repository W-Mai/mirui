use super::input::{KeyModifiers, PhysicalKey};

const BITSET_WORDS: usize = 4;

/// Retained physical keyboard state for the current application frame.
///
/// Tracks currently held keys ([`Self::is_down`]), one-frame press/release
/// transitions ([`Self::just_pressed`], [`Self::just_released`]), directional
/// axes ([`Self::axis`]), and active modifier keys ([`Self::modifiers`]) in a
/// fixed-size bitset with zero heap allocations.
///
/// Press edges ignore OS auto-repeat. Frame transitions are cleared at the end
/// of each update tick, and all held keys are cleared automatically on focus
/// loss, visibility loss, or application suspension to prevent stuck inputs.
#[mirui::native(opaque, resource)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyboardState {
    down: [u64; BITSET_WORDS],
    just_pressed: [u64; BITSET_WORDS],
    just_released: [u64; BITSET_WORDS],
    modifiers: KeyModifiers,
}

const _: () = {
    assert!(core::mem::size_of::<PhysicalKey>() == 1);
};

#[inline(always)]
const fn slot(key: PhysicalKey) -> (usize, u64) {
    let code = key as usize;
    (code >> 6, 1u64 << (code & 63))
}

#[inline(always)]
const fn bit_is_set(words: &[u64; BITSET_WORDS], key: PhysicalKey) -> bool {
    let (word, mask) = slot(key);
    let [w0, w1, w2, w3] = *words;
    let bits = match word {
        0 => w0,
        1 => w1,
        2 => w2,
        _ => w3,
    };
    (bits & mask) != 0
}

#[mirui::native]
impl KeyboardState {
    /// Create an empty keyboard state with no keys held.
    pub const fn new() -> Self {
        Self {
            down: [0; BITSET_WORDS],
            just_pressed: [0; BITSET_WORDS],
            just_released: [0; BITSET_WORDS],
            modifiers: KeyModifiers {
                shift: false,
                control: false,
                alt: false,
                meta: false,
            },
        }
    }

    /// Return `true` while `key` is currently held down.
    #[inline]
    pub const fn is_down(&self, key: PhysicalKey) -> bool {
        bit_is_set(&self.down, key)
    }

    /// Return `true` on the tick `key` transitioned from up to down (ignores OS auto-repeat).
    #[inline]
    pub const fn just_pressed(&self, key: PhysicalKey) -> bool {
        bit_is_set(&self.just_pressed, key)
    }

    /// Return `true` on the tick `key` transitioned from down to up.
    #[inline]
    pub const fn just_released(&self, key: PhysicalKey) -> bool {
        bit_is_set(&self.just_released, key)
    }

    /// Return `-1`, `0`, or `+1` from opposing movement keys (`0` when neither or both are held).
    #[inline]
    pub const fn axis(&self, negative: PhysicalKey, positive: PhysicalKey) -> i8 {
        self.is_down(positive) as i8 - self.is_down(negative) as i8
    }

    /// Return the active keyboard modifier flags.
    #[inline]
    pub const fn modifiers(&self) -> KeyModifiers {
        self.modifiers
    }

    /// Return `true` if any physical key is currently held down.
    #[inline]
    pub const fn is_any_key_down(&self) -> bool {
        let [w0, w1, w2, w3] = self.down;
        (w0 | w1 | w2 | w3) != 0
    }

    /// Return `true` if any key in `keys` is currently held down.
    #[native(skip)]
    #[inline]
    pub fn any_down(&self, keys: &[PhysicalKey]) -> bool {
        keys.iter().any(|&key| self.is_down(key))
    }

    /// Return `true` if any key in `keys` transitioned down on this tick.
    #[native(skip)]
    #[inline]
    pub fn any_just_pressed(&self, keys: &[PhysicalKey]) -> bool {
        keys.iter().any(|&key| self.just_pressed(key))
    }

    #[native(skip)]
    pub(crate) fn record_key(
        &mut self,
        physical: Option<PhysicalKey>,
        pressed: bool,
        modifiers: Option<KeyModifiers>,
        repeat: Option<bool>,
    ) {
        if let Some(key) = physical {
            let (word, mask) = slot(key);
            let was_down = self.down[word] & mask != 0;
            if pressed {
                self.down[word] |= mask;
                if !was_down && repeat != Some(true) {
                    self.just_pressed[word] |= mask;
                }
            } else {
                self.down[word] &= !mask;
                if was_down {
                    self.just_released[word] |= mask;
                }
            }
        }
        if let Some(mods) = modifiers {
            self.modifiers = mods;
        } else if let Some(key) = physical {
            match key {
                PhysicalKey::ShiftLeft | PhysicalKey::ShiftRight => {
                    self.modifiers.shift = self.is_down(PhysicalKey::ShiftLeft)
                        || self.is_down(PhysicalKey::ShiftRight);
                }
                PhysicalKey::ControlLeft | PhysicalKey::ControlRight => {
                    self.modifiers.control = self.is_down(PhysicalKey::ControlLeft)
                        || self.is_down(PhysicalKey::ControlRight);
                }
                PhysicalKey::AltLeft | PhysicalKey::AltRight => {
                    self.modifiers.alt =
                        self.is_down(PhysicalKey::AltLeft) || self.is_down(PhysicalKey::AltRight);
                }
                PhysicalKey::SuperLeft | PhysicalKey::SuperRight => {
                    self.modifiers.meta = self.is_down(PhysicalKey::SuperLeft)
                        || self.is_down(PhysicalKey::SuperRight);
                }
                _ => {}
            }
        }
    }

    #[native(skip)]
    pub(crate) fn clear_frame_edges(&mut self) {
        self.just_pressed = [0; BITSET_WORDS];
        self.just_released = [0; BITSET_WORDS];
    }

    #[native(skip)]
    pub(crate) fn clear(&mut self) {
        self.down = [0; BITSET_WORDS];
        self.just_pressed = [0; BITSET_WORDS];
        self.just_released = [0; BITSET_WORDS];
        self.modifiers = KeyModifiers::default();
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/input/event/keyboard_state.rs"]
mod tests;
