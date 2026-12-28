extern crate alloc;

mod input;
mod keys;
mod motion;
mod render;
mod scope;
mod shell;
mod state;
mod style;
#[cfg(test)]
#[path = "../../../tests/unit/gallery/demos/orbital_mission/tests.rs"]
mod tests;

use crate::prelude::{App, Entity, RendererFactory, Surface};

pub const DEMO_SIZE: crate::gallery::DemoSize = crate::gallery::DemoSize::fixed(480, 320);
pub const VIEWPORT: (u16, u16) = (480, 320);

pub fn setup_app<B, F>(app: &mut App<B, F>, parent: Entity)
where
    B: Surface,
    F: RendererFactory<B>,
{
    shell::setup_app(app, parent);
}
