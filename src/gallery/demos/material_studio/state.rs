//! Reactive model state and static preset tables for Material Studio.

use alloc::borrow::Cow;
use alloc::format;
use alloc::string::String;

use crate::prelude::*;
use crate::ui::widgets::format_hex;

/// Selectable blend modes shown in the inspector [`Select`] dropdown.
pub(super) const BLEND_OPTIONS: &[SelectOption] = &[
    SelectOption::new("Normal"),
    SelectOption::new("Multiply"),
    SelectOption::new("Screen"),
    SelectOption::new("Overlay"),
    SelectOption::new("Soft Light"),
];

pub(super) const MENU_PRESET_COBALT: u32 = 1;
pub(super) const MENU_PRESET_SUNSET: u32 = 2;
pub(super) const MENU_PRESET_MINT: u32 = 3;
pub(super) const MENU_TOGGLE_GRID: u32 = 4;
pub(super) const MENU_TOGGLE_PALETTE: u32 = 5;
pub(super) const MENU_RESET: u32 = 6;
pub(super) const MENU_EXPORT: u32 = 7;

/// Static right-click [`ContextMenu`] items for the preview stage.
pub(super) const STAGE_MENU_ITEMS: &[ContextMenuItem] = &[
    ContextMenuItem::action_with_shortcut(MENU_PRESET_COBALT, "Preset: Cobalt Glass", "1"),
    ContextMenuItem::action_with_shortcut(MENU_PRESET_SUNSET, "Preset: Sunset Ember", "2"),
    ContextMenuItem::action_with_shortcut(MENU_PRESET_MINT, "Preset: Mint Ceramic", "3"),
    ContextMenuItem::divider(),
    ContextMenuItem::action_with_shortcut(MENU_TOGGLE_GRID, "Toggle Checkerboard", "G"),
    ContextMenuItem::action_with_shortcut(MENU_TOGGLE_PALETTE, "Toggle Swatch Palette", "P"),
    ContextMenuItem::action_with_shortcut(MENU_RESET, "Reset Material", "R"),
    ContextMenuItem::divider(),
    ContextMenuItem::action_with_shortcut(MENU_EXPORT, "Export Specification...", "E"),
    ContextMenuItem::action(99, "Hardware Shader Bake").disabled(),
];

/// Built-in material preset recipe.
#[derive(Clone, Copy)]
pub(super) struct MaterialPreset {
    pub name: &'static str,
    pub base_color: Color,
    pub accent_color: Color,
    pub blend_index: usize,
    pub scale: f32,
    pub radius: f32,
    pub border_width: f32,
}

pub(super) const PRESETS: &[MaterialPreset] = &[
    MaterialPreset {
        name: "Cobalt Glass",
        base_color: Color::rgba(68, 128, 245, 224),
        accent_color: Color::rgba(255, 198, 92, 255),
        blend_index: 2,
        scale: 1.0,
        radius: 20.0,
        border_width: 2.0,
    },
    MaterialPreset {
        name: "Sunset Ember",
        base_color: Color::rgba(232, 96, 74, 235),
        accent_color: Color::rgba(255, 224, 130, 255),
        blend_index: 3,
        scale: 1.15,
        radius: 28.0,
        border_width: 2.5,
    },
    MaterialPreset {
        name: "Mint Ceramic",
        base_color: Color::rgba(62, 196, 158, 240),
        accent_color: Color::rgba(218, 255, 236, 255),
        blend_index: 4,
        scale: 0.95,
        radius: 14.0,
        border_width: 1.5,
    },
    MaterialPreset {
        name: "Obsidian Gold",
        base_color: Color::rgba(36, 42, 54, 248),
        accent_color: Color::rgba(242, 196, 98, 255),
        blend_index: 1,
        scale: 1.05,
        radius: 10.0,
        border_width: 3.0,
    },
    MaterialPreset {
        name: "Glacier Frost",
        base_color: Color::rgba(148, 212, 248, 176),
        accent_color: Color::rgba(255, 255, 255, 255),
        blend_index: 0,
        scale: 1.0,
        radius: 26.0,
        border_width: 2.0,
    },
];

/// Host theme selection mode exercised in the toolbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ThemeChoice {
    #[default]
    System,
    Dark,
    Light,
}

#[crate::model]
pub(super) struct MaterialStudioState {
    #[observe]
    pub base_color: Color,
    #[observe]
    pub accent_color: Color,
    #[observe]
    pub blend_index: usize,
    #[observe]
    pub scale: Fixed,
    #[observe]
    pub radius: Fixed,
    #[observe]
    pub stroke_width: Fixed,
    #[observe]
    pub show_grid: bool,
    #[observe]
    pub surface_open: bool,
    #[observe]
    pub color_open: bool,
    #[observe]
    pub notes_open: bool,
    #[observe]
    pub stage_menu_open: bool,
    #[observe]
    pub stage_menu_anchor: Point,
    #[observe]
    pub palette_open: bool,
    #[observe]
    pub palette_x: Fixed,
    #[observe]
    pub palette_y: Fixed,
    #[observe]
    pub export_open: bool,
    #[observe]
    pub export_count: u32,
    #[observe]
    pub theme_choice: ThemeChoice,
    #[observe]
    pub preset_name: Cow<'static, str>,
    #[observe]
    pub status: Cow<'static, str>,
}

impl Default for MaterialStudioState {
    fn default() -> Self {
        let initial = PRESETS[0];
        Self {
            base_color: initial.base_color,
            accent_color: initial.accent_color,
            blend_index: initial.blend_index,
            scale: Fixed::from_f32(initial.scale),
            radius: Fixed::from_f32(initial.radius),
            stroke_width: Fixed::from_f32(initial.border_width),
            show_grid: true,
            surface_open: true,
            color_open: true,
            notes_open: false,
            stage_menu_open: false,
            stage_menu_anchor: Point::new(84, 84),
            palette_open: false,
            palette_x: Fixed::from_int(26),
            palette_y: Fixed::from_int(68),
            export_open: false,
            export_count: 0,
            theme_choice: ThemeChoice::System,
            preset_name: Cow::Borrowed(initial.name),
            status: Cow::Borrowed("Right-click stage or scrub controls"),
        }
    }
}

#[crate::model]
impl MaterialStudioState {
    pub fn blend_name(&self) -> Cow<'static, str> {
        BLEND_OPTIONS
            .get(self.blend_index)
            .map_or(Cow::Borrowed("Normal"), |opt| opt.label.clone())
    }

    pub fn base_hex(&self) -> String {
        let mut buf = [0u8; 9];
        String::from(format_hex(self.base_color, true, &mut buf))
    }

    pub fn accent_hex(&self) -> String {
        let mut buf = [0u8; 9];
        String::from(format_hex(self.accent_color, false, &mut buf))
    }

    pub fn export_dialog_title(&self) -> String {
        if self.export_count == 0 {
            String::from("Export Material Specification")
        } else {
            format!("Export Material (#{})", self.export_count + 1)
        }
    }

    pub fn set_blend(&mut self, index: usize) {
        let clamped = index.min(BLEND_OPTIONS.len().saturating_sub(1));
        self.blend_index = clamped;
        self.status = Cow::Owned(format!("Blend mode: {}", self.blend_name()));
    }

    pub fn set_scale(&mut self, value: f32) {
        if value.is_finite() {
            self.scale = Fixed::from_f32(value.clamp(0.4, 2.0));
        }
    }

    pub fn set_radius(&mut self, value: f32) {
        if value.is_finite() {
            self.radius = Fixed::from_f32(value.clamp(0.0, 44.0));
        }
    }

    pub fn set_stroke_width(&mut self, value: f32) {
        if value.is_finite() {
            self.stroke_width = Fixed::from_f32(value.clamp(0.0, 8.0));
        }
    }

    pub fn set_base_color(&mut self, color: Color) {
        self.base_color = color;
    }

    pub fn set_base_alpha(&mut self, alpha: f32) {
        if alpha.is_finite() {
            let a = alpha.clamp(0.0, 255.0) as u8;
            self.base_color.a = a;
        }
    }

    pub fn set_accent_color(&mut self, color: Color) {
        self.accent_color = Color::rgb(color.r, color.g, color.b);
    }

    pub fn set_surface_open(&mut self, open: bool) {
        self.surface_open = open;
    }

    pub fn set_color_open(&mut self, open: bool) {
        self.color_open = open;
    }

    pub fn set_notes_open(&mut self, open: bool) {
        self.notes_open = open;
    }

    pub fn open_stage_menu_at(&mut self, anchor: Point) {
        self.stage_menu_anchor = anchor;
        self.stage_menu_open = true;
    }

    pub fn close_stage_menu(&mut self) {
        self.stage_menu_open = false;
    }

    pub fn toggle_grid(&mut self) {
        self.show_grid = !self.show_grid;
        self.status = Cow::Borrowed(if self.show_grid {
            "Checkerboard enabled"
        } else {
            "Checkerboard hidden"
        });
    }

    pub fn toggle_palette(&mut self) {
        self.palette_open = !self.palette_open;
        self.status = Cow::Borrowed(if self.palette_open {
            "Floating swatch palette opened"
        } else {
            "Floating swatch palette hidden"
        });
    }

    pub fn close_palette(&mut self) {
        self.palette_open = false;
    }

    pub fn move_palette(&mut self, x: Fixed, y: Fixed) {
        self.palette_x = x;
        self.palette_y = y;
    }

    pub fn open_export(&mut self) {
        self.export_open = true;
    }

    pub fn dismiss_export(&mut self, reason: DialogDismissReason) {
        self.export_open = false;
        self.status = Cow::Borrowed(match reason {
            DialogDismissReason::Escape => "Export dismissed via Escape",
            DialogDismissReason::ScrimClick => "Export dismissed via backdrop",
            DialogDismissReason::CloseButton => "Export closed",
        });
    }

    pub fn confirm_export(&mut self) {
        self.export_count = self.export_count.saturating_add(1);
        self.export_open = false;
        self.status = Cow::Owned(format!(
            "Exported {} ({}, {})",
            self.preset_name,
            self.blend_name(),
            self.base_hex(),
        ));
    }

    pub fn apply_preset(&mut self, index: usize) {
        let preset = PRESETS[index.min(PRESETS.len() - 1)];
        self.preset_name = Cow::Borrowed(preset.name);
        self.base_color = preset.base_color;
        self.accent_color = preset.accent_color;
        self.blend_index = preset.blend_index;
        self.scale = Fixed::from_f32(preset.scale);
        self.radius = Fixed::from_f32(preset.radius);
        self.stroke_width = Fixed::from_f32(preset.border_width);
        self.status = Cow::Owned(format!("Applied preset: {}", preset.name));
    }

    pub fn reset(&mut self) {
        self.apply_preset(0);
        self.show_grid = true;
        self.status = Cow::Borrowed("Reset to Cobalt Glass");
    }

    pub fn set_theme_choice(&mut self, choice: ThemeChoice) {
        self.theme_choice = choice;
        self.status = Cow::Borrowed(match choice {
            ThemeChoice::System => "Theme following system appearance",
            ThemeChoice::Dark => "Theme locked to Dark",
            ThemeChoice::Light => "Theme locked to Light",
        });
    }

    pub fn handle_menu_action(&mut self, id: u32) {
        self.stage_menu_open = false;
        match id {
            MENU_PRESET_COBALT => self.apply_preset(0),
            MENU_PRESET_SUNSET => self.apply_preset(1),
            MENU_PRESET_MINT => self.apply_preset(2),
            MENU_TOGGLE_GRID => self.toggle_grid(),
            MENU_TOGGLE_PALETTE => self.toggle_palette(),
            MENU_RESET => self.reset(),
            MENU_EXPORT => self.open_export(),
            _ => {}
        }
    }
}
