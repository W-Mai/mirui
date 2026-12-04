//! Resident copies of the strings a module hands to `ThemeInfo::new`.
//!
//! `mirui::ui::theme::ThemeCatalog` keeps `&'static str` identity, so each
//! distinct string is leaked once per runtime and the pools are bounded.

use alloc::{boxed::Box, string::String, vec::Vec};

use crate::VmError;

/// Longest theme id or name a `ThemeInfo::new` in a module accepts, in bytes.
const MAX_THEME_LABEL_BYTES: usize = 64;
/// Longest theme description, in bytes.
const MAX_THEME_DESCRIPTION_BYTES: usize = 192;
/// Distinct ids, names and descriptions one runtime keeps, counted separately.
const MAX_THEME_STRINGS: usize = 32;

#[derive(Default)]
struct Pool(Vec<&'static str>);

impl Pool {
    const fn new() -> Self {
        Self(Vec::new())
    }

    fn find(&self, text: &str) -> Option<usize> {
        self.0.iter().position(|&kept| kept == text)
    }

    fn check(&self, text: &str, max_bytes: usize) -> Result<(), VmError> {
        let fits = self.find(text).is_some()
            || (text.len() <= max_bytes && self.0.len() < MAX_THEME_STRINGS);
        fits.then_some(()).ok_or(VmError::ResourceLimitExceeded)
    }

    /// Index of `text`; [`Self::check`] must have accepted it.
    fn keep(&mut self, text: &str) -> usize {
        self.find(text).unwrap_or_else(|| {
            self.0.push(Box::leak(String::from(text).into_boxed_str()));
            self.0.len() - 1
        })
    }
}

pub(crate) struct ThemeStrings {
    ids: Pool,
    names: Pool,
    descriptions: Pool,
}

impl ThemeStrings {
    pub(crate) const fn new() -> Self {
        Self {
            ids: Pool::new(),
            names: Pool::new(),
            descriptions: Pool::new(),
        }
    }

    /// Keep one `ThemeInfo`, or nothing when any of its strings does not fit.
    pub(crate) fn keep(&mut self, info: [&str; 3]) -> Result<[usize; 3], VmError> {
        let [id, name, description] = info;
        self.ids.check(id, MAX_THEME_LABEL_BYTES)?;
        self.names.check(name, MAX_THEME_LABEL_BYTES)?;
        self.descriptions
            .check(description, MAX_THEME_DESCRIPTION_BYTES)?;
        Ok([
            self.ids.keep(id),
            self.names.keep(name),
            self.descriptions.keep(description),
        ])
    }

    pub(crate) fn info(&self, indices: [usize; 3]) -> Option<mirui::ui::theme::ThemeInfo> {
        Some(mirui::ui::theme::ThemeInfo::new(
            self.ids.0.get(indices[0])?,
            self.names.0.get(indices[1])?,
            self.descriptions.0.get(indices[2])?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_strings_are_kept_once() {
        let mut strings = ThemeStrings::new();
        let first = strings.keep(["forest", "Forest", "Green"]).unwrap();
        let again = strings.keep(["forest", "Forest", "Green"]).unwrap();
        assert_eq!(first, again);
        assert_eq!(strings.ids.0.len(), 1);
    }

    #[test]
    fn a_full_or_oversized_pool_rejects_without_keeping_anything() {
        let mut strings = ThemeStrings::new();
        for index in 0..MAX_THEME_STRINGS {
            let id = alloc::format!("theme-{index}");
            strings.keep([&id, "Name", "Description"]).unwrap();
        }
        assert_eq!(
            strings.keep(["one-more", "Fresh", "Description"]),
            Err(VmError::ResourceLimitExceeded)
        );
        assert_eq!(strings.names.0.len(), 1);
        assert!(strings.keep(["theme-0", "Name", "Description"]).is_ok());

        let long = "x".repeat(MAX_THEME_DESCRIPTION_BYTES + 1);
        assert_eq!(
            ThemeStrings::new().keep(["id", "Name", &long]),
            Err(VmError::ResourceLimitExceeded)
        );
    }
}
