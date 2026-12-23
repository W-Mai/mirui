use super::{Cursor, Emitter, Pixel, PixelError, State};
use crate::image::SampleLayout;

fn check_untrusted_pixel<const CHANNELS: usize, const MAX_OUT: usize>(layout: SampleLayout) {
    let raw: [u8; 5] = kani::any();
    let input_len: usize = kani::any();
    kani::assume(input_len <= raw.len());
    let pixels: usize = kani::any();
    kani::assume(pixels <= 1);
    let out_len: usize = kani::any();
    kani::assume(out_len <= MAX_OUT);

    let codec = Pixel::new(layout).unwrap();
    let Ok(plan) = codec.plan(&raw[..input_len], pixels) else {
        return;
    };
    assert_eq!(plan.decoded_len(), pixels * CHANNELS);

    let mut out = [0u8; MAX_OUT];
    match plan.decode_into(&mut out[..out_len]) {
        Ok(written) => {
            assert_eq!(written, pixels * CHANNELS);
            assert!(out_len >= pixels * CHANNELS);
        }
        Err(PixelError::OutputTooSmall { needed, available }) => {
            assert_eq!(needed, pixels * CHANNELS);
            assert_eq!(available, out_len);
            assert!(out_len < pixels * CHANNELS);
        }
        Err(_) => unreachable!("validated Pixel plan only fails decode_into on undersized output"),
    }
}

fn check_pixel_single_roundtrip<const CHANNELS: usize>(layout: SampleLayout) {
    let input: [u8; CHANNELS] = kani::any();
    let codec = Pixel::new(layout).unwrap();
    let mut encoded = [0u8; 6];
    let written = codec
        .encode(
            &input,
            &mut Emitter {
                output: Some(&mut encoded),
                position: 0,
            },
        )
        .unwrap();
    assert!(written >= 1 && written <= CHANNELS + 1);

    let mut cursor = Cursor::new(&encoded[..written]);
    let mut state = State::new(codec);
    let (decoded, count) = state.read(&mut cursor).unwrap();
    assert_eq!(count, 1);
    assert!(cursor.is_empty());
    let check: usize = kani::any();
    kani::assume(check < CHANNELS);
    assert_eq!(decoded[check], input[check]);
    if CHANNELS == 3 {
        assert_eq!(decoded[3], 255);
    }
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_pixel_untrusted_rgb888() {
    check_untrusted_pixel::<3, 3>(SampleLayout::RGB888);
}

#[kani::proof]
#[kani::unwind(4)]
fn proof_pixel_untrusted_rgba8888() {
    check_untrusted_pixel::<4, 4>(SampleLayout::RGBA8888);
}

#[kani::proof]
#[kani::unwind(5)]
fn proof_pixel_roundtrip_rgb888() {
    check_pixel_single_roundtrip::<3>(SampleLayout::RGB888);
}

#[kani::proof]
#[kani::unwind(5)]
fn proof_pixel_roundtrip_rgba8888() {
    check_pixel_single_roundtrip::<4>(SampleLayout::RGBA8888);
}
