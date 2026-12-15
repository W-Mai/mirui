use mirui::anim::ease;
use mirui::ecs::DeltaTimeMs;
use mirui::info;
use mirui::input::event::scroll::ScrollConfig;
use mirui::prelude::*;
use mirui::types::Transform;
use mirui::ui::ComputedRect;
use mirui::ui::widgets::page_view::{CreatePage, PageView};
use mirui::ui::widgets::{Canvas, Icon, Slider, Switch, Text};
use mirui::ui::widgets::{PageDirection, PageTransition, TransformOrigin, WidgetTransform};

const NIGHT: Color = Color::rgb(12, 16, 22);
const CARD: Color = Color::rgb(27, 33, 43);
const TRACK: Color = Color::rgb(48, 56, 66);
const WHITE: Color = Color::rgb(247, 249, 251);
const FOG: Color = Color::rgb(159, 172, 189);
const CITRON: Color = Color::rgb(211, 253, 79);
const SKY: Color = Color::rgb(93, 213, 255);
const CORAL: Color = Color::rgb(255, 117, 98);

const RUN: i32 = 0;
const LOG: i32 = 1;
const TUNE: i32 = 2;
const DETAIL: i32 = 3;

// A simulated run. Only the timer advances the clock and distance.
#[model(export)]
pub struct Pace {
    #[observe]
    pub page: i32,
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
            page: RUN,
            seconds: elapsed,
            moving: false,
            goal: 25,
            easy: false,
            meters: elapsed * 3,
            back: false,
        }
    }

    pub fn show(&mut self, page: i32) {
        self.back = page == RUN || (page == LOG && self.page >= DETAIL);
        self.page = page;
        info!(target: "pace", "page {}", page);
    }

    pub fn inspect(&mut self, row: i32) {
        self.show(DETAIL + row);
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

    pub fn use_goal(&mut self) {
        self.set_goal(minutes(self.page - DETAIL));
        self.show(RUN);
    }
}

// Deterministic sample sessions, indexed from newest to oldest.
fn minutes(i: i32) -> i32 {
    21 + (i * 13 + 7) % 32
}
fn km(i: i32) -> i32 {
    minutes(i) * 100 / (5 + i % 3)
}
fn pulse(offset: i32, easy: bool) -> i32 {
    let base = if easy { 107 } else { 136 };
    base + (offset * 7 % 19) / 2
}

#[component]
struct Dial {
    elapsed: i32,
    ticks: i32,
    head: i32,
    easy: bool,
}

#[component]
struct Rhythm {
    phase: i32,
    painted: i32,
}

#[component]
struct Heart;

#[component]
struct Profile {
    index: i32,
    elapsed: i32,
    width: Fixed,
}

#[timer(every = 1000, export)]
fn second(p: model!(Pace)) {
    p.tick();
}

#[system(order = Animation, export)]
fn sweep(p: model!(Pace), dt: res!(DeltaTimeMs), rows: query!(mut Canvas, ComputedRect, mut Dial)) {
    for (c, rect, dial) in rows {
        if p.page() != RUN || rect.0.w == Fixed::ZERO {
            continue;
        }
        dial.elapsed = (dial.elapsed + dt.0 as i32).min(580);
        let left = Fixed::from_ratio(580 - dial.elapsed, 580);
        let done = (p.seconds() * 36 / (p.goal() * 60)).min(36);
        // The finish marker always shows actual progress, even in a still preview.
        let head = ((Fixed::ONE - left * left) * done).to_int();
        if dial.ticks == done && dial.head == head && dial.easy == p.easy() {
            continue;
        }
        dial.ticks = done;
        dial.head = head;
        dial.easy = p.easy();
        let cx = rect.0.w / 2;
        let cy = rect.0.h / 2;
        c.clear();
        let accent = if p.easy() { SKY } else { CITRON };
        for i in 0..36 {
            let angle: Fixed = (130 + i * 8).into();
            let x = Fixed::cos_deg(angle);
            let y = Fixed::sin_deg(angle);
            let r = if i % 3 == 0 { 91 } else { 96 };
            let ink = if i < done { accent } else { TRACK };
            c.line(cx + x * r, cy + y * r, cx + x * 104, cy + y * 104, 4, ink);
        }
        if head > 0 && head < done {
            let angle: Fixed = (130 + head * 8).into();
            let x = Fixed::cos_deg(angle);
            let y = Fixed::sin_deg(angle);
            c.line(
                cx + x * 85,
                cy + y * 85,
                cx + x * 104,
                cy + y * 104,
                4,
                WHITE,
            );
        }
        let angle: Fixed = (130 + done * 8).into();
        c.fill_circle(
            cx + Fixed::cos_deg(angle) * 100,
            cy + Fixed::sin_deg(angle) * 100,
            5,
            WHITE,
        );
    }
}

#[system(order = Animation, export)]
fn heartbeat(
    p: model!(Pace),
    dt: res!(DeltaTimeMs),
    traces: query!(mut Canvas, mut Rhythm),
    hearts: query!(mut WidgetTransform; with Heart;),
) {
    for (c, rhythm) in traces {
        if p.page() != RUN {
            continue;
        }
        // Integrate beats so a BPM change doesn't jump the trace.
        let moving = p.moving();
        if moving {
            let bpm = pulse(p.seconds(), p.easy());
            rhythm.phase = (rhythm.phase + (dt.0 as i32) * bpm) % 120000;
        }
        let phase = rhythm.phase / 4000;
        let stamp = if moving { phase } else { -1 };
        if rhythm.painted == stamp {
            continue;
        }
        rhythm.painted = stamp;
        let beat = Fixed::cos_deg(Fixed::from_int(phase * 24));
        let scale = if moving {
            Fixed::ONE + (beat + Fixed::ONE) / 8
        } else {
            Fixed::ONE
        };
        for heart in hearts {
            heart.0 = Transform::scale(scale, scale);
        }
        c.clear();
        let y = Fixed::from_int(23);
        for i in 0..21 {
            let x = Fixed::from_int(i * 5 + 5);
            let wave = Fixed::sin_deg(Fixed::from_int(i * 19 - phase * 12));
            let ripple = Fixed::cos_deg(Fixed::from_int(i * 43 + phase * 24 + 145));
            let h = Fixed::from_int(8) + wave * 4 + ripple * 2;
            let ink = if h > Fixed::from_int(12) { WHITE } else { SKY };
            c.line(x, y - h, x, y + h, 2, ink);
        }
    }
}

#[system(order = Animation, export)]
fn reveal(dt: res!(DeltaTimeMs), rows: query!(mut Canvas, ComputedRect, mut Profile)) {
    for (c, rect, chart) in rows {
        if rect.0.w == Fixed::ZERO {
            continue;
        }
        let before = chart.elapsed / 20;
        chart.elapsed = (chart.elapsed + dt.0 as i32).min(700);
        if chart.elapsed / 20 == before && rect.0.w == chart.width {
            continue;
        }
        chart.width = rect.0.w;
        c.clear();
        let step = rect.0.w / 30;
        let cy = rect.0.h / 2;
        for i in 0..30 {
            let a: Fixed = ((i * 18 + chart.index * 30) % 360).into();
            let b: Fixed = ((i * 53 + 100) % 360).into();
            let peak = cy + Fixed::sin_deg(a) * 19 + Fixed::cos_deg(b) * 12;
            let remaining = (410 + i * 10 - chart.elapsed).clamp(0, 300);
            let left = Fixed::from_ratio(remaining, 300);
            let h = peak * (Fixed::ONE - left * left);
            let ink = if peak > cy { CITRON } else { SKY };
            c.fill_rounded_rect(step * i, rect.0.h - h, step - Fixed::from_int(3), h, 2, ink);
        }
    }
}

#[install(export)]
fn setup(app: &mut Setup<'_>, p: model!(Pace)) {
    app.add_timer(second::timer(p.clone()));
    app.add_system(sweep::system(p.clone()));
    app.add_system(heartbeat::system(p));
    app.add_system(reveal::system());
}

#[compose]
fn run_control(p: model!(Pace), mini: bool) -> Entity {
    let held = Signal::new(false);
    let height = if mini { 30 } else { 48 };
    ui! {
        Row (id: if mini { "play" } else { "start" }, grow: 1, height: height) {
            Row (id: "action", width: Dimension::FULL, height: height,
                 align: AlignItems::Center, justify: JustifyContent::Center,
                 gap: if mini { 0 } else { 6 },
                 border_radius: $ if p.moving() { if mini { 9 } else { 14 } } else { height / 2 },
                 bg_color: $ if p.moving() { CORAL } else { CITRON },
                 origin: TransformOrigin::CENTRE,
                 scale: $ if held.get() { 0.88 } else { 1.0 },
                 animate: (scale = SNAPPY, border_radius = SNAPPY, bg_color = INTERACTIVE)) {
                Icon (path: $ if p.moving() { ICON_PAUSE } else { ICON_PLAY },
                      frame: if mini { 20 } else { 24 }, color: NIGHT)
                if !mini {
                    Text ("{}", font_size: 17, text_color: NIGHT,
                          ${ if p.moving() { "Pause" } else if p.seconds() >= p.goal() * 60 { "New run" } else { "Resume" } })
                }
            }
        }
        on Pressed { held.set(true); }
        on Released { held.set(false); }
        on PressCancelled { held.set(false); }
        on Tap { p.toggle(); }
    }
}

#[compose]
fn dashboard(p: model!(Pace)) -> Entity {
    ui! {
        Column (id: "run", width: Dimension::FULL, height: Dimension::FULL,
                justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
            Row (width: Dimension::FULL, height: 34, align: AlignItems::Center, gap: 8) {
                Icon (path!("M1 19 L10 4 H16 L7 19 Z M10 19 L19 4 H24 L15 19 Z"), frame: 23, color: CITRON)
                Text ("PACE", font_size: 17, text_color: WHITE)
                Spacer
                Row (id: "history", height: 34, padding: (10,0), gap: 4, align: AlignItems::Center,
                     border_radius: 17, bg_color: CARD) {
                    Text ("Activity", font_size: 13, text_color: WHITE)
                    Icon (ICON_CHEVRON_RIGHT, frame: 15, color: FOG)
                } on Tap { p.show(LOG); }
            }
            Stack (frame: 216) {
                Canvas (id: "dial", frame: 216) [Dial { elapsed: 0, ticks: -1, head: 0, easy: false }]
                Column (frame: 216, justify: JustifyContent::Center, align: AlignItems::Center) {
                    Text ("{}", font_size: 12, text_color: $ if p.easy() { SKY } else { CITRON },
                          ${ if p.easy() { "RECOVERY" } else { "OUTDOOR RUN" } })
                    Text ("{:02}:{:02}", id: "elapsed", font_size: 52, text_color: WHITE, capacity: 12,
                          ${ p.seconds() / 60 }, ${ p.seconds() % 60 })
                    Canvas (id: "trace", frame: (110, 42)) [Rhythm { phase: 0, painted: -2 }]
                    Text ("{} MIN GOAL", font_size: 10, text_color: FOG, ${ p.goal() })
                }
            }
            Row (width: Dimension::FULL, height: 44, align: AlignItems::Center, justify: JustifyContent::SpaceEvenly) {
                Column (width: 114, align: AlignItems::Center) {
                    Text ("{}.{:02}", font_size: 23, text_color: WHITE,
                          ${ p.meters() / 1000 }, ${ p.meters() / 10 % 100 })
                    Text ("DISTANCE · KM", font_size: 10, text_color: FOG)
                }
                View (width: 1, height: 29, bg_color: TRACK)
                Column (width: 114, align: AlignItems::Center) {
                    Row (align: AlignItems::Center, gap: 6) {
                        Icon (ICON_HEART, id: "heart", frame: 17, color: CORAL)
                            [Heart, WidgetTransform(Transform::IDENTITY), TransformOrigin::CENTRE]
                        Text ("{}", font_size: 23, text_color: WHITE, ${ pulse(p.seconds(), p.easy()) })
                    }
                    Text ("HEART · BPM", font_size: 10, text_color: FOG)
                }
            }
            Row (width: Dimension::FULL, height: 48, gap: 10) {
                run_control(p, false)
                Row (id: "settings", width: $ if p.moving() { 136 } else { 88 },
                     animate: (width = SNAPPY), height: 48, border_radius: 24, align: AlignItems::Center,
                     justify: JustifyContent::Center, bg_color: CARD, gap: 6) {
                    Icon (path!("M2 6 H6 V3 H10 V6 H22 V9 H10 V12 H6 V9 H2 Z M2 15 H14 V12 H18 V15 H22 V18 H18 V21 H14 V18 H2 Z"), frame: 16, color: WHITE)
                    Text ("Tune", font_size: 14, text_color: WHITE)
                } on Tap { p.show(TUNE); }
            }
        }
    }
}

#[compose]
fn heading(p: model!(Pace), title: &'static str, parent: i32) -> Entity {
    ui! {
        Row (width: Dimension::FULL, height: 40, gap: 10, align: AlignItems::Center) {
            Row (frame: 38, border_radius: 19, bg_color: CARD, justify: JustifyContent::Center, align: AlignItems::Center) {
                Icon (ICON_CHEVRON_LEFT, frame: 19, color: WHITE)
            } on Tap { p.show(parent); }
            Text (title, font_size: 21, text_color: WHITE)
            Spacer
            Icon (ICON_CIRCLE, frame: 7, color: $ if p.moving() { CITRON } else { FOG })
            Text ("{:02}:{:02}", font_size: 13, text_color: FOG, ${ p.seconds() / 60 }, ${ p.seconds() % 60 })
        }
    }
}

fn course(i: i32) -> &'static str {
    match i % 4 {
        0 => "Riverside",
        1 => "Hill repeats",
        2 => "West loop",
        _ => "Park trail",
    }
}

#[compose]
fn record(p: model!(Pace), i: i32) -> Entity {
    let tint = if i % 2 == 0 { CITRON } else { SKY };
    let distance = km(i);
    ui! {
        Row (width: Dimension::FULL, height: 64, shrink: 0, padding: (12,0), gap: 10,
             align: AlignItems::Center, border_radius: 17, bg_color: CARD) {
            Row (frame: 36, bg_color: TRACK, border_radius: 18, align: AlignItems::Center, justify: JustifyContent::Center) {
                Icon (path!("M1 19 L10 4 L15 12 L18 8 L24 19 H20 L18 15 L15 19 L10 10 L5 19 Z"), frame: 21, color: tint)
            }
            Column (gap: 3) {
                Text (course(i), font_size: 15, text_color: WHITE)
                Text ("DEC {}   /   {} min", font_size: 11, text_color: FOG, ${ 14 - i }, ${ minutes(i) })
            }
            Spacer
            Text ("{}.{:02} km", font_size: 14, text_color: tint, ${ distance / 100 }, ${ distance % 100 })
            Icon (ICON_CHEVRON_RIGHT, frame: 13, color: FOG)
        } on Tap { p.inspect(i); }
    }
}

#[compose]
fn activity(p: model!(Pace)) -> Entity {
    ui! {
        Column (width: Dimension::FULL, height: Dimension::FULL, gap: 14) {
            heading(p, "Activity", RUN)
            Scroll (id: "sessions", width: Dimension::FULL, grow: 1, gap: 8, bg_color: NIGHT)
                [ScrollConfig { elastic: true, ..Default::default() }] {
                walk 0..6 with i {
                    record(p, i)
                }
            }
        }
    }
}

#[compose]
fn detail(p: model!(Pace), index: i32) -> Entity {
    ui! {
        Column (width: Dimension::FULL, height: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
            heading(p, "Session", LOG)
            Column (gap: 4) {
                Text ("DEC {}     /     {}", font_size: 14, text_color: SKY,
                      ${ 14 - index }, ${ course(index) })
                Row (align: AlignItems::Center, gap: 9) {
                    Text ("{}.{:02}", font_size: 46, text_color: WHITE,
                          ${ km(index) / 100 }, ${ km(index) % 100 })
                    Text ("km", font_size: 18, text_color: FOG)
                }
            }
            Column (width: Dimension::FULL, padding: 14, gap: 8, border_radius: 20, bg_color: CARD) {
                Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
                    Text ("PACE", font_size: 12, text_color: FOG)
                    Text ("{}:00 /km", font_size: 15, text_color: WHITE, ${ 5 + index % 3 })
                }
                Canvas (id: "chart", width: Dimension::FULL, height: 74)
                    [Profile { index: index, elapsed: 0, width: Fixed::ZERO }]
            }
            Row (id: "use", height: 48, width: Dimension::FULL, bg_color: CITRON,
                 border_radius: 24, align: AlignItems::Center, justify: JustifyContent::Center, gap: 8) {
                Text ("Set {} min goal", font_size: 16, text_color: NIGHT, ${ minutes(index) })
                Icon (ICON_ARROW_RIGHT, frame: 17, color: NIGHT)
            } on Tap { p.use_goal(); }
        }
    }
}

#[compose]
fn settings(p: model!(Pace)) -> Entity {
    ui! {
        Column (width: Dimension::FULL, height: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
            heading(p, "Tune", RUN)
            Column (width: Dimension::FULL, padding: 16, gap: 10, bg_color: CARD, border_radius: 20) {
                Text ("TIME GOAL", font_size: 12, text_color: FOG)
                Row (width: Dimension::FULL, align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                    Row (id: "less", frame: 40, border_radius: 20, bg_color: TRACK, justify: JustifyContent::Center, align: AlignItems::Center) {
                        Icon (ICON_MINUS, frame: 18, color: WHITE)
                    } on Tap { p.set_goal(p.goal() - 5); }
                    Text ("{} min", text_color: WHITE, font_size: 29, ${ p.goal() })
                    Row (id: "more", frame: 40, border_radius: 20, bg_color: TRACK, justify: JustifyContent::Center, align: AlignItems::Center) {
                        Icon (ICON_PLUS, frame: 18, color: WHITE)
                    } on Tap { p.set_goal(p.goal() + 5); }
                }
                Slider (id: "duration", width: Dimension::FULL, height: 26,
                        min: 20, max: 60, value: ${ Fixed::from_int(p.goal()) },
                        track_color: TRACK, fill_color: CITRON, thumb_color: WHITE)
                    on ValueChanged { p.set_goal(event.new.to_int()); }
                Row (width: Dimension::FULL, justify: JustifyContent::SpaceBetween) {
                    Text ("20 MIN", font_size: 10, text_color: FOG)
                    Text ("60 MIN", font_size: 10, text_color: FOG)
                }
            }
            Row (width: Dimension::FULL, height: 78, padding: (16, 0), border_radius: 20,
                 bg_color: CARD, justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
                Column (gap: 4) {
                    Text ("Recovery pace", font_size: 16, text_color: WHITE)
                    Text ("{}", font_size: 12, text_color: SKY, ${ if p.easy() { "8:20 /km" } else { "5:33 /km" } })
                }
                Switch (id: "recovery", frame: (48, 28), on_color: SKY, off_color: TRACK, thumb_color: WHITE,
                        on: ${ p.easy() }) on Toggled { p.recovery(event.now); }
            }
            Row (id: "done", height: 48, width: Dimension::FULL, bg_color: CITRON, gap: 6,
                 align: AlignItems::Center, justify: JustifyContent::Center, border_radius: 24) {
                Icon (ICON_CHECK, frame: 18, color: NIGHT)
                Text ("Done", font_size: 17, text_color: NIGHT)
            } on Tap { p.show(RUN); }
        }
    }
}

fn slide(back: bool, duration_ms: u16) -> PageTransition {
    let direction = if back {
        PageDirection::Backward
    } else {
        PageDirection::Forward
    };
    PageTransition::slide(Transition::tween(duration_ms, &ease::IN_OUT_CUBIC))
        .with_direction(direction)
}

#[compose(export)]
pub fn watch(p: model!(Pace)) -> Entity {
    ui! {
        Column (id: "watch", width: Dimension::FULL, height: Dimension::FULL, padding: (4, 12),
                bg_color: NIGHT, border_radius: 30) {
            PageView (id: "pages", width: Dimension::FULL, height: Dimension::FULL,
                      page: $ p.page(),
                      transition: $ slide(p.back(), 300))
                on CreatePage(|ev: event!(CreatePage<i32>)| {
                    let route = *ev.route();
                    ui! {
                        Column (width: Dimension::FULL, height: Dimension::FULL, padding: (12, 4)) {
                            match route {
                                RUN => { dashboard(p) }
                                LOG => { activity(p) }
                                TUNE => { settings(p) }
                                selected => { detail(p, selected - DETAIL) }
                            }
                        }
                    }
                })
        }
    }
}

#[preview(name = "Pace", size = (348, 436), theme = "dark")]
pub fn preview(p: model!(Pace)) -> Entity {
    ui! { watch(p) }
}

// The 128 px display uses the same timer and model as the larger watch.
#[compose(export)]
pub fn face(p: model!(Pace)) -> Entity {
    ui! {
        Column (id: "pocket", width: Dimension::FULL, height: Dimension::FULL, padding: (6, 4),
                align: AlignItems::Center, justify: JustifyContent::SpaceBetween, bg_color: NIGHT) {
            Row (width: Dimension::FULL, height: 14, gap: 3, align: AlignItems::Center) {
                Icon (ICON_HEART, frame: 12, color: $ if p.moving() { CORAL } else { CITRON })
                Text ("PACE", font_size: 10, text_color: WHITE)
                Spacer
                Text ("{}m", font_size: 10, text_color: CITRON, ${ p.goal() })
            }
            PageView (id: "mini_pages", grow: 1, width: Dimension::FULL,
                      page: $ if p.page() == TUNE { TUNE } else { RUN },
                      transition: $ slide(p.back(), 210))
                on CreatePage(|ev: event!(CreatePage<i32>)| {
                    let route = *ev.route();
                    ui! {
                        Column (width: Dimension::FULL, height: Dimension::FULL, padding: (0, 2),
                                align: AlignItems::Center, justify: JustifyContent::SpaceBetween) {
                            match route {
                                TUNE => {
                                    Row (grow: 1, width: Dimension::FULL, justify: JustifyContent::Center,
                                         align: AlignItems::Center) {
                                        Text ("{} min", id: "minutes", font_size: 20, text_color: WHITE, ${ p.goal() })
                                    }
                                    Slider (id: "goal", width: Dimension::FULL, height: 14, min: 20, max: 60,
                                            value: ${ Fixed::from_int(p.goal()) }, thumb_color: WHITE, track_color: TRACK, fill_color: CITRON)
                                        on ValueChanged { p.set_goal(event.new.to_int()); }
                                    View (height: 10)
                                    Row (id: "save", width: Dimension::FULL, height: 27, gap: 4, border_radius: 13,
                                         justify: JustifyContent::Center, align: AlignItems::Center, bg_color: CITRON) {
                                        Icon (ICON_CHECK, color: NIGHT, frame: 14)
                                        Text ("Done", font_size: 12, text_color: NIGHT)
                                    } on Tap { p.show(RUN); }
                                }
                                _ => {
                                    Row (grow: 1, width: Dimension::FULL,
                                         justify: JustifyContent::Center, align: AlignItems::Center) {
                                        Text ("{:02}:{:02}", id: "elapsed", font_size: 27, capacity: 10, text_color: WHITE,
                                              ${ p.seconds() / 60 }, ${ p.seconds() % 60 })
                                    }
                                    Row (width: Dimension::FULL, height: 30, gap: 5) {
                                        run_control(p, true)
                                        Row (id: "tune", width: $ if p.moving() { Dimension::percent(54) } else { Dimension::percent(40) },
                                             animate: (width = SNAPPY), height: 30, border_radius: 15, align: AlignItems::Center,
                                             justify: JustifyContent::Center, bg_color: TRACK) {
                                            Text ("Goal", font_size: 12, text_color: WHITE)
                                        } on Tap { p.show(TUNE); }
                                    }
                                }
                            }
                        }
                    }
                })
        }
    }
}

#[preview(name = "Pace Mini", size = (128, 128), theme = "dark")]
pub fn mini(p: model!(Pace)) -> Entity {
    ui! { face(p) }
}
