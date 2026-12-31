#![allow(rustdoc::invalid_html_tags)]
#![doc = include_str!("../../../docs/en/text-editing.md")]

use crate::core::history::HistoryLimits;
use crate::core::model::{BindType, ModelHandle};

use super::text::TabSize;
use super::text_document::{TextDocument, TextEditError, TextSlice};

mod clipboard;
pub(crate) mod edit_target;
pub(crate) mod geometry;
mod input;
mod preedit;
#[doc(hidden)]
pub(crate) use preedit::__native_impl_TextEditing_preedit;

/// Caret visibility shared by editors using the App clock.
#[derive(Default, Clone, Copy)]
pub struct CursorBlinkPhase(pub bool);

crate::input::event::contract::widget_events! {
    TextEditing;
    /// The editor changed the document's content.
    Changed as "TextEditingChanged" { len: u32 },
    /// The editor changed its directed UTF-8 selection.
    SelectionChanged as "TextEditingSelectionChanged" { anchor: u32, cursor: u32 },
    /// The editor accepted Return.
    Submitted as "TextEditingSubmitted",
}

/// What pressing `Tab` does while an editor holds focus.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum TabKey {
    /// Leave `Tab` unconsumed so focus navigation moves to the next control (default for forms).
    #[default]
    Focus,
    /// Consume unmodified `Tab` and insert `\t` into the document (code editors / multiline areas).
    Insert,
}

/// Directed selection expressed as UTF-8 byte offsets.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TextSelection {
    pub anchor: usize,
    pub cursor: usize,
}

#[mirui::native]
impl TextSelection {
    pub fn range(self) -> core::ops::Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }

    fn normalized(self, text: TextSlice<'_>) -> Self {
        Self {
            anchor: text.floor_char_boundary(self.anchor),
            cursor: text.floor_char_boundary(self.cursor),
        }
    }
}

/// Text document binding and selection belonging to one editor instance.
///
/// The default owns an inline document. `new(document)` binds a registered `TextDocument`; selection remains local to this component. Use the registered document's methods to change shared content.
/// Keyboard movement and deletion cross CRLF pairs together; explicit selections retain UTF-8 byte offsets.
#[crate::component]
#[mirui::native(opaque, component(builders))]
#[derive(Clone)]
pub struct TextEditing {
    // Keep editor shaping, intrinsic sizing, and text-input session handling
    // reachable from editor construction without pulling them into apps
    // that never construct an editor.
    prepare: geometry::PrepareLayout,
    apply_intrinsic: geometry::ApplyIntrinsic,
    pub(crate) text_input: &'static crate::ui::text_input::TextInputDriver,
    local: Option<TextDocument>,
    document: model!(optional TextDocument),
    selection: TextSelection,
    selection_revision: u64,
    drag_revision: Option<edit_target::EditVersion>,
    focused: bool,
    tab_key: TabKey,
    tab_size: TabSize,
    preedit: preedit::Preedit,
}

#[mirui::native]
impl Default for TextEditing {
    fn default() -> Self {
        Self {
            prepare: geometry::layout_editor,
            apply_intrinsic: geometry::apply_input_intrinsic,
            text_input: &crate::ui::text_input::TEXT_INPUT_DRIVER,
            local: Some(TextDocument::new()),
            document: None,
            selection: TextSelection::default(),
            selection_revision: 0,
            drag_revision: None,
            focused: false,
            tab_key: TabKey::Focus,
            tab_size: TabSize::None,
            preedit: preedit::Preedit::default(),
        }
    }
}

/// Binds a shared document: `[TextEditing::new(document)]`.
#[mirui::native(builders)]
impl TextEditing {
    pub fn new(document: <TextDocument as BindType>::Shared) -> Self {
        Self {
            prepare: geometry::layout_editor,
            apply_intrinsic: geometry::apply_input_intrinsic,
            text_input: &crate::ui::text_input::TEXT_INPUT_DRIVER,
            local: None,
            document: Some(document),
            selection: TextSelection::default(),
            selection_revision: 0,
            drag_revision: None,
            focused: false,
            tab_key: TabKey::Focus,
            tab_size: TabSize::None,
            preedit: preedit::Preedit::default(),
        }
    }
}

#[mirui::native]
impl TextEditing {
    fn read_document<R>(&self, read: impl FnOnce(&TextDocument) -> R) -> R {
        match &self.document {
            Some(document) => ModelHandle::read(document, read),
            None => read(self.local.as_ref().expect("local editor owns its document")),
        }
    }

    pub(crate) fn mutate_document<R>(&mut self, update: impl FnOnce(&mut TextDocument) -> R) -> R {
        match &self.document {
            Some(document) => {
                let mut out = None;
                ModelHandle::update(document, |doc| {
                    out = Some(update(doc));
                });
                out.expect("ModelHandle::update executes closure once")
            }
            None => update(self.local.as_mut().expect("local editor owns its document")),
        }
    }

    /// Enable bounded Undo/Redo transaction history on this editor's document.
    #[native(skip)]
    pub fn with_history(mut self, limits: HistoryLimits) -> Self {
        self.enable_history(limits);
        self
    }

    /// Enable bounded Undo/Redo transaction history on the bound or local document.
    #[native(skip)]
    pub fn enable_history(&mut self, limits: HistoryLimits) {
        self.mutate_document(|doc| doc.enable_history(limits));
    }

    /// Returns `true` when Undo/Redo transaction history is active on the bound document.
    pub fn has_history(&self) -> bool {
        self.read_document(TextDocument::has_history)
    }

    /// Read the bound document through a zero-copy [`TextSlice`] view.
    #[native(skip)]
    pub fn read<R>(&self, read: impl for<'a> FnOnce(TextSlice<'a>) -> R) -> R {
        self.read_document(|document| document.read(read))
    }

    /// Fallible variant of [`Self::read_str`] returning `Err(TextEditError::ReserveFailed)`
    /// if a multi-chunk backend larger than 256 bytes cannot allocate temporary scratch memory.
    #[native(skip)]
    pub fn try_read_str<R>(&self, read: impl FnOnce(&str) -> R) -> Result<R, TextEditError> {
        self.read_document(|document| document.try_read_str(read))
    }

    /// Read the bound document as `&str` without copying for contiguous backends (and without
    /// heap allocation for chunked backends up to 256 bytes).
    pub fn read_str<R>(&self, read: impl FnOnce(&str) -> R) -> R {
        self.read_document(|document| document.read_str(read))
    }

    pub fn len(&self) -> usize {
        self.read_document(TextDocument::len)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn capacity(&self) -> Option<usize> {
        self.read_document(TextDocument::capacity)
    }

    /// Prepare the document's byte limit before attaching the editor.
    #[native(no_panic = "an editor without a shared document always owns a local one")]
    pub fn with_capacity(mut self, capacity: usize) -> Result<Self, TextEditError> {
        match &self.document {
            Some(document) => document.set_capacity(capacity)?,
            None => self.local.as_mut().unwrap().set_capacity(capacity)?,
        }
        Ok(self)
    }

    /// Replace the bound document text and move this editor's caret to its end.
    #[native(no_panic = "an editor without a shared document always owns a local one")]
    pub fn set_text(&mut self, text: &str) -> Result<(), TextEditError> {
        match &self.document {
            Some(document) => document.set_text(text)?,
            None => self.local.as_mut().unwrap().set_text(text)?,
        }
        let _ = self.set_selection(TextSelection {
            anchor: text.len(),
            cursor: text.len(),
        });
        Ok(())
    }

    /// Initialize content and place this editor's caret at its end.
    pub fn with_text(mut self, text: &str) -> Result<Self, TextEditError> {
        self.set_text(text)?;
        Ok(self)
    }

    /// Resolve this editor's endpoints against the current document. External edits clamp offsets to the end and to preceding UTF-8 boundaries.
    pub fn selection(&self) -> TextSelection {
        self.read(|text| self.selection.normalized(text))
    }

    pub fn cursor(&self) -> usize {
        self.selection().cursor
    }

    pub fn focused(&self) -> bool {
        self.focused
    }

    pub const fn tab_key(&self) -> TabKey {
        self.tab_key
    }

    pub fn set_tab_key(&mut self, tab_key: TabKey) {
        self.tab_key = tab_key;
    }

    pub const fn with_tab_key(mut self, tab_key: TabKey) -> Self {
        self.tab_key = tab_key;
        self
    }

    pub const fn tab_size(&self) -> TabSize {
        self.tab_size
    }

    pub fn set_tab_size(&mut self, tab_size: TabSize) {
        self.tab_size = tab_size;
    }

    pub const fn with_tab_size(mut self, tab_size: TabSize) -> Self {
        self.tab_size = tab_size;
        self
    }

    pub(crate) fn usable(&self, world: &crate::ecs::World) -> bool {
        self.usable_by(Some(world.id()))
    }

    fn usable_by(&self, owner: Option<crate::ecs::world::WorldId>) -> bool {
        self.document.as_ref().is_none_or(|document| {
            owner.is_some()
                && crate::core::model::try_registered_owner(document) == owner
                && document.callback_ready()
        })
    }

    /// Validate both endpoints before changing either. Selection changes do not modify the shared document or another editor's selection.
    pub fn set_selection(&mut self, selection: TextSelection) -> Result<bool, TextEditError> {
        let previous = self.read(|text| {
            for offset in [selection.anchor, selection.cursor] {
                if !text.is_char_boundary(offset) {
                    return Err(TextEditError::InvalidBoundary { offset });
                }
            }
            Ok(self.selection.normalized(text))
        })?;
        let changed = previous != selection;
        let revision = if changed {
            self.selection_revision
                .checked_add(1)
                .ok_or(TextEditError::RevisionExhausted)?
        } else {
            self.selection_revision
        };
        self.selection = selection;
        self.selection_revision = revision;
        Ok(changed)
    }
}

impl TextEditing {
    /// Return the live caret rectangle of an editor entity in logical viewport coordinates.
    ///
    /// Returns `None` if the entity is not an editor, has no shaped layout yet, or has no active caret.
    pub fn caret_rect(
        world: &crate::ecs::World,
        entity: crate::ecs::Entity,
    ) -> Option<crate::types::Rect> {
        geometry::caret_rect(world, entity)
    }
}

#[crate::view(
    component = TextEditing,
    name = "TextEditing",
    invalidation = Layout,
    attach = input::attach::callback(),
    input = (input::key::callback(), input::committed::callback(), input::tap::callback(), input::preedit::callback(), input::composition_ended::callback(), input::drag_start::callback(), input::drag_move::callback(), input::drag_end::callback(), input::drag_cancel::callback(), (input::select_all::callback(), clipboard::inspect::callback(), clipboard::copy::callback(), clipboard::cut::callback(), clipboard::paste::callback())),
    systems = [input::normalize_selections::system(), input::cursor_blink::system()]
)]
fn text_editing_state(_document: model!(optional component.document, watch(revision, capacity))) {}

pub(crate) use text_editing_state::declaration as view_declaration;

pub fn view() -> crate::ui::View {
    text_editing_state::view()
        .with_cursor(|_, _, _, enabled, _| enabled.then_some(crate::surface::CursorIcon::Text))
}

#[cfg(test)]
#[path = "../../../tests/unit/ui/widgets/text_editing/tests.rs"]
mod tests;
