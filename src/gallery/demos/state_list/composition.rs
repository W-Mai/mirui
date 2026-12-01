use super::state::{PALETTE, ROW_H};
use crate::gallery::sample_style::{
    CENTERED_LABEL, CENTERED_SAMPLE, PRIMARY_ACTION, SECONDARY_ACTION, STEPPER_TRACK,
};
use crate::prelude::*;
use crate::ui::widgets::{Button, Text};

#[compose]
pub fn build_widgets() {
    let fruits = Signal::new(alloc::vec![
        PALETTE[0].clone(),
        PALETTE[1].clone(),
        PALETTE[2].clone(),
    ]);
    let (dec, inc, label) = (fruits.clone(), fruits.clone(), fruits.clone());
    let rows = fruits.clone();

    //~focus-start
    ui! {
        Column (
            style: CENTERED_SAMPLE,
            gap: 10
        ) {
            Text (
                text: ${ format_args!("{} fruits", label.with(| f | f.len())) },
                capacity: usize::MAX.ilog10() as usize + 1 + " fruits".len(),
                style: CENTERED_LABEL,
                max_width: 260,
                height: 36,
                font_size: 18,
                text_color: ColorToken::OnSurface
            )
            Row (style: STEPPER_TRACK, max_width: 188, height: 48, border_radius: 24) {
                Button (
                    "-",
                    style: SECONDARY_ACTION,
                    grow: 1,
                    height: 40,
                    border_radius: 20
                ) on Tap {
                    dec.update(|f| {
                        f.pop();
                    });
                }
                Button (
                    "+",
                    style: PRIMARY_ACTION,
                    grow: 1,
                    height: 40,
                    border_radius: 20
                ) on Tap {
                    inc.update(|f| {
                        let next = PALETTE[f.len() % PALETTE.len()].clone();
                        f.push(next);
                    });
                }
            }
            Scroll (
                id: "state_list_scroll",
                bg_color: ColorToken::SurfaceVariant,
                width: Dimension::FULL,
                max_width: 260,
                max_height: 180,
                border_radius: 18,
                padding: 6,
                gap: 4
            ) {
                walk ${ rows.get() } with fruit {
                    Row (
                        bg_color: ColorToken::Outline,
                        frame: (Dimension::FULL, ROW_H),
                        padding: 7,
                        gap: 10,
                        align: AlignItems::Center,
                        border_radius: 12
                    ) {
                        View (frame: 8, border_radius: 4, bg_color: fruit.color)
                        Text (
                            text: fruit.name,
                            grow: 1,
                            font_size: 14,
                            text_color: ColorToken::OnSurface
                        )
                    }
                }
            }
        }
    };
    //~focus-end
}
