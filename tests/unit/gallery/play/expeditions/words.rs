use super::*;
use alloc::string::ToString;

#[test]
fn shared_labels_read_english_outside_a_world() {
    let tile = LevelTile {
        level: 6,
        stars: 2,
        current: false,
        locked: false,
    };
    assert_eq!(tile.to_string(), "07\n★★☆");
    let locked = LevelTile {
        locked: true,
        ..tile
    };
    assert_eq!(locked.to_string(), "07\nLOCKED");
    let steps = StepLine {
        steps: 3,
        par: 12,
        hints: 1,
    };
    assert_eq!(steps.to_string(), "STEP 03 · PAR 12 · HINT 1");
    let number = LevelNumber {
        level: 6,
        unit: tr!(en: "STATION", zh: "站"),
    };
    assert_eq!(number.to_string(), "STATION 7");
    let cleared = tr!(en: "DONE", zh: "完成");
    assert_eq!(
        result_title(ExpeditionModal::Result, 5, cleared).en,
        "CHAPTER CLEAR"
    );
    assert_eq!(result_title(ExpeditionModal::Result, 4, cleared), cleared);
    assert_eq!(
        result_next(ExpeditionModal::Final, tr!(en: "Next →", zh: "下一站 →")).zh,
        "查看档案 →"
    );
}

#[test]
fn archive_sums_real_stars_and_keeps_each_chapters_score_on_its_own_line() {
    use crate::gallery::play::expeditions::LevelRecord;
    let mut records = [LevelRecord::default(); EXPEDITION_LEVELS];
    records[2].submit(3, 2);
    records[5].submit(2, 3);
    records[8].submit(5, 1);
    let progress = ExpeditionProgress::of(&records);
    let line = ChapterLine {
        progress,
        chapter: 0,
        name: tr!(en:"FIRST",zh:"初次联动"),
    };
    assert_eq!(line.to_string(), "01  FIRST\n2/6   ·   ★ 5/18");
    let summary = ArchiveScore(progress).to_string();
    assert!(summary.contains("3 / 36"));
    assert!(summary.contains("6 / 108"));
}
