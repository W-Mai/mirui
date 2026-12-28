//! Reuse the same enamel keys for tools, orders and navigation.
use super::render::product;
use super::style::{BACKGROUND, INK};
use crate::gallery::play::art::{Tiles, centered};
use crate::gallery::play::factory::{
    FactoryModal, FactoryModel, FactoryPage, FactoryTool, MISSIONS, ModuleKind,
};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::*;
use crate::ui::theme::WidgetState;

pub(super) enum Face {
    Tab(FactoryPage),
    Speed,
    Order(u8),
    Option(usize),
}

#[crate::component]
pub(super) struct WorkshopKey {
    pub(super) model: model!(FactoryModel),
    pub(super) face: Face,
}

/// A confirmation uses only the last row of the picker.
pub(super) fn option_number(modal: FactoryModal, index: usize) -> usize {
    if matches!(modal, FactoryModal::Confirm { .. }) {
        index % 2
    } else {
        index
    }
}

pub(super) fn option_active(modal: FactoryModal, tool: FactoryTool, index: usize) -> bool {
    match modal {
        FactoryModal::Tools => match index {
            0 => tool == FactoryTool::Select,
            1 => tool == FactoryTool::Build(ModuleKind::Belt),
            2 => tool == FactoryTool::Build(ModuleKind::Furnace),
            3 => tool == FactoryTool::Build(ModuleKind::Assembler),
            4 => tool == FactoryTool::Build(ModuleKind::Inspector),
            _ => tool == FactoryTool::Erase,
        },
        FactoryModal::Confirm { .. } => option_number(modal, index) == 1,
        FactoryModal::Help | FactoryModal::None | FactoryModal::Result => false,
    }
}

pub(super) fn lettering(active: bool) -> Color {
    if active { BACKGROUND } else { INK }
}

#[crate::view(component=WorkshopKey,name="FactoryKey",priority=61)]
pub(super) fn key_render(
    component: component!(),
    model: model!(component.model, watch(page, fast, browse, tool, modal)),
    tiles: res!(Tiles),
    paint: paint!(),
) {
    let active = match component.face {
        Face::Tab(page) => model.page() == page,
        Face::Speed => model.fast(),
        Face::Order(id) => model.browse() == id,
        Face::Option(index) => option_active(model.modal(), model.tool(), index),
    };
    tiles.key(paint, if active { 15 } else { 14 });
    let area = paint.rect();
    let at = Point::new(
        area.x + Fixed::from_int(25),
        area.y
            + area.h / 2
            + Fixed::from_int(if paint.state() == WidgetState::Pressed {
                2
            } else {
                0
            }),
    );
    let transform = paint.transform();
    let mut p = PlayPainter::new(paint, transform);
    match component.face {
        Face::Order(index) => tiles.draw(
            &mut p,
            product(MISSIONS[usize::from(index)].target),
            centered(at, 30, 30),
        ),
        Face::Option(index) => match (model.modal(), option_number(model.modal(), index)) {
            (FactoryModal::Confirm { .. }, 1) => {
                let knee = Point::new(at.x - Fixed::from_int(2), at.y + Fixed::from_int(5));
                for (dx, dy) in [(-7, 0), (7, -5)] {
                    p.line(
                        knee,
                        Point::new(at.x + Fixed::from_int(dx), at.y + Fixed::from_int(dy)),
                        lettering(active),
                        Fixed::from_int(3),
                    );
                }
            }
            (FactoryModal::Tools, 1..=4) => {
                tiles.draw(&mut p, [0, 7, 2, 3, 4][index], centered(at, 26, 26))
            }
            (FactoryModal::Tools, 0) => {
                p.border(
                    centered(at, 16, 16),
                    lettering(active),
                    Fixed::from_int(2),
                    Fixed::from_int(3),
                );
                p.fill(centered(at, 6, 6), lettering(active), Fixed::ONE);
            }
            _ => {
                for sign in [-1, 1] {
                    let d = Fixed::from_int(6 * sign);
                    p.line(
                        Point::new(at.x - d, at.y - Fixed::from_int(6)),
                        Point::new(at.x + d, at.y + Fixed::from_int(6)),
                        lettering(active),
                        Fixed::from_int(3),
                    );
                }
            }
        },
        _ => {}
    }
}
