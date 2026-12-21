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
