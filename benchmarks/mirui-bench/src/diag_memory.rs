//! Layer 1E: Hardware pixel memory-wall diagnostics (`diag_memory_wall`).
//!
//! Benchmarks 4 fundamental `RGB565Swapped` pixel kernels across a cache-resident buffer
//! (`16 KiB` = 8,192 px) and a cache-spilling buffer (`136 KiB` = 69,632 px), with an
//! optional board-level [`PixelKernelAccelerator`] hook (e.g. ESP32-S3 PIE 128-bit SIMD)
//! validated against scalar outputs (`0 LSB` on fill/copy, `<= 1 LSB` per channel on blend).

use alloc::vec;
use alloc::vec::Vec;
use core::hint::black_box;

use mirui::core::time::clock_now_ns;

use crate::metrics::{BenchReport, DirtySummary, PhaseBreakdown, ThroughputMetric, TimingSummary};
use crate::profile::{BenchProfile, find_spec};
use crate::runner::PixelKernelAccelerator;

const CACHE_IN_PIXELS: usize = 8_192; // 16 KiB RGB565
const CACHE_OUT_PIXELS: usize = 69_632; // 136 KiB RGB565 (spills 64 KiB D-Cache)

#[inline(always)]
fn unpack_rgb565_be(px: u16) -> (u32, u32, u32) {
    let raw = u16::from_be(px);
    let r = u32::from((raw >> 11) & 0x1F);
    let g = u32::from((raw >> 5) & 0x3F);
    let b = u32::from(raw & 0x1F);
    (r, g, b)
}

#[inline(always)]
fn pack_rgb565_be(r: u32, g: u32, b: u32) -> u16 {
    let raw = ((r as u16) << 11) | ((g as u16) << 5) | (b as u16);
    raw.to_be()
}

/// Exact 5-bit SWAR reference matching `SwRenderer(SwQuality::CRISP)` (`0 LSB`).
#[inline(always)]
fn swar5_blend_u16_be(dst_be: u16, src_be: u16, alpha: u8) -> u16 {
    if alpha == 0 {
        return dst_be;
    }
    if alpha == 255 {
        return src_be;
    }
    let a5 = (u32::from(alpha) + 4) >> 3;
    if a5 == 0 {
        return dst_be;
    }
    if a5 >= 32 {
        return src_be;
    }
    let inv = 32 - a5;
    let d = u32::from(u16::from_be(dst_be));
    let s = u32::from(u16::from_be(src_be));
    let dp = (d | (d << 16)) & 0x07E0_F81F;
    let sp = (s | (s << 16)) & 0x07E0_F81F;
    let out = ((sp * a5 + dp * inv + 0x0200_8010) >> 5) & 0x07E0_F81F;
    ((out | (out >> 16)) as u16).to_be()
}

const COV4_A5: [u32; 16] = [0, 2, 4, 6, 9, 11, 13, 15, 17, 19, 21, 23, 26, 28, 30, 32];

fn swar5_blend_cov4(dst: &mut [u16], cov: &[u8], fg_pixel: u16) {
    let s = u32::from(u16::from_be(fg_pixel));
    let sp = (s | (s << 16)) & 0x07E0_F81F;
    for (pair_idx, &byte) in cov.iter().enumerate() {
        let base = pair_idx * 2;
        if base + 1 >= dst.len() {
            break;
        }
        for sub in 0..2 {
            let n = usize::from(if sub == 0 { byte >> 4 } else { byte & 0x0F });
            if n == 0 {
                continue;
            }
            if n == 15 {
                dst[base + sub] = fg_pixel;
                continue;
            }
            let a5 = COV4_A5[n];
            let inv = 32 - a5;
            let d = u32::from(u16::from_be(dst[base + sub]));
            let dp = (d | (d << 16)) & 0x07E0_F81F;
            let out = ((sp * a5 + dp * inv + 0x0200_8010) >> 5) & 0x07E0_F81F;
            dst[base + sub] = ((out | (out >> 16)) as u16).to_be();
        }
    }
}

/// Scalar reference `fill_solid` (`RGB565Swapped`).
pub fn scalar_fill_solid(dst: &mut [u16], pixel: u16) {
    dst.fill(pixel);
}

/// Scalar reference `copy_blit` (`RGB565Swapped`).
pub fn scalar_copy_blit(dst: &mut [u16], src: &[u16]) {
    dst.copy_from_slice(src);
}

/// Scalar reference `blend_const_alpha` (`RGB565Swapped`, alpha in `0..=255`).
pub fn scalar_blend_const_alpha(dst: &mut [u16], src: &[u16], alpha: u8) {
    let a = u32::from(alpha);
    let inv = 255 - a;
    for (d, &s) in dst.iter_mut().zip(src.iter()) {
        let (dr, dg, db) = unpack_rgb565_be(*d);
        let (sr, sg, sb) = unpack_rgb565_be(s);
        let r = (sr * a + dr * inv + 127) / 255;
        let g = (sg * a + dg * inv + 127) / 255;
        let b = (sb * a + db * inv + 127) / 255;
        *d = pack_rgb565_be(r, g, b);
    }
}

/// Scalar reference `blend_coverage_4bit` (`RGB565Swapped`, 2 nibbles/byte, high nibble first).
pub fn scalar_blend_coverage_4bit(dst: &mut [u16], cov: &[u8], fg_pixel: u16) {
    let (fr, fg, fb) = unpack_rgb565_be(fg_pixel);
    for (pair_idx, &byte) in cov.iter().enumerate() {
        let base = pair_idx * 2;
        if base + 1 >= dst.len() {
            break;
        }
        for sub in 0..2 {
            let cov4 = u32::from(if sub == 0 { byte >> 4 } else { byte & 0x0F });
            if cov4 == 0 {
                continue;
            }
            if cov4 == 15 {
                dst[base + sub] = fg_pixel;
                continue;
            }
            let inv = 15 - cov4;
            let (dr, dg, db) = unpack_rgb565_be(dst[base + sub]);
            let r = (fr * cov4 + dr * inv + 7) / 15;
            let g = (fg * cov4 + dg * inv + 7) / 15;
            let b = (fb * cov4 + db * inv + 7) / 15;
            dst[base + sub] = pack_rgb565_be(r, g, b);
        }
    }
}

fn max_channel_lsb_diff(a: &[u16], b: &[u16]) -> u32 {
    let mut max_err = 0u32;
    for (&pa, &pb) in a.iter().zip(b.iter()) {
        if pa == pb {
            continue;
        }
        let (ar, ag, ab) = unpack_rgb565_be(pa);
        let (br, bg, bb) = unpack_rgb565_be(pb);
        let er = ar.abs_diff(br);
        let eg = ag.abs_diff(bg);
        let eb = ab.abs_diff(bb);
        max_err = max_err.max(er).max(eg).max(eb);
    }
    max_err
}

fn measure_mpix_s(pixels: usize, rounds: u32, mut f: impl FnMut()) -> f64 {
    for _ in 0..2 {
        f();
    }
    let t0 = clock_now_ns();
    for _ in 0..rounds {
        f();
    }
    let t1 = clock_now_ns();
    let elapsed_s = (t1.saturating_sub(t0).max(1) as f64) * 1e-9;
    ((pixels as f64) * f64::from(rounds) / elapsed_s) / 1e6
}

/// Run `diag_memory_wall` on the supplied target buffers (or owned buffers if `None`).
///
/// Boards with external PSRAM can pass `external_dst` / `external_src` slices placed in
/// PSRAM while letting the small `16 KiB` working set sit in internal SRAM, revealing the
/// exact memory-wall ratio between on-chip SRAM and external SPI RAM.
pub fn run_memory_wall(
    profile: BenchProfile,
    external_buffers: Option<(&mut [u16], &[u16])>,
    accelerator: Option<&dyn PixelKernelAccelerator>,
) -> BenchReport {
    let spec = find_spec("diag_memory_wall").expect("spec");

    // @bench-snippet:start diag_memory_wall
    let mut sram_dst = vec![0x1234u16; CACHE_IN_PIXELS];
    let sram_src: Vec<u16> = (0..CACHE_IN_PIXELS)
        .map(|i| {
            pack_rgb565_be(
                (i & 31) as u32,
                ((i >> 2) & 63) as u32,
                ((i >> 5) & 31) as u32,
            )
        })
        .collect();
    let sram_cov: Vec<u8> = (0..(CACHE_IN_PIXELS / 2))
        .map(|i| (((i * 7) & 0x0F) as u8) << 4 | (((i * 13 + 3) & 0x0F) as u8))
        .collect();
    let fg = pack_rgb565_be(14, 32, 31);

    let rounds_small = match profile {
        BenchProfile::Rich => 40,
        BenchProfile::Compact | BenchProfile::Embedded => 12,
    };

    let t0_all = clock_now_ns();
    let sram_fill = measure_mpix_s(CACHE_IN_PIXELS, rounds_small, || {
        scalar_fill_solid(&mut sram_dst, fg);
        black_box(&sram_dst);
    });
    let sram_copy = measure_mpix_s(CACHE_IN_PIXELS, rounds_small, || {
        scalar_copy_blit(&mut sram_dst, &sram_src);
        black_box(&sram_dst);
    });
    let sram_blend = measure_mpix_s(CACHE_IN_PIXELS, rounds_small, || {
        scalar_blend_const_alpha(&mut sram_dst, &sram_src, 160);
        black_box(&sram_dst);
    });
    let sram_cov4 = measure_mpix_s(CACHE_IN_PIXELS, rounds_small, || {
        scalar_blend_coverage_4bit(&mut sram_dst, &sram_cov, fg);
        black_box(&sram_dst);
    });
    // @bench-snippet:end

    let mut submetrics = alloc::vec![
        ThroughputMetric::new("sram_fill_solid", "MPix/s", sram_fill),
        ThroughputMetric::new("sram_copy_blit", "MPix/s", sram_copy),
        ThroughputMetric::new("sram_blend_alpha", "MPix/s", sram_blend),
        ThroughputMetric::new("sram_blend_cov4", "MPix/s", sram_cov4),
    ];

    // Large cache-spilling / external RAM tier (skipped on Compact if caller didn't supply external RAM)
    let run_large = profile != BenchProfile::Compact || external_buffers.is_some();
    if run_large {
        let mut owned_dst;
        let owned_src;
        let (ext_dst, ext_src): (&mut [u16], &[u16]) = match external_buffers {
            Some((d, s)) => (d, s),
            None => {
                owned_dst = vec![0x2468u16; CACHE_OUT_PIXELS];
                owned_src = (0..CACHE_OUT_PIXELS)
                    .map(|i| {
                        pack_rgb565_be(
                            (i & 31) as u32,
                            ((i >> 2) & 63) as u32,
                            ((i >> 5) & 31) as u32,
                        )
                    })
                    .collect::<Vec<u16>>();
                (&mut owned_dst[..], &owned_src[..])
            }
        };
        let n = ext_dst.len().min(ext_src.len());
        let rounds_large = match profile {
            BenchProfile::Rich => 12,
            BenchProfile::Compact | BenchProfile::Embedded => 6,
        };
        if n > 0 {
            let ext_cov: Vec<u8> = (0..(n / 2))
                .map(|i| (((i * 7) & 0x0F) as u8) << 4 | (((i * 13 + 3) & 0x0F) as u8))
                .collect();
            let ext_fill = measure_mpix_s(n, rounds_large, || {
                scalar_fill_solid(&mut ext_dst[..n], fg);
                black_box(&ext_dst[..n]);
            });
            let ext_copy = measure_mpix_s(n, rounds_large, || {
                scalar_copy_blit(&mut ext_dst[..n], &ext_src[..n]);
                black_box(&ext_dst[..n]);
            });
            let ext_blend = measure_mpix_s(n, rounds_large, || {
                scalar_blend_const_alpha(&mut ext_dst[..n], &ext_src[..n], 160);
                black_box(&ext_dst[..n]);
            });
            let ext_cov4 = measure_mpix_s(n, rounds_large, || {
                scalar_blend_coverage_4bit(&mut ext_dst[..n], &ext_cov, fg);
                black_box(&ext_dst[..n]);
            });
            submetrics.push(ThroughputMetric::new("ext_fill_solid", "MPix/s", ext_fill));
            submetrics.push(ThroughputMetric::new("ext_copy_blit", "MPix/s", ext_copy));
            submetrics.push(ThroughputMetric::new(
                "ext_blend_alpha",
                "MPix/s",
                ext_blend,
            ));
            submetrics.push(ThroughputMetric::new("ext_blend_cov4", "MPix/s", ext_cov4));
        }

        if let Some(accel) = accelerator {
            // Verify bit-exactness on fill/copy (0 LSB) and distinct-pattern blend
            // (covering both s < d and s > d on every channel across multiple alphas).
            let dst_pattern: Vec<u16> = (0..256)
                .map(|i| {
                    pack_rgb565_be(
                        ((31 - (i & 31)) ^ ((i >> 4) & 7)) as u32,
                        (((i * 5) + 17) & 63) as u32,
                        ((i * 3 + 9) & 31) as u32,
                    )
                })
                .collect();
            let mut ref_buf = dst_pattern.clone();
            let mut simd_buf = dst_pattern.clone();
            scalar_fill_solid(&mut ref_buf, fg);
            accel.fill_solid_rgb565(&mut simd_buf, fg);
            assert_eq!(
                max_channel_lsb_diff(&ref_buf, &simd_buf),
                0,
                "SIMD fill mismatch"
            );

            ref_buf.copy_from_slice(&dst_pattern);
            simd_buf.copy_from_slice(&dst_pattern);
            scalar_copy_blit(&mut ref_buf, &sram_src[..256]);
            accel.copy_blit_rgb565(&mut simd_buf, &sram_src[..256]);
            assert_eq!(
                max_channel_lsb_diff(&ref_buf, &simd_buf),
                0,
                "SIMD copy mismatch"
            );

            // Distinct dst != src verification across multiple alphas:
            // <= 1 LSB vs exact 565 scalar AND 0 LSB vs 5-bit SWAR CRISP contract.
            for test_alpha in [1u8, 64, 128, 160, 254] {
                ref_buf.copy_from_slice(&dst_pattern);
                simd_buf.copy_from_slice(&dst_pattern);
                scalar_blend_const_alpha(&mut ref_buf, &sram_src[..256], test_alpha);
                accel.blend_const_alpha_rgb565(&mut simd_buf, &sram_src[..256], test_alpha);
                assert!(
                    max_channel_lsb_diff(&ref_buf, &simd_buf) <= 1,
                    "SIMD blend_const_alpha exceeded 1 LSB tolerance at alpha={test_alpha}"
                );

                // Validate blend_solid_rgb565 (must be 0 LSB vs 5-bit SWAR when handled,
                // or leave dst untouched when returning false).
                let mut swar_solid = dst_pattern.clone();
                for px in &mut swar_solid {
                    *px = swar5_blend_u16_be(*px, fg, test_alpha);
                }
                simd_buf.copy_from_slice(&dst_pattern);
                if accel.blend_solid_rgb565(&mut simd_buf, fg, test_alpha) {
                    assert_eq!(
                        max_channel_lsb_diff(&swar_solid, &simd_buf),
                        0,
                        "SIMD blend_solid_rgb565 diverged from 5-bit SWAR at alpha={test_alpha}"
                    );
                } else {
                    assert_eq!(
                        simd_buf, dst_pattern,
                        "blend_solid_rgb565 modified dst despite returning false"
                    );
                }
            }

            // Validate 4-bit coverage blend against 5-bit SWAR COV4_A5 + exact scalar <= 1 LSB.
            ref_buf.copy_from_slice(&dst_pattern);
            simd_buf.copy_from_slice(&dst_pattern);
            let mut swar_cov4_buf = dst_pattern.clone();
            scalar_blend_coverage_4bit(&mut ref_buf, &sram_cov[..128], fg);
            swar5_blend_cov4(&mut swar_cov4_buf, &sram_cov[..128], fg);
            accel.blend_coverage_4bit_rgb565(&mut simd_buf, &sram_cov[..128], fg);
            assert!(
                max_channel_lsb_diff(&ref_buf, &simd_buf) <= 1,
                "SIMD blend_coverage_4bit exceeded 1 LSB tolerance"
            );
            assert_eq!(
                max_channel_lsb_diff(&swar_cov4_buf, &simd_buf),
                0,
                "SIMD blend_coverage_4bit diverged from 5-bit SWAR COV4_A5"
            );

            let simd_sram_fill = measure_mpix_s(CACHE_IN_PIXELS, rounds_small, || {
                accel.fill_solid_rgb565(&mut sram_dst, fg);
                black_box(&sram_dst);
            });
            let simd_sram_blend = measure_mpix_s(CACHE_IN_PIXELS, rounds_small, || {
                accel.blend_const_alpha_rgb565(&mut sram_dst, &sram_src, 160);
                black_box(&sram_dst);
            });
            let simd_sram_blend_solid = measure_mpix_s(CACHE_IN_PIXELS, rounds_small, || {
                let _ = accel.blend_solid_rgb565(&mut sram_dst, fg, 160);
                black_box(&sram_dst);
            });
            submetrics.push(ThroughputMetric::new(
                "simd_sram_fill",
                "MPix/s",
                simd_sram_fill,
            ));
            submetrics.push(ThroughputMetric::new(
                "simd_sram_blend",
                "MPix/s",
                simd_sram_blend,
            ));
            submetrics.push(ThroughputMetric::new(
                "simd_sram_blend_solid",
                "MPix/s",
                simd_sram_blend_solid,
            ));
            if n > 0 {
                let simd_ext_fill = measure_mpix_s(n, rounds_large, || {
                    accel.fill_solid_rgb565(&mut ext_dst[..n], fg);
                    black_box(&ext_dst[..n]);
                });
                let simd_ext_blend = measure_mpix_s(n, rounds_large, || {
                    accel.blend_const_alpha_rgb565(&mut ext_dst[..n], &ext_src[..n], 160);
                    black_box(&ext_dst[..n]);
                });
                let simd_ext_blend_solid = measure_mpix_s(n, rounds_large, || {
                    let _ = accel.blend_solid_rgb565(&mut ext_dst[..n], fg, 160);
                    black_box(&ext_dst[..n]);
                });
                submetrics.push(ThroughputMetric::new(
                    "simd_ext_fill",
                    "MPix/s",
                    simd_ext_fill,
                ));
                submetrics.push(ThroughputMetric::new(
                    "simd_ext_blend",
                    "MPix/s",
                    simd_ext_blend,
                ));
                submetrics.push(ThroughputMetric::new(
                    "simd_ext_blend_solid",
                    "MPix/s",
                    simd_ext_blend_solid,
                ));
            }
        }
    }

    let total_ns = clock_now_ns().saturating_sub(t0_all) as f64;
    let timing = TimingSummary::from_chronological_ns(&[total_ns], 0);

    BenchReport {
        id: spec.id,
        category: spec.category,
        profile,
        timing,
        phases: PhaseBreakdown::default(),
        dirty: DirtySummary::default(),
        throughput: ThroughputMetric::new("sram_fill_solid", "MPix/s", sram_fill),
        submetrics,
        fb_hash: 0,
        memory: None,
    }
}
