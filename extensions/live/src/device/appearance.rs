//! Theme, `ColorToken`, and locale synchronization service for [`super::LiveHost`].
//!
//! Built-in color token names resolve directly through `mirui_schema::color::color_token_by_name`
//! (single source of truth; zero hardcoded token tables).

use alloc::boxed::Box;
use alloc::string::ToString;

use mirui::app::{App, RendererFactory};
use mirui::core::i18n::Locale;
use mirui::surface::Surface;
use mirui::types::Color;
use mirui::ui::theme::{ColorToken, Theme};

use super::LivePollReport;
use super::channel::DeviceTx;
use crate::wire::{
    FrameHeader, LiveLink, ResetColorTokens, SetColorToken, SetLocale, SetTheme, StatusCode,
    WireMessage, WireReader,
};

pub(crate) type ThemeResolver = Box<dyn Fn(bool) -> Theme>;

#[cfg(feature = "vm")]
pub(super) struct Appearance {
    theme: Theme,
    locale: Option<Locale>,
}

#[cfg(feature = "vm")]
impl Appearance {
    pub(super) fn capture<B: Surface, F: RendererFactory<B>>(app: &App<B, F>) -> Self {
        Self {
            theme: app.theme().clone(),
            locale: app
                .world
                .resource::<mirui::core::i18n::I18n>()
                .map(|i| i.locale()),
        }
    }

    pub(super) fn restore<B: Surface, F: RendererFactory<B>>(self, app: &mut App<B, F>) {
        app.with_theme(self.theme);
        if let Some(locale) = self.locale {
            app.set_locale(locale);
        } else {
            app.world.remove_resource::<mirui::core::i18n::I18n>();
        }
    }
}

pub(crate) struct AppearanceService {
    theme_resolver: Option<ThemeResolver>,
    base_theme: Option<Theme>,
}

impl AppearanceService {
    pub(crate) fn new() -> Self {
        Self {
            theme_resolver: None,
            base_theme: None,
        }
    }

    pub(crate) fn set_resolver(&mut self, resolver: impl Fn(bool) -> Theme + 'static) {
        self.theme_resolver = Some(Box::new(resolver));
    }

    #[cfg(feature = "vm")]
    pub(crate) fn clear_overrides(&mut self) {
        self.base_theme = None;
    }

    pub(crate) fn apply_theme<B: Surface, F: RendererFactory<B>>(
        &self,
        app: &mut App<B, F>,
        dark: bool,
        theme_name: &str,
    ) {
        let use_default = theme_name.is_empty()
            || theme_name == "studio"
            || app.set_theme(theme_name.to_string()).is_err();
        if use_default {
            let theme = match &self.theme_resolver {
                Some(resolver) => resolver(dark),
                None if dark => Theme::dark(),
                None => Theme::light(),
            };
            app.with_theme(theme);
        }
    }

    #[cfg(feature = "vm")]
    pub(crate) fn apply_preview_metadata<B: Surface, F: RendererFactory<B>>(
        &self,
        app: &mut App<B, F>,
        preview_theme: Option<&str>,
        preview_locale: Option<&str>,
    ) {
        if let Some(pt) = preview_theme {
            if pt == "dark" {
                self.apply_theme(app, true, "");
            } else if pt == "light" {
                self.apply_theme(app, false, "");
            } else {
                let _ = app.set_theme(pt.to_string());
            }
        }
        if let Some(tag) = preview_locale {
            app.set_locale(Locale::from_tag(tag).unwrap_or(Locale::EnUs));
        }
    }

    pub(crate) fn handle<B: Surface, F: RendererFactory<B>, L: LiveLink>(
        &mut self,
        app: &mut App<B, F>,
        tx: &mut DeviceTx<'_, L>,
        hdr: FrameHeader<'_>,
        report: &mut LivePollReport,
    ) -> bool {
        let mut r = WireReader::new(hdr.body);
        match hdr.msg_id {
            SetTheme::ID => {
                if let Some(msg) = SetTheme::decode_body(&mut r) {
                    self.base_theme = None;
                    self.apply_theme(app, msg.dark, msg.theme);
                    app.update_tick();
                    report.force_full_render = true;
                    tx.ack(hdr.seq, SetTheme::ID, StatusCode::Ok, u32::from(msg.dark));
                }
                true
            }
            SetColorToken::ID => {
                if let Some(msg) = SetColorToken::decode_body(&mut r) {
                    let current = app.theme().clone();
                    if self
                        .base_theme
                        .as_ref()
                        .is_none_or(|b| b.id().as_str() != current.id().as_str())
                    {
                        self.base_theme = Some(current.clone());
                    }
                    let mut next = current;
                    let color = Color::rgba(msg.rgba[0], msg.rgba[1], msg.rgba[2], msg.rgba[3]);
                    match mirui_schema::color::color_token_by_name(msg.name) {
                        Some(id) => {
                            next.set(ColorToken::from(id), color);
                        }
                        None => {
                            next.set_custom(msg.name, color);
                        }
                    }
                    app.with_theme(next);
                    app.update_tick();
                    report.force_full_render = true;
                    tx.ack(hdr.seq, SetColorToken::ID, StatusCode::Ok, 0);
                }
                true
            }
            ResetColorTokens::ID => {
                if let Some(base) = self.base_theme.take() {
                    app.with_theme(base);
                    app.update_tick();
                    report.force_full_render = true;
                }
                tx.ack(hdr.seq, ResetColorTokens::ID, StatusCode::Ok, 0);
                true
            }
            SetLocale::ID => {
                if let Some(msg) = SetLocale::decode_body(&mut r) {
                    app.set_locale(Locale::from_tag(msg.tag).unwrap_or(Locale::EnUs));
                    let _ = app.prepare_text_layout();
                    app.update_tick();
                    report.force_full_render = true;
                    tx.ack(hdr.seq, SetLocale::ID, StatusCode::Ok, 0);
                }
                true
            }
            _ => false,
        }
    }
}
