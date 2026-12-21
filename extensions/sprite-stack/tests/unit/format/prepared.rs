use super::*;

#[test]
fn spatial_index_matches_unsorted_samples_and_empty_layers() {
    let samples = [
        StackSample {
            x: 11,
            y: 7,
            color: 0,
        },
        StackSample {
            x: 2,
            y: 4,
            color: 0,
        },
        StackSample {
            x: 9,
            y: 1,
            color: 0,
        },
        StackSample {
            x: 5,
            y: 6,
            color: 0,
        },
    ];
    let level = SparseLevel::new(1, &[0, 0, 1, 4], &samples).unwrap();
    let index = level.indexed::<3>();
    for layer in 0..4 {
        assert_eq!(index.level().layer_bounds(layer), level.layer_bounds(layer));
    }
    assert_eq!(level.layer_bounds(1).unwrap()[0], [[255, 0]; 2]);
    assert_eq!(
        level.layer_bounds(2).unwrap(),
        [[[2, 2], [4, 4]], [[5, 9], [1, 6]]]
    );
    assert_eq!(level.layer_bounds(3), None);
}

#[test]
fn sparse_levels_validate_bounds_before_rendering() {
    let sample = [StackSample {
        x: 1,
        y: 0,
        color: 0,
    }];
    let palette = [[0, 0, 0, 255]];
    assert!(SparseLevel::new(1, &[0, 2, 1], &sample).is_none());
    let base = SparseLevel::new(1, &[0, 0, 1], &sample).unwrap();
    assert_eq!(base.layer(0), Some([].as_slice()));
    assert_eq!(base.layer(usize::MAX), None);
    let coarse = SparseLevel::new(2, &[0, 0, 1], &sample).unwrap();
    assert!(PreparedSpriteStack::new([2, 1, 2], [0; 3], 256, &palette, &[base]).is_some());
    assert!(PreparedSpriteStack::new([2, 1, 2], [0; 3], 256, &palette, &[base, coarse]).is_none());
    assert!(PreparedSpriteStack::new([1, 1, 2], [0; 3], 256, &palette, &[base]).is_none());
    assert!(PreparedSpriteStack::new([2, 1, 2], [0; 3], 256, &[[0; 4]], &[base]).is_none());
}

#[test]
fn ortho_shell_culls_only_complete_3x3x3_enclosed_voxels_across_word_boundaries() {
    // 70x5x5 solid block spanning the 64-bit word boundary (x = 63, 64), with a
    // diagonal pinhole carved at (65, 1, 1) to ensure diagonal neighbors block culling.
    let (w, h, layers) = (70usize, 5usize, 5usize);
    let mut offsets = alloc::vec![0usize];
    let mut samples = alloc::vec::Vec::new();
    let mut solid = alloc::vec![false; w * h * layers];
    for z in 0..layers {
        for y in 0..h {
            for x in 0..w {
                if (x, y, z) == (65, 1, 1) {
                    continue;
                }
                solid[x + w * (y + h * z)] = true;
                samples.push(StackSample {
                    x: x as u8,
                    y: y as u8,
                    color: ((x + y + z) & 1) as u8,
                });
            }
        }
        offsets.push(samples.len());
    }
    let palette = [[10, 20, 30, 255], [200, 210, 220, 255]];
    let base = SparseLevel::new(1, &offsets, &samples).unwrap();
    let levels = [base];
    let stack = PreparedSpriteStack::new(
        [w as u16, h as u16, layers as u16],
        [0; 3],
        256,
        &palette,
        &levels,
    )
    .unwrap();

    let shell = OrthoShell::from_prepared(&stack, 64 * 1024).unwrap();
    let shelled = shell.level();
    let mut skipped = 0usize;
    for z in 0..layers {
        let mut retained = shelled.layer(z).unwrap().iter();
        for s in base.layer(z).unwrap() {
            let (x, y) = (usize::from(s.x), usize::from(s.y));
            let enclosed = x > 0
                && x + 1 < w
                && y > 0
                && y + 1 < h
                && z > 0
                && z + 1 < layers
                && (z - 1..=z + 1).all(|k| {
                    (y - 1..=y + 1).all(|j| (x - 1..=x + 1).all(|i| solid[i + w * (j + h * k)]))
                });
            if enclosed {
                skipped += 1;
            } else {
                assert_eq!(retained.next(), Some(s));
            }
        }
        assert!(retained.next().is_none());
        // Precomputed spatial bounds match on-demand measurement.
        assert_eq!(shelled.layer_bounds(z), Some(shelled.measure_bounds(z).0));
    }
    assert!(skipped > 0);
    assert_eq!(shell.sample_count(), samples.len() - skipped);
    assert!(shell.storage_bytes() > 0 && shell.storage_bytes() <= 64 * 1024);
}

#[test]
fn ortho_shell_rejects_non_unit_spacing_and_enforces_budget() {
    let sample = [StackSample {
        x: 0,
        y: 0,
        color: 0,
    }];
    let palette = [[255; 4]];
    let base = SparseLevel::new(1, &[0, 1], &sample).unwrap();
    let levels = [base];
    let spaced = PreparedSpriteStack::new([4, 4, 1], [0; 3], 512, &palette, &levels).unwrap();
    assert_eq!(
        OrthoShell::from_prepared(&spaced, 4096).unwrap_err(),
        GeneratedError::Invalid
    );
    let unit = PreparedSpriteStack::new([4, 4, 1], [0; 3], 256, &palette, &levels).unwrap();
    assert_eq!(
        OrthoShell::from_prepared(&unit, 8).unwrap_err(),
        GeneratedError::Budget
    );
}

#[test]
fn ortho_shell_peak_memory_strictly_obeys_budget_and_drops_scratch_before_bounds() {
    // 8x8x4 solid block:
    //   row_words = 1, row_stride = 10, layer_stride = 10, total_words = 60 -> rows = 480 B.
    //   retained surface samples = 8*8*4 - 6*6*2 = 256 - 72 = 184 samples -> samples = 552 B.
    //   offsets = (4 + 1) * size_of::<usize>(), bounds = 4 * size_of::<LayerBounds>().
    //   fill_peak = rows + offsets + samples.
    //   final_bytes = offsets + samples + bounds.
    //   strict_peak = fill_peak.max(final_bytes) < rows + final_bytes!
    let (w, h, layers) = (8usize, 8usize, 4usize);
    let mut offsets = alloc::vec![0usize];
    let mut samples = alloc::vec::Vec::new();
    for _z in 0..layers {
        for y in 0..h {
            for x in 0..w {
                samples.push(StackSample {
                    x: x as u8,
                    y: y as u8,
                    color: 0,
                });
            }
        }
        offsets.push(samples.len());
    }
    let palette = [[255; 4]];
    let base = SparseLevel::new(1, &offsets, &samples).unwrap();
    let levels = [base];
    let stack = PreparedSpriteStack::new(
        [w as u16, h as u16, layers as u16],
        [0; 3],
        256,
        &palette,
        &levels,
    )
    .unwrap();

    let rows_bytes = (layers + 2) * (h + 2) * w.div_ceil(64) * size_of::<u64>();
    let retained = w * h * layers - (w - 2) * (h - 2) * (layers - 2);
    let offsets_bytes = (layers + 1) * size_of::<usize>();
    let samples_bytes = retained * size_of::<StackSample>();
    let bounds_bytes = layers * size_of::<LayerBounds>();
    let fill_peak = rows_bytes + offsets_bytes + samples_bytes;
    let final_bytes = offsets_bytes + samples_bytes + bounds_bytes;
    let exact_peak = fill_peak.max(final_bytes);
    // Sanity check that final_bytes and rows_bytes alone are individually smaller than exact_peak,
    // and that dropping `rows` before `bounds` keeps exact_peak < rows_bytes + final_bytes.
    assert!(rows_bytes < exact_peak && final_bytes < exact_peak);
    assert!(exact_peak < rows_bytes + final_bytes);

    // Budget below exact peak (even though >= rows_bytes and >= final_bytes) MUST fail!
    assert_eq!(
        OrthoShell::from_prepared(&stack, exact_peak - 1).unwrap_err(),
        GeneratedError::Budget
    );

    // Exact peak budget succeeds while staying below `rows_bytes + final_bytes`, proving
    // `rows` and `bounds` do not overlap in the budget check and retained storage matches `final_bytes`.
    let shell = OrthoShell::from_prepared(&stack, exact_peak).unwrap();
    let level: OrthoShellLevel<'_> = shell.level();
    assert_eq!(level.step(), 1);
    assert_eq!(level.layer_count(), layers);
    assert_eq!(shell.sample_count(), retained);
    assert_eq!(shell.storage_bytes(), final_bytes);
    assert!(shell.storage_bytes() <= exact_peak);
}
