use super::{Count, EchoMessage, MessageLabel, ResultStats};
use alloc::format;

#[test]
fn counts_use_the_singular_for_one() {
    let count = |value| format!("{}", Count(value, "STEP", "STEPS", "步"));
    assert_eq!(count(1), "1 STEP");
    assert_eq!(count(2), "2 STEPS");
    let stats = format!(
        "{}",
        ResultStats {
            complete: false,
            steps: 1,
            loops: 2
        }
    );
    assert_eq!(stats, "1 STEP · 2 ECHOES");
    let missing = |count| format!("{}", MessageLabel(EchoMessage::Missing(count)));
    assert_eq!(missing(1), "Exit locked · 1 memory left");
    assert_eq!(missing(3), "Exit locked · 3 memories left");
}
