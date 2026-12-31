use super::NumberInput;

#[kani::proof]
fn proof_number_input_clamp_raw_and_clamp_value_never_panic_or_return_non_finite() {
    let v: f32 = kani::any();
    let min: f32 = kani::any();
    let max: f32 = kani::any();
    let precision: u8 = kani::any();

    let raw = NumberInput::clamp_raw(v, min, max);
    assert!(raw.is_finite());

    if min.is_finite() && max.is_finite() {
        let lo = min.min(max);
        let hi = min.max(max);
        assert!(raw >= lo && raw <= hi);
    }

    let mut input = NumberInput::new(0.0, 0.0, 1.0);
    input.min = min;
    input.max = max;
    input.precision = precision;

    let clamped = input.clamp_value(v);
    assert!(clamped.is_finite());
    if min.is_finite() && max.is_finite() {
        let lo = min.min(max);
        let hi = min.max(max);
        assert!(clamped >= lo && clamped <= hi);
    }
}
