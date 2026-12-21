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
