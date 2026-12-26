#![cfg(all(any(feature = "linux-fb", feature = "linux-drm"), target_os = "linux"))]

use alloc::collections::VecDeque;
use std::io;
use std::os::fd::AsRawFd;

use evdev::{AttributeSet, Device, KeyCode};

use crate::input::event::input::{InputEvent, KeyModifiers, PointerButton, PointerKind};

pub(super) fn detect_pointer_device() -> Option<alloc::string::String> {
    use alloc::string::String;
    use alloc::string::ToString;
    let mut rel_fallback: Option<String> = None;
    for n in 0..16 {
        let path = alloc::format!("/dev/input/event{n}");
        let Ok(device) = Device::open(&path) else {
            continue;
        };
        let abs = device.supported_absolute_axes();
        let rel = device.supported_relative_axes();
        if abs.is_some_and(|a| {
            a.contains(evdev::AbsoluteAxisCode::ABS_X) && a.contains(evdev::AbsoluteAxisCode::ABS_Y)
        }) {
            return Some(path.to_string());
        }
        if rel_fallback.is_none()
            && rel.is_some_and(|r| {
                r.contains(evdev::RelativeAxisCode::REL_X)
                    && r.contains(evdev::RelativeAxisCode::REL_Y)
            })
        {
            rel_fallback = Some(path.to_string());
        }
    }
    rel_fallback
}

pub(super) fn detect_keyboard_device() -> Option<alloc::string::String> {
    use alloc::string::ToString;
    for n in 0..16 {
        let path = alloc::format!("/dev/input/event{n}");
        let Ok(device) = Device::open(&path) else {
            continue;
        };
        let has_letters = device
            .supported_keys()
            .is_some_and(|k| k.contains(evdev::KeyCode::KEY_A));
        let has_pointer = device
            .supported_absolute_axes()
            .is_some_and(|a| a.contains(evdev::AbsoluteAxisCode::ABS_X))
            || device
                .supported_relative_axes()
                .is_some_and(|r| r.contains(evdev::RelativeAxisCode::REL_X));
        if has_letters && !has_pointer {
            return Some(path.to_string());
        }
    }
    None
}

// `evdev::Device::fetch_events` buffers and stops at EAGAIN, trapping
// queued events; we read from the fd directly to avoid that.
pub(super) struct EvdevInput {
    fd: libc::c_int,
    _device: Device,
    state: PointerState,
    buffer: alloc::vec::Vec<u8>,
    keys: Option<AttributeSet<KeyCode>>,
    keys_dropped: bool,
}

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const EV_REL: u16 = 0x02;
const EV_ABS: u16 = 0x03;
const SYN_REPORT: u16 = 0x00;
const SYN_DROPPED: u16 = 0x03;
const ABS_X: u16 = 0x00;
const ABS_Y: u16 = 0x01;
const ABS_MT_SLOT: u16 = 0x2f;
const ABS_MT_POSITION_X: u16 = 0x35;
const ABS_MT_POSITION_Y: u16 = 0x36;
const ABS_MT_TRACKING_ID: u16 = 0x39;
const REL_X: u16 = 0x00;
const REL_Y: u16 = 0x01;
const REL_HWHEEL: u16 = 0x06;
const REL_WHEEL: u16 = 0x08;
const BTN_LEFT: u16 = 0x110;
const BTN_RIGHT: u16 = 0x111;
const BTN_MIDDLE: u16 = 0x112;
const BTN_TOUCH: u16 = 0x14a;

use crate::surface::input_state::{InputAxis, PointerState};

impl EvdevInput {
    pub(super) fn open_pointer(path: &str, width: u16, height: u16) -> io::Result<Self> {
        let mut device = Self::nonblocking_device(path)?;
        let kind = pointer_kind(&device);
        let abs_info = device.get_abs_state().ok();
        let (abs_min_x, abs_max_x, abs_min_y, abs_max_y) = abs_info
            .as_ref()
            .map(|s| {
                let mt_x = &s[evdev::AbsoluteAxisCode::ABS_MT_POSITION_X.0 as usize];
                let mt_y = &s[evdev::AbsoluteAxisCode::ABS_MT_POSITION_Y.0 as usize];
                let x = &s[evdev::AbsoluteAxisCode::ABS_X.0 as usize];
                let y = &s[evdev::AbsoluteAxisCode::ABS_Y.0 as usize];
                let pick = |mt: &libc::input_absinfo, plain: &libc::input_absinfo| {
                    if mt.maximum > 0 {
                        (mt.minimum, mt.maximum)
                    } else {
                        (plain.minimum, plain.maximum)
                    }
                };
                let (xmin, xmax) = pick(mt_x, x);
                let (ymin, ymax) = pick(mt_y, y);
                (xmin, xmax, ymin, ymax)
            })
            .unwrap_or((0, width as i32, 0, height as i32));
        device.grab().ok();
        let fd = device.as_raw_fd();
        Ok(Self {
            fd,
            keys: device.get_key_state().ok(),
            keys_dropped: false,
            _device: device,
            state: PointerState::new(
                width, height, abs_min_x, abs_max_x, abs_min_y, abs_max_y, kind,
            ),
            buffer: alloc::vec![0u8; 64 * core::mem::size_of::<libc::input_event>()],
        })
    }

    pub(super) fn open_keyboard(path: &str) -> io::Result<Self> {
        let device = Self::nonblocking_device(path)?;
        let fd = device.as_raw_fd();
        Ok(Self {
            fd,
            keys: device.get_key_state().ok(),
            keys_dropped: false,
            _device: device,
            state: PointerState::new(0, 0, 0, 0, 0, 0, PointerKind::Unknown),
            buffer: alloc::vec![0u8; 64 * core::mem::size_of::<libc::input_event>()],
        })
    }

    fn nonblocking_device(path: &str) -> io::Result<Device> {
        let device = Device::open(path)?;
        let fd = device.as_raw_fd();
        // SAFETY: `fd` owned by `device` for the duration of this fn.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 {
            return Err(io::Error::last_os_error());
        }
        if unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(device)
    }

    pub(super) fn drain_into(&mut self, queue: &mut VecDeque<InputEvent>) {
        let stride = core::mem::size_of::<libc::input_event>();
        loop {
            let n =
                unsafe { libc::read(self.fd, self.buffer.as_mut_ptr().cast(), self.buffer.len()) };
            if n <= 0 {
                return;
            }
            let count = n as usize / stride;
            for i in 0..count {
                // SAFETY: kernel writes `count` complete `input_event`s into `buffer`.
                let raw = unsafe {
                    let ptr = self
                        .buffer
                        .as_ptr()
                        .add(i * stride)
                        .cast::<libc::input_event>();
                    ptr.read_unaligned()
                };
                let axis = match raw.type_ {
                    EV_ABS => match raw.code {
                        ABS_MT_SLOT => Some(InputAxis::Slot(raw.value as u8)),
                        ABS_MT_TRACKING_ID => Some(InputAxis::TrackingId(raw.value)),
                        ABS_X | ABS_MT_POSITION_X => Some(InputAxis::AbsX(raw.value)),
                        ABS_Y | ABS_MT_POSITION_Y => Some(InputAxis::AbsY(raw.value)),
                        _ => None,
                    },
                    EV_REL => match raw.code {
                        REL_X => Some(InputAxis::RelX(raw.value)),
                        REL_Y => Some(InputAxis::RelY(raw.value)),
                        REL_WHEEL => Some(InputAxis::RelWheel(raw.value)),
                        REL_HWHEEL => Some(InputAxis::RelHWheel(raw.value)),
                        _ => None,
                    },
                    EV_KEY => {
                        let pointer_button = match raw.code {
                            BTN_LEFT | BTN_TOUCH => Some(PointerButton::Primary),
                            BTN_RIGHT => Some(PointerButton::Secondary),
                            BTN_MIDDLE => Some(PointerButton::Middle),
                            _ => None,
                        };
                        if let Some(button) = pointer_button {
                            if raw.value == 0 || raw.value == 1 {
                                Some(InputAxis::Button(button, raw.value == 1))
                            } else {
                                None
                            }
                        } else if (0..=2).contains(&raw.value) && !self.keys_dropped {
                            if let Some(keys) = &mut self.keys {
                                if raw.value == 0 {
                                    keys.remove(KeyCode(raw.code));
                                } else {
                                    keys.insert(KeyCode(raw.code));
                                }
                            }
                            queue.push_back(InputEvent::Key {
                                physical: crate::surface::keyboard::from_evdev(raw.code),
                                code: linux_keycode_to_mirui(raw.code),
                                pressed: raw.value != 0,
                                modifiers: self.keys.as_ref().map(key_modifiers),
                                repeat: Some(raw.value == 2),
                            });
                            None
                        } else {
                            None
                        }
                    }
                    EV_SYN if raw.code == SYN_DROPPED => {
                        self.keys = None;
                        self.keys_dropped = true;
                        None
                    }
                    EV_SYN if raw.code == SYN_REPORT => {
                        if self.keys_dropped {
                            self.keys = self._device.get_key_state().ok();
                            self.keys_dropped = false;
                        }
                        Some(InputAxis::Sync)
                    }
                    _ => None,
                };
                if let Some(axis) = axis {
                    self.state.process(axis, queue);
                }
            }
        }
    }
}

fn pointer_kind(device: &Device) -> PointerKind {
    let keys = device.supported_keys();
    if keys.is_some_and(|keys| {
        keys.contains(KeyCode::BTN_TOOL_PEN) || keys.contains(KeyCode::BTN_TOOL_RUBBER)
    }) {
        PointerKind::Pen
    } else if keys.is_some_and(|keys| keys.contains(KeyCode::BTN_TOUCH))
        || device
            .supported_absolute_axes()
            .is_some_and(|axes| axes.contains(evdev::AbsoluteAxisCode::ABS_MT_TRACKING_ID))
    {
        PointerKind::Touch
    } else if keys.is_some_and(|keys| keys.contains(KeyCode::BTN_LEFT))
        && device.supported_relative_axes().is_some_and(|axes| {
            axes.contains(evdev::RelativeAxisCode::REL_X)
                && axes.contains(evdev::RelativeAxisCode::REL_Y)
        })
    {
        PointerKind::Mouse
    } else {
        PointerKind::Unknown
    }
}

fn key_modifiers(keys: &AttributeSet<KeyCode>) -> KeyModifiers {
    KeyModifiers {
        shift: keys.contains(KeyCode::KEY_LEFTSHIFT) || keys.contains(KeyCode::KEY_RIGHTSHIFT),
        control: keys.contains(KeyCode::KEY_LEFTCTRL) || keys.contains(KeyCode::KEY_RIGHTCTRL),
        alt: keys.contains(KeyCode::KEY_LEFTALT) || keys.contains(KeyCode::KEY_RIGHTALT),
        meta: keys.contains(KeyCode::KEY_LEFTMETA) || keys.contains(KeyCode::KEY_RIGHTMETA),
    }
}

fn linux_keycode_to_mirui(code: u16) -> u32 {
    use crate::input::event::input::*;
    match KeyCode(code) {
        KeyCode::KEY_ESC => KEY_ESCAPE,
        KeyCode::KEY_BACKSPACE => KEY_BACKSPACE,
        KeyCode::KEY_TAB => KEY_TAB,
        KeyCode::KEY_ENTER | KeyCode::KEY_KPENTER => KEY_RETURN,
        KeyCode::KEY_LEFT => KEY_LEFT,
        KeyCode::KEY_RIGHT => KEY_RIGHT,
        KeyCode::KEY_HOME => KEY_HOME,
        KeyCode::KEY_END => KEY_END,
        KeyCode::KEY_DELETE => KEY_DELETE,
        KeyCode::KEY_BACK => KEY_BACK,
        _ if crate::surface::keyboard::from_evdev(code).is_some() => KEY_UNKNOWN,
        _ => u32::from(code),
    }
}
