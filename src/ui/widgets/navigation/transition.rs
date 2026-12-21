use super::mount;
use crate::anim::{
    Animatable, Motion, MotionComponent, MotionPolicy, Presence, TransformState, Transition,
};
use crate::ecs::{Entity, World};
use crate::types::Fixed;

/// Horizontal page movement, independent of the motion algorithm.
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageDirection {
    /// The destination enters from the right; the current page leaves to the left.
    Forward,
    /// The destination enters from the left; the current page leaves to the right.
    Backward,
}

/// Visual replacement of two page subtrees. The first page is shown immediately.
#[mirui::native]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum PageTransition {
    #[default]
    None,
    Slide {
        motion: Transition,
        direction: Option<PageDirection>,
    },
    Fade(Transition),
    Custom {
        enter: Presence,
        exit: Presence,
    },
}

#[mirui::native]
impl PageTransition {
    /// Slide horizontally using the configured transition.
    pub fn slide(transition: impl Into<Transition>) -> Self {
        Self::Slide {
            motion: transition.into(),
            direction: None,
        }
    }

    /// Override the container's horizontal slide direction.
    ///
    /// Without an override, NavigationStack derives direction from its path and PageView enters forward. An active page pair keeps its original direction, including when it reverses.
    pub const fn with_direction(mut self, direction: PageDirection) -> Self {
        if let Self::Slide {
            direction: value, ..
        } = &mut self
        {
            *value = Some(direction);
        }
        self
    }

    /// Animate each page using its own pose and motion.
    pub const fn custom(enter: Presence, exit: Presence) -> Self {
        Self::Custom { enter, exit }
    }

    /// Cross-fade complete page groups using the configured offscreen pixel budget.
    ///
    /// Unavailable output storage or backend support completes the switch without animation and logs a warning.
    pub fn fade(transition: impl Into<Transition>) -> Self {
        Self::Fade(transition.into())
    }
}

#[derive(Clone, Copy)]
pub(crate) struct PagePair {
    pub from: Entity,
    pub to: Entity,
    motion: Motion,
    transition: Transition,
    direction: Fixed,
    reversed: bool,
    fade: bool,
    custom: Option<CustomMotion>,
    complete: bool,
}
impl crate::ecs::Component for PagePair {}

impl MotionComponent for PagePair {
    fn motion(&self) -> &Motion {
        &self.motion
    }
    fn motion_mut(&mut self) -> &mut Motion {
        &mut self.motion
    }
}

#[derive(Clone, Copy)]
struct CustomMotion {
    enter: Presence,
    exit: Presence,
    enter_motion: Motion,
}

// A wider progress domain preserves the useful range of fixed-point springs.
const CUSTOM_PROGRESS: Fixed = Fixed::from_int(100);

fn pose_transition(pose: Presence) -> Transition {
    if pose.has_any() {
        pose.transition
    } else {
        Transition::immediate()
    }
}

impl PagePair {
    fn finished(self) -> bool {
        self.complete
            || (self.motion.is_done()
                && self
                    .custom
                    .is_none_or(|custom| custom.enter_motion.is_done()))
    }

    fn progress(self) -> Fixed {
        if self.complete {
            if self.reversed {
                Fixed::ZERO
            } else {
                Fixed::ONE
            }
        } else {
            self.motion.value()
        }
    }

    pub(crate) fn destination(self) -> Entity {
        if self.reversed { self.from } else { self.to }
    }
}

pub(crate) fn begin(
    world: &mut World,
    container: Entity,
    from: Entity,
    to: Entity,
    transition: PageTransition,
    forward: bool,
) -> bool {
    if from == to
        || world.resource::<MotionPolicy>() == Some(&MotionPolicy::Reduced)
        || !mount::attached(world, container, from)
        || !mount::attached(world, container, to)
        || world.get::<crate::ui::ComputedRect>(from).is_none()
    {
        return false;
    }
    let (config, forward, custom) = match transition {
        PageTransition::None => return false,
        PageTransition::Slide { motion, direction } => (
            motion,
            direction.map_or(forward, |direction| direction == PageDirection::Forward),
            None,
        ),
        PageTransition::Fade(config) => (config, forward, None),
        PageTransition::Custom { enter, exit } => {
            let enter_config = pose_transition(enter);
            (
                pose_transition(exit),
                forward,
                Some(CustomMotion {
                    enter,
                    exit,
                    enter_motion: enter_config.motion(Fixed::ZERO, CUSTOM_PROGRESS),
                }),
            )
        }
    };
    if config.is_immediate()
        && custom.is_none_or(|custom| pose_transition(custom.enter).is_immediate())
    {
        return false;
    }
    let motion = PagePair {
        from,
        to,
        motion: config.motion(
            Fixed::ZERO,
            if custom.is_some() {
                CUSTOM_PROGRESS
            } else {
                Fixed::ONE
            },
        ),
        transition: config,
        direction: if forward { Fixed::ONE } else { -Fixed::ONE },
        reversed: false,
        fade: matches!(transition, PageTransition::Fade(_)),
        custom,
        complete: false,
    };
    world.insert(container, motion);
    mount::present(world, from);
    mount::present(world, to);
    if world.is_alive(container) {
        prepare_fade(world, motion);
        if let Some(custom) = motion.custom {
            for (page, pose) in [(from, custom.exit), (to, custom.enter)] {
                if pose.has_transform() && world.is_alive(page) {
                    world.insert(page, crate::ui::widgets::TransformOrigin::CENTER);
                }
            }
        }
        apply(world, motion);
        world.invalidate(container);
    }
    true
}

fn prepare_fade(world: &mut World, motion: PagePair) {
    let [from, to] = offscreen_pages(motion);
    for (page, required, opacity) in [(from, to, 0), (to, from, 255)] {
        let Some(page) = page.filter(|&page| world.is_alive(page)) else {
            continue;
        };
        world.insert(page, crate::ui::OffscreenRender::new());
        world.insert(
            page,
            crate::ui::offscreen::CompositeFallback {
                required: required.unwrap_or(page),
                opacity,
            },
        );
    }
}

pub(crate) fn running(world: &World, container: Entity) -> Option<PagePair> {
    world.get::<PagePair>(container).copied()
}

pub(crate) fn redirect(world: &mut World, container: Entity, target: Option<Entity>) -> bool {
    let Some(motion) = world.get_mut::<PagePair>(container) else {
        return false;
    };
    let reversed = if target == Some(motion.from) {
        true
    } else if target == Some(motion.to) {
        false
    } else {
        return false;
    };
    if motion.reversed == reversed {
        return false;
    }
    motion.reversed = reversed;
    let mut target = if reversed { Fixed::ZERO } else { Fixed::ONE };
    if let Some(custom) = &mut motion.custom {
        target = if reversed {
            Fixed::ZERO
        } else {
            CUSTOM_PROGRESS
        };
        pose_transition(custom.enter).retarget(&mut custom.enter_motion, target);
    }
    motion.transition.retarget(&mut motion.motion, target);
    let motion = *motion;
    redirect_fade(world, motion);
    true
}

fn redirect_fade(world: &mut World, motion: PagePair) {
    for page in offscreen_pages(motion).into_iter().flatten() {
        if let Some(fallback) = world.get_mut::<crate::ui::offscreen::CompositeFallback>(page) {
            fallback.opacity = if page == motion.destination() { 255 } else { 0 };
        }
    }
}

pub(crate) fn finish(world: &mut World, container: Entity) -> Option<(Entity, Entity)> {
    let motion = running(world, container)?;
    if !motion.finished() {
        return None;
    }
    cancel(world, container);
    let winner = motion.destination();
    let loser = if winner == motion.to {
        motion.from
    } else {
        motion.to
    };
    Some((winner, loser))
}

pub(crate) fn cancel(world: &mut World, container: Entity) {
    if let Some(motion) = world.remove::<PagePair>(container) {
        mount::offset(world, motion.from, Fixed::ZERO);
        mount::offset(world, motion.to, Fixed::ZERO);
        if let Some(custom) = motion.custom {
            for (page, pose) in [(motion.from, custom.exit), (motion.to, custom.enter)] {
                if pose.has_transform() {
                    world.remove::<crate::ui::widgets::TransformOrigin>(page);
                }
            }
        }
        for page in offscreen_pages(motion).into_iter().flatten() {
            world.remove::<crate::ui::OffscreenRender>(page);
            world.remove::<crate::ui::NodeOpacity>(page);
            world.remove::<crate::ui::offscreen::CompositeFallback>(page);
        }
    }
}

fn apply(world: &mut World, motion: PagePair) {
    if let Some(custom) = motion.custom {
        let progress = |value: Motion| {
            if motion.complete {
                if motion.reversed {
                    Fixed::ZERO
                } else {
                    Fixed::ONE
                }
            } else {
                value.value() / CUSTOM_PROGRESS
            }
        };
        apply_pose(world, motion.from, custom.exit, progress(motion.motion));
        apply_pose(
            world,
            motion.to,
            custom.enter,
            Fixed::ONE - progress(custom.enter_motion),
        );
        return;
    }
    let progress = motion.progress();
    if motion.fade {
        let opacity = ((progress * 255).to_int()).clamp(0, 255) as u8;
        for (page, opacity) in [(motion.from, 255 - opacity), (motion.to, opacity)] {
            if !world.is_alive(page) {
                continue;
            }
            let current = world
                .get::<crate::ui::NodeOpacity>(page)
                .map_or(255, |o| o.0);
            if current == opacity {
                continue;
            }
            if opacity == 255 {
                world.remove::<crate::ui::NodeOpacity>(page);
            } else {
                world.insert(page, crate::ui::NodeOpacity(opacity));
            }
            world.invalidate_transform(page);
        }
        return;
    }
    mount::offset(world, motion.from, -progress * motion.direction);
    mount::offset(world, motion.to, (Fixed::ONE - progress) * motion.direction);
}

fn apply_pose(world: &mut World, page: Entity, pose: Presence, progress: Fixed) {
    if pose.has_transform() {
        let resting = TransformState::default();
        let target = pose.transform_pose(resting);
        let state = TransformState {
            tx: Fixed::lerp(resting.tx, target.tx, progress),
            ty: Fixed::lerp(resting.ty, target.ty, progress),
            sx: Fixed::lerp(resting.sx, target.sx, progress),
            sy: Fixed::lerp(resting.sy, target.sy, progress),
            rotate_deg: Fixed::lerp(resting.rotate_deg, target.rotate_deg, progress),
        };
        if let Some(mut widget) = world.widget_mut(page) {
            widget.set::<crate::ui::property::prop::Transform>(state.compose().0);
        }
    }
    if let Some(opacity) = pose.opacity_value()
        && world.is_alive(page)
    {
        let opacity = u8::lerp(255, opacity, progress);
        let current = world
            .get::<crate::ui::NodeOpacity>(page)
            .map_or(255, |o| o.0);
        if current != opacity {
            if opacity == 255 {
                world.remove::<crate::ui::NodeOpacity>(page);
            } else {
                world.insert(page, crate::ui::NodeOpacity(opacity));
            }
            world.invalidate_transform(page);
        }
    }
}

pub(crate) fn advance<T: crate::ecs::Component>(
    world: &mut World,
) -> Result<(), crate::ecs::CommandError> {
    let dt = world
        .resource::<crate::ecs::DeltaTimeMs>()
        .map_or(16, |dt| dt.0);
    world.for_each_stable::<T>(|world, container| {
        if crate::ui::branch::is_hidden_in_tree(world, container)
            || !crate::ui::retained::enabled(world, container)
        {
            return;
        }
        let Some(motion) =
            running(world, container).and_then(|motion| step(world, container, motion, dt))
        else {
            return;
        };
        *world.get_mut::<PagePair>(container).unwrap() = motion;
        apply(world, motion);
        world.invalidate_visual(container);
    });
    Ok(())
}

fn step(world: &World, container: Entity, mut motion: PagePair, dt: u16) -> Option<PagePair> {
    if !mount::attached(world, container, motion.to) {
        motion.reversed = true;
        motion.complete = true;
    } else if !mount::attached(world, container, motion.from) {
        motion.reversed = false;
        motion.complete = true;
    } else if world.resource::<MotionPolicy>() == Some(&MotionPolicy::Reduced) {
        motion.complete = true;
    } else if world.get::<crate::ui::ComputedRect>(motion.to).is_none() {
        return None;
    } else if !fade_ready(world, motion) {
        crate::warn!("page fade outputs are unavailable; completing the switch without animation");
        motion.complete = true;
    } else {
        crate::anim::generated::step_motion(motion.motion_mut(), dt);
        if let Some(custom) = &mut motion.custom {
            custom.enter_motion.tick(dt);
        }
    }
    Some(motion)
}

fn offscreen_pages(motion: PagePair) -> [Option<Entity>; 2] {
    if let Some(custom) = motion.custom {
        [
            custom.exit.opacity_value().map(|_| motion.from),
            custom.enter.opacity_value().map(|_| motion.to),
        ]
    } else if motion.fade {
        [Some(motion.from), Some(motion.to)]
    } else {
        [None, None]
    }
}

fn fade_ready(world: &World, motion: PagePair) -> bool {
    let outputs = world.resource::<crate::ui::Outputs<crate::ui::WidgetTexture>>();
    offscreen_pages(motion)
        .into_iter()
        .flatten()
        .all(|page| outputs.is_some_and(|outputs| outputs.get(page).is_some()))
}
