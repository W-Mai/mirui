use alloc::vec::Vec;

use crate::audio::{
    AUDIO_HEADER_LEN, AudioCodec, AudioReadError, AudioView, QoaStreamDecoder, encode_audio_mirx,
    encode_audio_payload, encode_qoa,
};
use crate::reader::PayloadLimits;
use crate::{ChunkType, Document, Reader};

fn synth_sine_pcm(samples: usize, channels: u8, sample_rate: u32) -> Vec<i16> {
    let mut out = Vec::with_capacity(samples * usize::from(channels));
    let period = (sample_rate / 440).max(4);
    let period_r = (sample_rate / 660).max(4);
    for i in 0..samples {
        let phase = ((i as u32 % period) * 65_536) / period;
        let x = (phase as i32) - 32_768;
        let l =
            (4i64 * i64::from(x) * i64::from(32_768 - x.abs()) / 32_768 * 20_000 / 32_768) as i16;
        out.push(l);
        if channels == 2 {
            let phase_r = ((i as u32 % period_r) * 65_536) / period_r;
            let xr = (phase_r as i32) - 32_768;
            let r = (4i64 * i64::from(xr) * i64::from(32_768 - xr.abs()) / 32_768 * 16_000 / 32_768)
                as i16;
            out.push(r);
        }
    }
    out
}

#[test]
fn qoa_roundtrip_mono_and_stereo_preserve_signal_and_reset_cleanly() {
    for (channels, rate, samples) in [(1u8, 24_000u32, 6_000usize), (2u8, 16_000u32, 5_200usize)] {
        let pcm = synth_sine_pcm(samples, channels, rate);
        let qoa = encode_qoa(&pcm, channels, rate).expect("encode_qoa");
        let mut dec = QoaStreamDecoder::open(&qoa).expect("open qoa");
        assert_eq!(dec.channels(), channels);
        assert_eq!(dec.sample_rate(), rate);
        assert_eq!(dec.total_samples(), samples as u32);

        let mut max_err = 0i32;
        let mut count = 0usize;
        while let Some([l, r]) = dec.next_frame_stereo() {
            if channels == 1 {
                assert_eq!(l, r);
                max_err = max_err.max((i32::from(pcm[count]) - i32::from(l)).abs());
            } else {
                max_err = max_err.max((i32::from(pcm[count * 2]) - i32::from(l)).abs());
                max_err = max_err.max((i32::from(pcm[count * 2 + 1]) - i32::from(r)).abs());
            }
            count += 1;
        }
        assert_eq!(count, samples);
        assert!(
            max_err < 1200,
            "QOA error too high for ch={channels} rate={rate}: {max_err}"
        );

        dec.reset();
        assert_eq!(dec.decoded_samples(), 0);
        assert!(dec.next_frame_mono().is_some());
    }
}

#[test]
fn canonical_audio_chunk_roundtrips_through_document_and_reader() {
    let pcm = synth_sine_pcm(1200, 1, 24_000);
    let mirx = encode_audio_mirx(&pcm, 1, 24_000).expect("encode_audio_mirx");

    let reader = Reader::open(&mirx).expect("Reader::open");
    let primary = reader.primary().expect("primary chunk");
    assert_eq!(primary.chunk_type(), ChunkType::AUDIO);
    let view = primary
        .audio(&PayloadLimits::EMBEDDED)
        .expect("preflight audio")
        .expect("AUDIO chunk");
    assert_eq!(view.codec(), AudioCodec::Qoa);
    assert_eq!(view.channels(), 1);
    assert_eq!(view.sample_rate(), 24_000);
    assert_eq!(view.sample_count(), 1200);
    assert_eq!(view.duration_ms(), 50);

    let doc = Document::open(&mirx).expect("Document::open");
    let primary_id = doc.primary().expect("doc primary");
    let doc_audio = doc
        .chunks()
        .find(|c| c.id() == primary_id)
        .expect("chunk ref")
        .audio()
        .expect("doc audio");
    assert_eq!(doc_audio, view);
}

#[test]
fn audio_view_rejects_malformed_truncated_and_oversized_payloads() {
    let pcm = synth_sine_pcm(200, 1, 24_000);
    let payload = encode_audio_payload(&pcm, 1, 24_000).expect("payload");

    // Enforces PayloadLimits::max_audio_bytes
    let tiny = PayloadLimits::EMBEDDED.with_max_audio_bytes(payload.len() - 1);
    assert!(matches!(
        AudioView::open(&payload, &tiny),
        Err(AudioReadError::PayloadTooLarge { .. })
    ));

    // Rejects truncated QOA body
    assert_eq!(
        AudioView::open(&payload[..payload.len() - 3], &PayloadLimits::EMBEDDED),
        Err(AudioReadError::InvalidCodecStream)
    );

    // Rejects corrupted magic & non-zero reserved flags
    let mut bad_magic = payload.clone();
    bad_magic[0] = b'X';
    assert_eq!(
        AudioView::open(&bad_magic, &PayloadLimits::EMBEDDED),
        Err(AudioReadError::BadMagic)
    );
    let mut bad_flags = payload.clone();
    bad_flags[6] = 1;
    assert_eq!(
        AudioView::open(&bad_flags, &PayloadLimits::EMBEDDED),
        Err(AudioReadError::ReservedNonZero)
    );

    // Rejects sample count mismatch between MRAU header and QOA header
    let mut mismatch = payload.clone();
    mismatch[AUDIO_HEADER_LEN + 7] ^= 1;
    assert_eq!(
        AudioView::open(&mismatch, &PayloadLimits::EMBEDDED),
        Err(AudioReadError::InvalidCodecStream)
    );
}
