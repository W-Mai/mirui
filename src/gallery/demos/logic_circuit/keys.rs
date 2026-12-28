//! Tactile switches for the circuit bench. The tiny lamps follow the same
//! A, B, C row order as the full truth table.
use super::render::schematic;
use super::style::{BACKGROUND, INK, SIGNAL_ON};
use crate::gallery::play::art::{Tiles, centered};
use crate::gallery::play::circuit::{CircuitModal, CircuitModel, GateKind, TASKS};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::*;
use crate::ui::theme::WidgetState;

#[derive(Clone, Copy)]
pub(super) enum Face {
    Task(u8),
    Choice(usize),
    Add,
    Remove,
    Undo,
    Scan,
    Clear,
}

#[crate::component]
pub(super) struct BenchKey {
    pub(super) model: model!(CircuitModel),
    pub(super) face: Face,
}

fn bulbs(paint: &mut PlayPainter<'_, '_>, center: Point, count: i32, lit: impl Fn(u8) -> bool) {
    paint.fill(centered(center, count * 8 + 4, 9), INK, Fixed::from_int(4));
    for i in 0..count {
        let x = center.x + Fixed::from_int(4 * (2 * i + 1 - count));
        let at = Point::new(x, center.y);
        if lit(i as u8) {
            paint.circle(at, Fixed::from_int(3), SIGNAL_ON);
            paint.circle(
                Point::new(x - Fixed::ONE, center.y - Fixed::ONE),
                Fixed::ONE,
                BACKGROUND,
            );
        } else {
            paint.circle(at, Fixed::from_int(2), Color::rgb(66, 99, 155));
        }
    }
}

#[crate::view(component=BenchKey, name="BenchKey", priority=61)]
pub(super) fn key_render(
    component: component!(),
    model: model!(
        component.model,
        watch(task, modal, selected, gates, controls)
    ),
    tiles: res!(Tiles),
    paint: paint!(),
) {
    let active = match component.face {
        Face::Task(task) => model.task() == task,
        Face::Choice(index) => match model.modal() {
            CircuitModal::Help => index == 5,
            CircuitModal::GateTypes { adding: false } => model
                .gate_by_id(model.selected())
                .is_some_and(|g| Some(&g.kind) == GateKind::ALL.get(index)),
            _ => false,
        },
        Face::Add => model.controls().can_add,
        Face::Remove => model.controls().can_edit,
        Face::Undo => model.controls().can_undo,
        Face::Scan => !model.scanning(),
        Face::Clear => model.controls().can_clear,
    };
    tiles.key(paint, if active { 8 } else { 9 });
    let area = paint.rect();
    let top = area.y
        + Fixed::from_int(if paint.state() == WidgetState::Pressed {
            2
        } else {
            0
        });
    let xy = |x: i32, y: i32| Point::new(area.x + Fixed::from_int(x), top + Fixed::from_int(y));
    let transform = paint.transform();
    let mut p = PlayPainter::new(paint, transform);
    match component.face {
        Face::Task(index) => {
            let task = &TASKS[usize::from(index)];
            bulbs(&mut p, xy(40, 26), 1 << task.inputs, |row| {
                task.expected(task.table_bits(row))
            });
        }
        Face::Choice(index) if matches!(model.modal(), CircuitModal::GateTypes { .. }) => {
            if let Some(&kind) = GateKind::ALL.get(index) {
                let at = xy(34, 32);
                schematic(
                    &mut p,
                    kind,
                    at.x.to_int(),
                    at.y.to_int(),
                    if active { BACKGROUND } else { INK },
                );
                bulbs(&mut p, xy(88, 44), 1 << kind.inputs(), |row| {
                    kind.evaluate(row & (1 << (kind.inputs() - 1)) != 0, row & 1 != 0)
                });
            }
        }
        _ => {}
    }
}
