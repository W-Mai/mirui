// `Motion` is a plain described value: built from a `Tween`, a `Spring` or a
// `Transition`, stepped in place, retargeted, and its private spring state
// carried along. Native: 10 + 200 + 3000 = 3210.
// expect: 3210
use mirui::anim::{Motion, Spring, Transition, Tween, ease, SMOOTH};
use mirui::types::Fixed;

fn probe() -> i32 {
    let mut tween: Motion = Tween::ease_to(Fixed::ZERO, Fixed::from_int(10), 100).into();
    for _ in 0..10 {
        tween.tick(16);
    }
    let a = if tween.is_done() { tween.value().to_int() } else { -1 };

    let mut spring = Motion::from(Spring::new(Fixed::ZERO, Fixed::from_int(200), 300, Fixed::ZERO));
    let mut frames = 0;
    while !spring.is_done() && frames < 1000 {
        spring.tick(16);
        frames += 1;
    }
    let b = spring.value().to_int();

    let mut moved = SMOOTH.motion(Fixed::ZERO, Fixed::from_int(100));
    moved.tick(16);
    SMOOTH.retarget(&mut moved, Fixed::from_int(3000));
    let linear = Transition::tween(50, &ease::LINEAR);
    let mut steps = 0;
    while !moved.is_done() && steps < 1000 {
        moved.tick(16);
        steps += 1;
    }
    let c = moved.value().to_int();
    let _ = linear;
    a + b + c
}
