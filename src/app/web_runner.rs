use alloc::rc::Rc;
use core::cell::RefCell;
use wasm_bindgen::{JsCast, JsValue, closure::Closure};

use super::{App, RendererFactory, Surface};

const WINDOW_GESTURE_EVENTS: &[&str] = &["pointerdown", "pointerup", "keydown", "keyup"];

const WINDOW_BOUNDARY_EVENTS: &[&str] = &[
    "pointercancel",
    "copy",
    "cut",
    "paste",
    "beforeinput",
    "input",
    "compositionstart",
    "compositionupdate",
    "compositionend",
    "focusin",
    "focusout",
    "focus",
    "blur",
    "pagehide",
];

const TOUCH_GESTURE_EVENTS: &[&str] = &["touchstart", "touchend"];

const DOCUMENT_EVENTS: &[&str] = &["visibilitychange", "fullscreenchange", "fullscreenerror"];

pub(super) struct InputBoundary {
    window: web_sys::Window,
    document: Option<web_sys::Document>,
    gesture_callback: Closure<dyn Fn(JsValue)>,
    boundary_callback: Closure<dyn Fn(JsValue)>,
    touch_callback: Closure<dyn Fn(JsValue)>,
}

impl InputBoundary {
    pub(super) fn new<B, F>(app: &Rc<RefCell<Option<App<B, F>>>>) -> Self
    where
        B: Surface + 'static,
        F: RendererFactory<B> + 'static,
    {
        let weak_gesture_app = Rc::downgrade(app);
        let gesture_callback = Closure::<dyn Fn(JsValue)>::new(move |_| {
            let Some(app) = weak_gesture_app.upgrade() else {
                return;
            };
            // Focusing the DOM text transport can synchronously dispatch focus events.
            let Ok(mut borrowed) = app.try_borrow_mut() else {
                return;
            };
            if let Some(app) = borrowed.as_mut() {
                app.dispatch_pending_input();
                app.service_user_gesture();
            }
        });
        let weak_boundary_app = Rc::downgrade(app);
        let boundary_callback = Closure::<dyn Fn(JsValue)>::new(move |_| {
            let Some(app) = weak_boundary_app.upgrade() else {
                return;
            };
            let Ok(mut borrowed) = app.try_borrow_mut() else {
                return;
            };
            if let Some(app) = borrowed.as_mut() {
                app.dispatch_pending_input();
            }
        });
        let weak_touch_app = Rc::downgrade(app);
        let touch_callback = Closure::<dyn Fn(JsValue)>::new(move |_| {
            let Some(app) = weak_touch_app.upgrade() else {
                return;
            };
            let Ok(mut borrowed) = app.try_borrow_mut() else {
                return;
            };
            if let Some(app) = borrowed.as_mut() {
                app.dispatch_pending_input();
                app.unlock_plugins_for_gesture();
                app.service_user_gesture();
            }
        });
        let window = web_sys::window().expect("no global window");
        for event in WINDOW_GESTURE_EVENTS {
            window
                .add_event_listener_with_callback(event, gesture_callback.as_ref().unchecked_ref())
                .expect("input gesture boundary listener");
        }
        for event in WINDOW_BOUNDARY_EVENTS {
            window
                .add_event_listener_with_callback(event, boundary_callback.as_ref().unchecked_ref())
                .expect("input boundary listener");
        }
        for event in TOUCH_GESTURE_EVENTS {
            window
                .add_event_listener_with_callback(event, touch_callback.as_ref().unchecked_ref())
                .expect("touch gesture boundary listener");
        }
        let document = window.document();
        if let Some(doc) = &document {
            for event in DOCUMENT_EVENTS {
                doc.add_event_listener_with_callback(
                    event,
                    boundary_callback.as_ref().unchecked_ref(),
                )
                .expect("document input boundary listener");
            }
        }
        Self {
            window,
            document,
            gesture_callback,
            boundary_callback,
            touch_callback,
        }
    }
}

impl Drop for InputBoundary {
    fn drop(&mut self) {
        for event in WINDOW_GESTURE_EVENTS {
            let _ = self.window.remove_event_listener_with_callback(
                event,
                self.gesture_callback.as_ref().unchecked_ref(),
            );
        }
        for event in WINDOW_BOUNDARY_EVENTS {
            let _ = self.window.remove_event_listener_with_callback(
                event,
                self.boundary_callback.as_ref().unchecked_ref(),
            );
        }
        for event in TOUCH_GESTURE_EVENTS {
            let _ = self.window.remove_event_listener_with_callback(
                event,
                self.touch_callback.as_ref().unchecked_ref(),
            );
        }
        if let Some(doc) = &self.document {
            for event in DOCUMENT_EVENTS {
                let _ = doc.remove_event_listener_with_callback(
                    event,
                    self.boundary_callback.as_ref().unchecked_ref(),
                );
            }
        }
    }
}
