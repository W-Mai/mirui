use super::super::syntax::LexState;
use super::super::wrap_layout::cache::{line_cache_slot_cap, warm_reserve_additional};
use super::{
    LEX_CHECKPOINT_STRIDE, clamp_lex_after_resize, invalidate_lex_for_edit, lex_checkpoint_count,
};

#[kani::proof]
fn proof_lex_checkpoint_indexing_and_block_bounds() {
    let line_count: usize = kani::any();
    kani::assume(line_count <= 1_000_000);
    let line_index: usize = kani::any();
    kani::assume(line_index <= line_count.saturating_add(16));

    let effective_lines = line_count.max(1);
    let need = lex_checkpoint_count(line_count);
    assert!(need >= 1);

    let target = line_index.min(effective_lines - 1);
    let target_cp = target / LEX_CHECKPOINT_STRIDE;
    assert!(target_cp < need);

    let block_start = target_cp * LEX_CHECKPOINT_STRIDE;
    assert!(block_start <= target);
    assert!(target - block_start < LEX_CHECKPOINT_STRIDE);

    let next_line = target + 1;
    if next_line < effective_lines && next_line % LEX_CHECKPOINT_STRIDE == 0 {
        let next_cp = next_line / LEX_CHECKPOINT_STRIDE;
        assert_eq!(next_cp, target_cp + 1);
        assert!(next_cp < need);
    }
}

#[kani::proof]
fn proof_lex_checkpoint_invalidation_and_resize_invariants() {
    let old_lines: usize = kani::any();
    let new_lines: usize = kani::any();
    kani::assume(old_lines >= 1 && old_lines <= 100_000);
    kani::assume(new_lines <= 100_000);

    let old_need = lex_checkpoint_count(old_lines);
    let mut valid_cp: usize = kani::any();
    kani::assume(valid_cp < old_need);

    let cursor_line: usize = kani::any();
    kani::assume(cursor_line < old_lines);
    kani::assume(cursor_line / LEX_CHECKPOINT_STRIDE <= valid_cp);
    let mut cursor = (cursor_line, LexState(kani::any()));

    let edit_start_line: usize = kani::any();
    kani::assume(edit_start_line < old_lines);

    invalidate_lex_for_edit(&mut valid_cp, &mut cursor, edit_start_line);
    assert!(valid_cp <= edit_start_line / LEX_CHECKPOINT_STRIDE);
    assert!(cursor.0 <= edit_start_line);
    assert!(cursor.0 / LEX_CHECKPOINT_STRIDE <= valid_cp);

    clamp_lex_after_resize(&mut valid_cp, &mut cursor, new_lines);
    let effective_new = new_lines.max(1);
    let new_need = lex_checkpoint_count(effective_new);
    assert!(valid_cp < new_need);
    assert!(cursor.0 < effective_new);
    assert!(cursor.0 / LEX_CHECKPOINT_STRIDE <= valid_cp);
}

#[kani::proof]
fn proof_line_cache_slot_cap_and_warm_reserve_bounds() {
    let desired: usize = kani::any();
    let cap = line_cache_slot_cap(desired);
    #[cfg(feature = "std")]
    assert!((8..=256).contains(&cap));
    #[cfg(not(feature = "std"))]
    assert!((4..=32).contains(&cap));

    let len: usize = kani::any();
    let cur_cap: usize = kani::any();
    let target: usize = kani::any();
    kani::assume(len <= cur_cap && cur_cap <= 512 && target <= 512);

    let add = warm_reserve_additional(len, cur_cap, target);
    if cur_cap < target {
        assert!(len + add >= target);
    } else {
        assert_eq!(add, 0);
    }
}
