use mirui::prelude::*;

#[model(export)]
pub struct OrbitParityState {
    #[observe]
    pub frame: i32,
    #[observe]
    pub altitude_km: i32,
    #[observe]
    pub velocity_ms: i32,
    #[observe]
    pub power_pct: i32,
    #[observe]
    pub nominal: bool,
}

#[model]
impl OrbitParityState {
    pub fn new() -> Self {
        Self {
            frame: 0,
            altitude_km: 408,
            velocity_ms: 7660,
            power_pct: 92,
            nominal: true,
        }
    }

    pub fn advance(&mut self, frame: i32) {
        self.frame = frame;
        let wave = ((frame * 7) % 24) - 12;
        self.altitude_km = 408 + wave;
        self.velocity_ms = 7660 + wave * 3;
        if frame % 6 == 0 {
            self.power_pct = 84 + ((frame / 6) % 15);
            self.nominal = ((frame / 6) % 4) != 3;
        }
    }
}

#[compose(export)]
pub fn panel(state: model!(OrbitParityState)) -> Entity {
    ui! {
        Column (
            grow: 1.0,
            padding: 6,
            gap: 6,
            bg_color: Color::rgb(13, 15, 19)
        ) {
            Row (justify: JustifyContent::SpaceBetween, align: AlignItems::Center) {
                Text (
                    "ORBIT PARITY",
                    font_size: 12,
                    text_color: Color::rgb(236, 238, 242)
                )
                if ${ state.nominal() } {
                    Text ("NOMINAL", font_size: 10, text_color: Color::rgb(63, 185, 80))
                } else {
                    Text ("TRIM", font_size: 10, text_color: Color::rgb(244, 179, 80))
                }
            }
            Row (gap: 6) {
                Column (
                    grow: 1.0,
                    padding: 6,
                    gap: 2,
                    bg_color: Color::rgb(24, 27, 34),
                    border_radius: 6
                ) {
                    Text ("ALT", font_size: 10, text_color: Color::rgb(144, 150, 164))
                    Text (
                        capacity: 16,
                        font_size: 14,
                        text_color: Color::rgb(111, 130, 255),
                        ${ format_args!("{}km", state.altitude_km()) }
                    )
                }
                Column (
                    grow: 1.0,
                    padding: 6,
                    gap: 2,
                    bg_color: Color::rgb(24, 27, 34),
                    border_radius: 6
                ) {
                    Text ("VEL", font_size: 10, text_color: Color::rgb(144, 150, 164))
                    Text (
                        capacity: 16,
                        font_size: 14,
                        text_color: Color::rgb(78, 205, 196),
                        ${ format_args!("{}m/s", state.velocity_ms()) }
                    )
                }
            }
            Row (
                grow: 1.0,
                padding: 6,
                justify: JustifyContent::SpaceBetween,
                align: AlignItems::Center,
                bg_color: Color::rgb(24, 27, 34),
                border_radius: 6
            ) {
                Text (
                    capacity: 20,
                    font_size: 12,
                    text_color: Color::rgb(63, 185, 80),
                    ${ format_args!("PWR {}%", state.power_pct()) }
                )
                Text (
                    capacity: 16,
                    font_size: 12,
                    text_color: Color::rgb(144, 150, 164),
                    ${ format_args!("F#{:04}", state.frame()) }
                )
            }
        }
    }
}
