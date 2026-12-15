use mirui::info;
use mirui::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Run,
    Activity,
    Session(i32),
    Tune,
}

// A simulated run. Only the timer advances the clock and distance.
#[model(export)]
pub struct Pace {
    #[observe]
    pub page: Page,
    #[observe]
    pub seconds: i32,
    #[observe]
    pub moving: bool,
    #[observe]
    pub goal: i32,
    #[observe]
    pub easy: bool,
    #[observe]
    pub meters: i32,
    #[observe]
    pub back: bool,
}

#[model]
impl Pace {
    pub fn new() -> Self {
        let elapsed = 18 * 60 + 42;
        Self {
            page: Page::Run,
            seconds: elapsed,
            moving: false,
            goal: 25,
            easy: false,
            meters: elapsed * 3,
            back: false,
        }
    }

    pub fn show(&mut self, page: Page) {
        self.back = match self.page {
            Page::Session(_) => true,
            _ => page == Page::Run,
        };
        self.page = page;
    }

    pub fn toggle(&mut self) {
        if self.seconds >= self.goal * 60 {
            self.seconds = 0;
            self.meters = 0;
        }
        self.moving = !self.moving;
        info!(target: "pace", "running {} at {}", self.moving, self.seconds);
    }

    pub fn tick(&mut self) {
        if self.moving {
            self.seconds += 1;
            self.meters += if self.easy { 2 } else { 3 };
            if self.seconds >= self.goal * 60 {
                self.moving = false;
            }
        }
    }

    pub fn set_goal(&mut self, goal: i32) {
        self.goal = goal.clamp(20, 60);
        info!(target: "pace", "goal {} min", self.goal);
        if self.seconds >= self.goal * 60 {
            self.moving = false;
        }
    }

    pub fn recovery(&mut self, easy: bool) {
        self.easy = easy;
    }

    pub fn use_goal(&mut self, index: i32) {
        self.set_goal(minutes(index));
        self.show(Page::Run);
    }
}

// Deterministic sample sessions, indexed from newest to oldest.
pub(crate) fn minutes(i: i32) -> i32 {
    21 + (i * 13 + 7) % 32
}

pub(crate) fn km(i: i32) -> i32 {
    minutes(i) * 100 / (5 + i % 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pausing_freezes_both_clock_and_distance() {
        let mut run = Pace::new();
        let start = (run.seconds, run.meters);
        run.toggle();
        run.tick();
        run.toggle();
        run.tick();
        assert_eq!((run.seconds, run.meters), (start.0 + 1, start.1 + 3));
    }

    #[test]
    fn finishing_then_starting_a_new_run_clears_distance() {
        let mut run = Pace::new();
        run.seconds = run.goal * 60 - 1;
        run.toggle();
        run.tick();
        assert!(!run.moving);
        run.toggle();
        assert!(run.moving);
        assert_eq!((run.seconds, run.meters), (0, 0));
    }
}
