//! macOS `winit 0.30` IME workaround (upstream issue #3925).
//!
//! `winit 0.30.13`'s `WinitView::insertText:replacementRange:` only forwards
//! text when `hasMarkedText() == true`, silently dropping non-preedit commits
//! such as auto-paired brackets (`[]` / `【】` / `「」`), emoji picker entries,
//! dictation, and press-and-hold accents.
//!
//! This module wraps `WinitView`'s `insertText:replacementRange:` once per
//! class on the main thread, unconditionally invokes the original `winit` IMP,
//! and captures non-control text whenever `hasMarkedText()` was `false` for a
//! registered mirui window with active IME input.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::cell::RefCell;

use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{MainThreadMarker, msg_send, sel};
use objc2_foundation::{NSAttributedString, NSRange, NSString};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

type InsertTextFn = unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, NSRange);

struct ViewEntry {
    view_ptr: usize,
    active: bool,
    captured: String,
}

#[derive(Default)]
struct HookState {
    orig_imps: Vec<(usize, InsertTextFn)>,
    views: Vec<ViewEntry>,
}

impl HookState {
    fn orig_for_class(&self, cls_addr: usize) -> Option<InsertTextFn> {
        self.orig_imps
            .iter()
            .find_map(|&(addr, imp)| (addr == cls_addr).then_some(imp))
    }

    fn register_view(&mut self, view_ptr: usize) {
        if let Some(entry) = self.views.iter_mut().find(|e| e.view_ptr == view_ptr) {
            entry.captured.clear();
        } else {
            self.views.push(ViewEntry {
                view_ptr,
                active: false,
                captured: String::new(),
            });
        }
    }

    fn unregister_view(&mut self, view_ptr: usize) {
        if let Some(pos) = self.views.iter().position(|e| e.view_ptr == view_ptr) {
            self.views.swap_remove(pos);
        }
    }

    fn set_active(&mut self, view_ptr: usize, active: bool) {
        if let Some(entry) = self.views.iter_mut().find(|e| e.view_ptr == view_ptr) {
            if entry.active != active {
                entry.captured.clear();
            }
            entry.active = active;
        }
    }

    fn clear(&mut self, view_ptr: usize) {
        if let Some(entry) = self.views.iter_mut().find(|e| e.view_ptr == view_ptr) {
            entry.captured.clear();
        }
    }

    fn record(&mut self, view_ptr: usize, text: &str) {
        if !is_capture_candidate(text) {
            return;
        }
        if let Some(entry) = self
            .views
            .iter_mut()
            .find(|e| e.view_ptr == view_ptr && e.active)
        {
            entry.captured.push_str(text);
        }
    }

    fn take(&mut self, view_ptr: usize) -> Option<String> {
        let entry = self.views.iter_mut().find(|e| e.view_ptr == view_ptr)?;
        if entry.captured.is_empty() {
            return None;
        }
        Some(core::mem::take(&mut entry.captured))
    }
}

std::thread_local! {
    static STATE: RefCell<HookState> = RefCell::new(HookState::default());
}

fn is_capture_candidate(text: &str) -> bool {
    !text.is_empty() && !text.chars().all(char::is_control)
}

fn extract_ns_text(obj: &AnyObject) -> Option<String> {
    if let Some(attr) = obj.downcast_ref::<NSAttributedString>() {
        Some(attr.string().to_string())
    } else {
        obj.downcast_ref::<NSString>().map(ToString::to_string)
    }
}

unsafe extern "C-unwind" fn mirui_insert_text(
    this: *mut AnyObject,
    cmd: Sel,
    string: *mut AnyObject,
    replacement_range: NSRange,
) {
    if this.is_null() {
        return;
    }
    // SAFETY: AppKit invokes `insertText:replacementRange:` on a live `NSView`
    // (`WinitView`) on the main thread.
    let view_ref = unsafe { &*this };
    let cls_addr = core::ptr::from_ref::<AnyClass>(view_ref.class()) as usize;
    let orig = STATE.with(|state| state.borrow().orig_for_class(cls_addr));

    // Check `hasMarkedText` before invoking `winit`'s original implementation,
    // which drops `insertText:` whenever `hasMarkedText` is false.
    // SAFETY: `WinitView` implements `NSTextInputClient::hasMarkedText` returning `BOOL`.
    let had_marked: bool = unsafe { msg_send![view_ref, hasMarkedText] };

    if let Some(orig_imp) = orig {
        // SAFETY: `orig_imp` is the original Objective-C IMP retrieved from this
        // class's `insertText:replacementRange:` method with matching ABI.
        unsafe { orig_imp(this, cmd, string, replacement_range) };
    }

    if !had_marked && !string.is_null() {
        // SAFETY: AppKit guarantees `string` is a live `NSString` or `NSAttributedString`
        // for the duration of `insertText:replacementRange:`.
        if let Some(text) = extract_ns_text(unsafe { &*string }) {
            let _ = STATE.try_with(|state| {
                if let Ok(mut guard) = state.try_borrow_mut() {
                    guard.record(this as usize, &text);
                }
            });
        }
    }
}

fn ensure_class_hooked(cls: &AnyClass) -> bool {
    let cls_addr = core::ptr::from_ref::<AnyClass>(cls) as usize;
    let already_hooked = STATE.with(|state| state.borrow().orig_for_class(cls_addr).is_some());
    if already_hooked {
        return true;
    }
    let Some(method) = cls.instance_method(sel!(insertText:replacementRange:)) else {
        return false;
    };
    let orig_raw: Imp = method.implementation();
    // SAFETY: `insertText:replacementRange:` on `NSTextInputClient` has Objective-C
    // signature `void (id, SEL, id, NSRange)`, matching `InsertTextFn`.
    let orig_fn: InsertTextFn = unsafe { core::mem::transmute(orig_raw) };
    STATE.with(|state| {
        state.borrow_mut().orig_imps.push((cls_addr, orig_fn));
    });
    // SAFETY: `mirui_insert_text` has the exact `void (id, SEL, id, NSRange)` ABI of
    // `insertText:replacementRange:`, runs on the main thread, and delegates to `orig_fn`.
    let new_imp: Imp =
        unsafe { core::mem::transmute::<InsertTextFn, Imp>(mirui_insert_text as InsertTextFn) };
    // SAFETY: Installed once per Objective-C class on the main thread after saving `orig_fn`.
    let _ = unsafe { method.set_implementation(new_imp) };
    true
}

/// RAII registration of one macOS `winit` `NSView` for capturing non-preedit
/// `insertText:replacementRange:` commits swallowed by `winit 0.30`.
pub(crate) struct ViewHook {
    view_ptr: usize,
}

impl ViewHook {
    pub(crate) fn attach(window: &Window) -> Option<Self> {
        let _mtm = MainThreadMarker::new()?;
        let handle = window.window_handle().ok()?;
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
            return None;
        };
        let ns_view = appkit.ns_view.as_ptr().cast::<AnyObject>();
        if ns_view.is_null() {
            return None;
        }
        // SAFETY: `window` is alive on the main thread and `AppKitWindowHandle::ns_view`
        // points to its live `NSView` (`WinitView`) instance.
        let cls = unsafe { &*ns_view }.class();
        if !ensure_class_hooked(cls) {
            return None;
        }
        let view_ptr = ns_view as usize;
        STATE.with(|state| state.borrow_mut().register_view(view_ptr));
        Some(Self { view_ptr })
    }

    pub(crate) fn set_active(&self, active: bool) {
        let _ = STATE.try_with(|state| {
            if let Ok(mut guard) = state.try_borrow_mut() {
                guard.set_active(self.view_ptr, active);
            }
        });
    }

    pub(crate) fn clear(&self) {
        let _ = STATE.try_with(|state| {
            if let Ok(mut guard) = state.try_borrow_mut() {
                guard.clear(self.view_ptr);
            }
        });
    }

    pub(crate) fn take_captured(&self) -> Option<String> {
        STATE
            .try_with(|state| state.try_borrow_mut().ok()?.take(self.view_ptr))
            .ok()
            .flatten()
    }
}

impl Drop for ViewHook {
    fn drop(&mut self) {
        let _ = STATE.try_with(|state| {
            if let Ok(mut guard) = state.try_borrow_mut() {
                guard.unregister_view(self.view_ptr);
            }
        });
    }
}

#[cfg(test)]
#[path = "../../tests/unit/surface/winit_macos_ime.rs"]
mod tests;
