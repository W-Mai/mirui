//! Live terminal [`Surface`] powered by `crossterm`.
//!
//! Features:
//! - `TuiViewport::Fullscreen` (alternate screen) & `TuiViewport::Inline(NonZeroU16)`
//! - RAII [`TerminalGuard`] + chained panic hook (restores TTY *before* backtrace) +
//!   Unix `SIGTERM` / `SIGTSTP` / `SIGCONT` signal integration + `StderrSink::suppress()`
//! - Shared `Surface::{on_suspend, on_resume}` hooks supporting `App::while_suspended(|| ...)`
//! - DECRQM Mode 2027 grapheme-cluster width probing (`CSI ? 2027 h`)
//! - Kitty Keyboard Protocol (`DISAMBIGUATE_ESCAPE_CODES | REPORT_EVENT_TYPES | REPORT_ALTERNATE_KEYS`)
//! - DECSCUSR cursor shape + hardware cursor IME anchor driven by shared `TextInputState`
//! - OSC 52 clipboard write (with automatic `$TMUX` DCS passthrough)
//! - Dual-track input with 1-slot `peeked` lookahead & context-aware grapheme coalescing

use alloc::string::String;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use core::time::Duration;
use std::io::{self, Write};
#[cfg(unix)]
use std::sync::Mutex;
use std::sync::Once;
use std::time::Instant;

use crossterm::event::{
    DisableBracketedPaste, DisableFocusChange, DisableMouseCapture, EnableBracketedPaste,
    EnableFocusChange, EnableMouseCapture, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use crossterm::terminal::{self, EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::{execute, queue};

use crate::core::log::sinks::stderr::{StderrSink, StderrSuppressGuard};
use crate::render::RenderError;
use crate::render::backends::tui::TuiRendererFactory;
use crate::render::factory::DefaultRenderer;
use crate::render::texture::ColorFormat;
use crate::surface::{
    BackbufferPersistence, DisplayInfo, HostCapabilities, InputEvent, RedrawStrategy, Surface,
};
use crate::types::{Fixed, PhysicalRect};
use crate::ui::clipboard::{
    ClipboardData, ClipboardDispatch, ClipboardError, ClipboardRead, ClipboardWrite,
};
use crate::ui::text_input::TextInputState;

use super::ansi_diff::{AnsiDiffEncoder, HardwareCursor};
use super::cell_grid::DoubleCellGrid;
use super::crossterm_input::{CrosstermInputTranslator, LiveCrosstermFeed};
use super::{
    CellGrid, ResolvedTuiColor, TuiGridTarget, TuiOptions, TuiSurfaceAccess, TuiSurfaceBuilder,
    TuiViewport,
};

// Global terminal restoration flags (for chained panic hook and idempotent cleanup).
const FLAG_RAW_MODE: u32 = 1 << 0;
const FLAG_ALT_SCREEN: u32 = 1 << 1;
const FLAG_MOUSE: u32 = 1 << 2;
const FLAG_BRACKETED_PASTE: u32 = 1 << 3;
const FLAG_FOCUS_CHANGE: u32 = 1 << 4;
const FLAG_KITTY_KB: u32 = 1 << 5;
const FLAG_MODE_2027: u32 = 1 << 6;

static ACTIVE_TTY_FLAGS: AtomicU32 = AtomicU32::new(0);
static ACTIVE_INLINE_END_ROW: AtomicU32 = AtomicU32::new(0);
static PANIC_HOOK_ONCE: Once = Once::new();

#[cfg(unix)]
static SIGNAL_QUIT: AtomicBool = AtomicBool::new(false);
#[cfg(unix)]
static SIGNAL_SUSPEND: AtomicBool = AtomicBool::new(false);
#[cfg(unix)]
static SIGNAL_RESUME: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
struct SavedUnixSignals {
    sigterm: libc::sigaction,
    sigint: libc::sigaction,
    sigtstp: libc::sigaction,
    sigcont: libc::sigaction,
}

#[cfg(unix)]
// SAFETY: `libc::sigaction` is plain C POD metadata restored only while holding `SAVED_SIGNALS`.
unsafe impl Send for SavedUnixSignals {}

#[cfg(unix)]
static SAVED_SIGNALS: Mutex<Option<SavedUnixSignals>> = Mutex::new(None);

/// Idempotently restore terminal modes to a clean shell state.
/// Safe to call from `Drop`, `on_suspend`, and the chained panic hook.
pub(crate) fn restore_terminal_best_effort() {
    let flags = ACTIVE_TTY_FLAGS.swap(0, Ordering::AcqRel);
    let inline_end_row = ACTIVE_INLINE_END_ROW.swap(0, Ordering::AcqRel);
    if flags == 0 {
        return;
    }
    let mut out = io::stdout().lock();
    let _ = write_restore_sequences(&mut out, flags, inline_end_row);
    let _ = out.flush();
    if flags & FLAG_RAW_MODE != 0 {
        let _ = terminal::disable_raw_mode();
    }
}

pub(crate) fn write_restore_sequences(
    out: &mut impl Write,
    flags: u32,
    inline_end_row: u32,
) -> io::Result<()> {
    if flags & FLAG_KITTY_KB != 0 {
        let _ = queue!(out, PopKeyboardEnhancementFlags);
    }
    if flags & FLAG_MODE_2027 != 0 {
        let _ = out.write_all(b"\x1b[?2027l");
    }
    if flags & FLAG_FOCUS_CHANGE != 0 {
        let _ = queue!(out, DisableFocusChange);
    }
    if flags & FLAG_BRACKETED_PASTE != 0 {
        let _ = queue!(out, DisableBracketedPaste);
    }
    if flags & FLAG_MOUSE != 0 {
        let _ = queue!(out, DisableMouseCapture);
    }
    // Reset SGR, restore default cursor shape (DECSCUSR 0), and ensure cursor is visible.
    out.write_all(b"\x1b[0m\x1b[0 q\x1b[?25h")?;
    if flags & FLAG_ALT_SCREEN != 0 {
        let _ = queue!(out, LeaveAlternateScreen);
    } else if inline_end_row > 0 {
        write!(out, "\x1b[{inline_end_row};1H\r\n")?;
    } else {
        out.write_all(b"\r\n")?;
    }
    Ok(())
}

fn install_panic_hook_once() {
    PANIC_HOOK_ONCE.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            restore_terminal_best_effort();
            prev(info);
        }));
    });
}

#[cfg(unix)]
extern "C" fn unix_signal_handler(sig: libc::c_int) {
    match sig {
        libc::SIGTERM | libc::SIGINT => SIGNAL_QUIT.store(true, Ordering::Release),
        libc::SIGTSTP => SIGNAL_SUSPEND.store(true, Ordering::Release),
        libc::SIGCONT => SIGNAL_RESUME.store(true, Ordering::Release),
        _ => {}
    }
}

#[cfg(unix)]
fn install_unix_signals() {
    let Ok(mut saved) = SAVED_SIGNALS.lock() else {
        return;
    };
    if saved.is_some() {
        return;
    }
    // SAFETY: `unix_signal_handler` performs only async-signal-safe atomic stores.
    unsafe {
        let mut action: libc::sigaction = core::mem::zeroed();
        action.sa_sigaction = unix_signal_handler as *const () as usize;
        action.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut action.sa_mask);
        let mut prev_term: libc::sigaction = core::mem::zeroed();
        let mut prev_int: libc::sigaction = core::mem::zeroed();
        let mut prev_tstp: libc::sigaction = core::mem::zeroed();
        let mut prev_cont: libc::sigaction = core::mem::zeroed();
        let _ = libc::sigaction(libc::SIGTERM, &action, &mut prev_term);
        let _ = libc::sigaction(libc::SIGINT, &action, &mut prev_int);
        let _ = libc::sigaction(libc::SIGTSTP, &action, &mut prev_tstp);
        let _ = libc::sigaction(libc::SIGCONT, &action, &mut prev_cont);
        *saved = Some(SavedUnixSignals {
            sigterm: prev_term,
            sigint: prev_int,
            sigtstp: prev_tstp,
            sigcont: prev_cont,
        });
    }
}

#[cfg(unix)]
fn restore_unix_signals() {
    let Ok(mut saved) = SAVED_SIGNALS.lock() else {
        return;
    };
    let Some(prev) = saved.take() else {
        return;
    };
    // SAFETY: restoring previously captured `sigaction` structs.
    unsafe {
        let _ = libc::sigaction(libc::SIGTERM, &prev.sigterm, core::ptr::null_mut());
        let _ = libc::sigaction(libc::SIGINT, &prev.sigint, core::ptr::null_mut());
        let _ = libc::sigaction(libc::SIGTSTP, &prev.sigtstp, core::ptr::null_mut());
        let _ = libc::sigaction(libc::SIGCONT, &prev.sigcont, core::ptr::null_mut());
    }
}

#[cfg(unix)]
fn re_raise_sigtstp() {
    // SAFETY: resets SIGTSTP to default kernel stop semantics and raises it so the
    // controlling shell suspends the process cleanly rather than hanging.
    unsafe {
        let mut dfl: libc::sigaction = core::mem::zeroed();
        dfl.sa_sigaction = libc::SIG_DFL;
        libc::sigemptyset(&mut dfl.sa_mask);
        let _ = libc::sigaction(libc::SIGTSTP, &dfl, core::ptr::null_mut());

        let mut set: libc::sigset_t = core::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGTSTP);
        let _ = libc::sigprocmask(libc::SIG_UNBLOCK, &set, core::ptr::null_mut());

        let _ = libc::raise(libc::SIGTSTP);
    }
}

/// Format an OSC 52 clipboard write payload (wrapping in `$TMUX` DCS passthrough when `in_tmux`).
pub(crate) fn encode_osc52_clipboard(utf8: &str, in_tmux: bool) -> Vec<u8> {
    let b64_len = utf8.len().div_ceil(3) * 4;
    let mut seq = Vec::with_capacity(b64_len + 32);
    if in_tmux {
        seq.extend_from_slice(b"\x1bPtmux;\x1b\x1b]52;c;");
        crate::render::backends::tui::image_proto::push_base64(&mut seq, utf8.as_bytes());
        seq.extend_from_slice(b"\x07\x1b\\");
    } else {
        seq.extend_from_slice(b"\x1b]52;c;");
        crate::render::backends::tui::image_proto::push_base64(&mut seq, utf8.as_bytes());
        seq.push(0x07);
    }
    seq
}

/// Minimal zero-dependency RFC 4648 Base64 encoder for OSC 52 payloads.
#[cfg(test)]
pub(crate) fn base64_encode(input: &[u8]) -> String {
    let mut out = Vec::with_capacity(input.len().div_ceil(3) * 4);
    crate::render::backends::tui::image_proto::push_base64(&mut out, input);
    String::from_utf8(out).unwrap_or_default()
}

/// Live terminal protocol toggles configured on [`CrosstermSurfaceBuilder`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LiveTtyConfig {
    viewport: TuiViewport,
    kitty_keyboard: bool,
    mouse: bool,
    bracketed_paste: bool,
    focus_events: bool,
    ctrl_c_quits: bool,
}

impl Default for LiveTtyConfig {
    fn default() -> Self {
        Self {
            viewport: TuiViewport::Fullscreen,
            kitty_keyboard: true,
            mouse: true,
            bracketed_paste: true,
            focus_events: true,
            ctrl_c_quits: true,
        }
    }
}

/// RAII terminal mode & stderr suppression guard.
struct TerminalGuard {
    _stderr_guard: Option<StderrSuppressGuard>,
}

/// Reserve `height` rows starting from `cur_row` without overwriting shell history above
/// `cur_row`, returning the 0-based `row_origin` for the inline viewport.
pub(crate) fn write_inline_enter_sequences(
    out: &mut impl Write,
    cur_row: u16,
    height: u16,
    term_rows: u16,
) -> io::Result<u16> {
    let term_h = term_rows.max(1);
    let h = height.max(1).min(term_h);
    let available_below = term_h.saturating_sub(cur_row);
    if available_below >= h {
        return Ok(cur_row);
    }
    // Emit `h - 1` newlines from column 1 of `cur_row`: the first `(term_h - 1) - cur_row`
    // move down to the bottom row, and the remaining `h - available_below` scroll the terminal
    // upward so lines `< cur_row` stay preserved in scrollback above `term_h - h`.
    out.write_all(b"\r")?;
    for _ in 0..h.saturating_sub(1) {
        out.write_all(b"\r\n")?;
    }
    Ok(term_h.saturating_sub(h))
}

impl TerminalGuard {
    fn enter(cfg: LiveTtyConfig) -> io::Result<(Self, u16)> {
        install_panic_hook_once();
        #[cfg(unix)]
        install_unix_signals();

        terminal::enable_raw_mode()?;
        let mut flags = FLAG_RAW_MODE;
        ACTIVE_TTY_FLAGS.store(flags, Ordering::Release);

        let result = (|| -> io::Result<u16> {
            let mut out = io::stdout().lock();
            let row_origin = match cfg.viewport {
                TuiViewport::Fullscreen => {
                    execute!(out, EnterAlternateScreen)?;
                    flags |= FLAG_ALT_SCREEN;
                    ACTIVE_INLINE_END_ROW.store(0, Ordering::Release);
                    ACTIVE_TTY_FLAGS.store(flags, Ordering::Release);
                    0
                }
                TuiViewport::Inline(height) => {
                    let (_, term_rows) = terminal::size()?;
                    let h = height.get().min(term_rows.max(1));
                    let (_, cur_row) = crossterm::cursor::position().unwrap_or((0, 0));
                    let origin = write_inline_enter_sequences(&mut out, cur_row, h, term_rows)?;
                    out.flush()?;
                    ACTIVE_INLINE_END_ROW
                        .store(u32::from(origin.saturating_add(h)), Ordering::Release);
                    origin
                }
            };

            if cfg.mouse {
                flags |= FLAG_MOUSE;
                ACTIVE_TTY_FLAGS.store(flags, Ordering::Release);
                queue!(out, EnableMouseCapture)?;
            }
            if cfg.bracketed_paste {
                flags |= FLAG_BRACKETED_PASTE;
                ACTIVE_TTY_FLAGS.store(flags, Ordering::Release);
                queue!(out, EnableBracketedPaste)?;
            }
            if cfg.focus_events {
                flags |= FLAG_FOCUS_CHANGE;
                ACTIVE_TTY_FLAGS.store(flags, Ordering::Release);
                queue!(out, EnableFocusChange)?;
            }
            if cfg.kitty_keyboard && terminal_probably_supports_kitty_keyboard() {
                flags |= FLAG_KITTY_KB;
                ACTIVE_TTY_FLAGS.store(flags, Ordering::Release);
                queue!(
                    out,
                    PushKeyboardEnhancementFlags(
                        KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                            | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
                            | KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS,
                    )
                )?;
            }
            // Automatically enable DEC Mode 2027 grapheme-cluster width reporting on terminals
            // known to support it so multi-codepoint emoji clusters stay aligned without drift.
            if terminal_probably_supports_mode_2027() {
                flags |= FLAG_MODE_2027;
                ACTIVE_TTY_FLAGS.store(flags, Ordering::Release);
                out.write_all(b"\x1b[?2027h")?;
            }
            // Hide cursor until a focused editor requests one via `set_text_input`.
            out.write_all(b"\x1b[?25l")?;
            out.flush()?;
            Ok(row_origin)
        })();

        match result {
            Ok(row_origin) => Ok((
                Self {
                    _stderr_guard: Some(StderrSink::suppress()),
                },
                row_origin,
            )),
            Err(err) => {
                restore_terminal_best_effort();
                #[cfg(unix)]
                restore_unix_signals();
                Err(err)
            }
        }
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        restore_terminal_best_effort();
        #[cfg(unix)]
        restore_unix_signals();
    }
}

/// Zero-blocking capability detection for the Kitty Keyboard Protocol.
///
/// `crossterm::terminal::supports_keyboard_enhancement()` sends `CSI ? u` + `CSI c`
/// and blocks for up to 2 seconds on terminals / PTYs / multiplexers that do not reply.
/// Checking standard terminal environment markers avoids any startup stall while enabling
/// full Kitty disambiguation & release/repeat events on modern terminals.
fn terminal_probably_supports_kitty_keyboard() -> bool {
    if std::env::var_os("KITTY_WINDOW_ID").is_some()
        || std::env::var_os("WEZTERM_PANE").is_some()
        || std::env::var_os("GHOSTTY_RESOURCES_DIR").is_some()
    {
        return true;
    }
    if let Ok(prog) = std::env::var("TERM_PROGRAM") {
        let lower = prog.to_ascii_lowercase();
        if lower.contains("kitty")
            || lower.contains("wezterm")
            || lower.contains("ghostty")
            || lower.contains("alacritty")
            || lower.contains("foot")
            || lower.contains("rio")
            || lower.contains("iterm")
        {
            return true;
        }
    }
    if let Ok(term) = std::env::var("TERM") {
        let lower = term.to_ascii_lowercase();
        if lower.contains("kitty") || lower.contains("ghostty") || lower.contains("wezterm") {
            return true;
        }
    }
    false
}

/// Conservative capability detection for DEC Mode 2027 (grapheme-cluster width mode).
/// Terminals without Mode 2027 remain fully protected by `AnsiDiffEncoder`'s Column-Drift Firewall.
fn terminal_probably_supports_mode_2027() -> bool {
    if std::env::var_os("KITTY_WINDOW_ID").is_some()
        || std::env::var_os("WEZTERM_PANE").is_some()
        || std::env::var_os("GHOSTTY_RESOURCES_DIR").is_some()
    {
        return true;
    }
    if let Ok(prog) = std::env::var("TERM_PROGRAM") {
        let lower = prog.to_ascii_lowercase();
        if lower.contains("ghostty")
            || lower.contains("wezterm")
            || lower.contains("kitty")
            || lower.contains("contour")
            || lower.contains("foot")
        {
            return true;
        }
    }
    false
}

/// Zero-blocking capability detection for Kitty Graphics Protocol (`ESC _ G`).
pub(crate) fn terminal_probably_supports_kitty_graphics() -> bool {
    if std::env::var_os("KITTY_WINDOW_ID").is_some()
        || std::env::var_os("GHOSTTY_RESOURCES_DIR").is_some()
        || std::env::var_os("WEZTERM_PANE").is_some()
    {
        return true;
    }
    if let Ok(prog) = std::env::var("TERM_PROGRAM") {
        let lower = prog.to_ascii_lowercase();
        if lower.contains("kitty") || lower.contains("ghostty") || lower.contains("wezterm") {
            return true;
        }
    }
    false
}

/// Zero-blocking capability detection for DEC Sixel graphics (`ESC P q`).
pub(crate) fn terminal_probably_supports_sixel() -> bool {
    if std::env::var_os("WEZTERM_PANE").is_some() {
        return true;
    }
    if let Ok(prog) = std::env::var("TERM_PROGRAM") {
        let lower = prog.to_ascii_lowercase();
        if lower.contains("wezterm")
            || lower.contains("foot")
            || lower.contains("mintty")
            || lower.contains("contour")
            || lower.contains("iterm")
        {
            return true;
        }
    }
    if let Ok(term) = std::env::var("TERM") {
        let lower = term.to_ascii_lowercase();
        if lower.contains("sixel") || lower.contains("mlterm") || lower.contains("yaft") {
            return true;
        }
    }
    false
}

/// Compute wrapped terminal rows consumed by `line` at width `term_cols`, skipping
/// ANSI CSI/OSC escape sequences and accounting for embedded newlines.
fn visual_rows_for_line(line: &str, term_cols: u16) -> u32 {
    let cols = u32::from(term_cols.max(1));
    let mut total = 0u32;
    for raw_seg in line.split('\n') {
        let seg = raw_seg.strip_suffix('\r').unwrap_or(raw_seg);
        let bytes = seg.as_bytes();
        let mut i = 0usize;
        let mut width = 0u32;
        while i < bytes.len() {
            if bytes[i] == 0x1b {
                i += 1;
                if i < bytes.len() && bytes[i] == b'[' {
                    // CSI: ESC [ ... final byte 0x40..=0x7E
                    i += 1;
                    while i < bytes.len() && !(0x40..=0x7E).contains(&bytes[i]) {
                        i += 1;
                    }
                    if i < bytes.len() {
                        i += 1;
                    }
                } else if i < bytes.len() && bytes[i] == b']' {
                    // OSC: ESC ] ... BEL or ST (ESC \)
                    i += 1;
                    while i < bytes.len() {
                        if bytes[i] == 0x07 {
                            i += 1;
                            break;
                        }
                        if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                            i += 2;
                            break;
                        }
                        i += 1;
                    }
                }
                continue;
            }
            let start = i;
            while i < bytes.len() && bytes[i] != 0x1b {
                i += 1;
            }
            if let Ok(chunk) = core::str::from_utf8(&bytes[start..i]) {
                for cluster in textflow::unicode::graphemes(chunk) {
                    width = width.saturating_add(u32::from(
                        textflow::unicode::CellWidth::of(cluster.text).cols(),
                    ));
                }
            }
        }
        total = total.saturating_add(width.max(1).div_ceil(cols));
    }
    total.max(1)
}

/// Format ANSI sequences for [`CrosstermSurface::insert_before`], flushing permanent lines into
/// terminal scrollback above the live inline viewport and returning the updated `row_origin`.
pub(crate) fn write_insert_before_sequences(
    out: &mut impl Write,
    row_origin: u16,
    viewport_rows: u16,
    term_cols: u16,
    term_rows: u16,
    lines: &[&str],
) -> io::Result<u16> {
    if lines.is_empty() {
        return Ok(row_origin);
    }
    let term_h = term_rows.max(1);
    let vp_h = viewport_rows.max(1).min(term_h);
    // Position at the first row of the inline viewport, reset SGR, and clear down.
    write!(out, "\x1b[{};1H\x1b[0m\x1b[J", u32::from(row_origin) + 1)?;
    let mut consumed_rows = 0u32;
    for &line in lines {
        consumed_rows = consumed_rows.saturating_add(visual_rows_for_line(line, term_cols));
        out.write_all(line.as_bytes())?;
        out.write_all(b"\x1b[K\r\n")?;
    }
    // Advance downward to ensure `vp_h` live rows remain reserved below the flushed history.
    let after_lines = u32::from(row_origin).saturating_add(consumed_rows);
    let max_origin = u32::from(term_h.saturating_sub(vp_h));
    let new_origin = after_lines.min(max_origin) as u16;
    if after_lines > max_origin {
        // After writing `lines` with trailing `\r\n`, the last flushed line sits at
        // `end_row - 1` and the cursor sits on blank `end_row`. Reaching the bottom row
        // (`(term_h - 1) - end_row`) plus scrolling the last line up to `max_origin - 1`
        // (`end_row - max_origin`) always telescopes cleanly to `vp_h - 1` newlines.
        let extra = vp_h.saturating_sub(1);
        for _ in 0..extra {
            out.write_all(b"\r\n")?;
        }
    }
    Ok(new_origin)
}

/// Format ANSI sequences for [`CrosstermSurface::resize_inline`], returning the updated `row_origin`.
pub(crate) fn write_resize_inline_sequences(
    out: &mut impl Write,
    row_origin: u16,
    old_rows: u16,
    new_rows: u16,
    term_rows: u16,
) -> io::Result<u16> {
    let term_h = term_rows.max(1);
    let new_h = new_rows.max(1).min(term_h);
    if new_h > old_rows {
        let needed_end = u32::from(row_origin) + u32::from(new_h);
        if needed_end > u32::from(term_h) {
            let scroll = needed_end - u32::from(term_h);
            write!(out, "\x1b[{term_h};1H\x1b[0m")?;
            for _ in 0..scroll {
                out.write_all(b"\r\n")?;
            }
            return Ok(term_h.saturating_sub(new_h));
        }
        Ok(row_origin)
    } else if new_h < old_rows {
        // Clear freed trailing rows so shrinking leaves no stale artifacts beneath the inline region.
        let clear_start = row_origin.saturating_add(new_h);
        let clear_end = row_origin.saturating_add(old_rows).min(term_h);
        out.write_all(b"\x1b[0m")?;
        for r in clear_start..clear_end {
            write!(out, "\x1b[{};1H\x1b[2K", u32::from(r) + 1)?;
        }
        Ok(row_origin)
    } else {
        Ok(row_origin)
    }
}

/// Chainable builder for [`CrosstermSurface`].
///
/// Implements [`TuiSurfaceBuilder`] for shared TUI options (`.metrics`, `.color`,
/// `.graphics`, `.fallback`, `.ambiguous_width`, `.merge_borders`, `.tui`), plus
/// live terminal protocol knobs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[must_use = "call open() to attach to the live terminal"]
pub struct CrosstermSurfaceBuilder {
    options: TuiOptions,
    tty: LiveTtyConfig,
}

/// Gracefully downgrade inline image protocols to `HalfBlock` on terminals that do not
/// advertise Kitty Graphics or DEC Sixel support.
fn resolve_live_graphics(requested: super::TuiGraphics) -> super::TuiGraphics {
    match requested {
        super::TuiGraphics::Kitty if !terminal_probably_supports_kitty_graphics() => {
            super::TuiGraphics::HalfBlock
        }
        super::TuiGraphics::Sixel if !terminal_probably_supports_sixel() => {
            super::TuiGraphics::HalfBlock
        }
        other => other,
    }
}

impl CrosstermSurfaceBuilder {
    /// Select [`TuiViewport::Fullscreen`] (alternate screen) or [`TuiViewport::inline`].
    pub const fn viewport(mut self, viewport: TuiViewport) -> Self {
        self.tty.viewport = viewport;
        self
    }

    /// Enable or disable Kitty Keyboard Protocol negotiation (default: `true`).
    pub const fn kitty_keyboard(mut self, enabled: bool) -> Self {
        self.tty.kitty_keyboard = enabled;
        self
    }

    /// Enable or disable SGR mouse click, drag, and wheel capture (default: `true`).
    pub const fn mouse(mut self, enabled: bool) -> Self {
        self.tty.mouse = enabled;
        self
    }

    /// Enable or disable bracketed paste (default: `true`).
    pub const fn bracketed_paste(mut self, enabled: bool) -> Self {
        self.tty.bracketed_paste = enabled;
        self
    }

    /// Enable or disable terminal focus gain/loss notifications (default: `true`).
    pub const fn focus_events(mut self, enabled: bool) -> Self {
        self.tty.focus_events = enabled;
        self
    }

    /// When `true` (default), `Ctrl+C` emits [`InputEvent::Quit`]. Set `false` to forward
    /// `Ctrl+C` as an ordinary `Key` event (e.g. for editors or embedded shells).
    pub const fn ctrl_c_quits(mut self, enabled: bool) -> Self {
        self.tty.ctrl_c_quits = enabled;
        self
    }

    /// Attach to the current terminal, entering raw mode and configured terminal protocols.
    pub fn open(self) -> io::Result<CrosstermSurface> {
        let (term_cols, term_rows) = terminal::size()?;
        let (guard, row_origin) = TerminalGuard::enter(self.tty)?;
        let rows = match self.tty.viewport {
            TuiViewport::Fullscreen => term_rows.max(1),
            TuiViewport::Inline(h) => h.get().min(term_rows.max(1)),
        };
        let cols = term_cols.max(1);
        let color_tier = self.options.color.resolve();
        let in_tmux = std::env::var_os("TMUX").is_some_and(|v| !v.is_empty());
        let detected_cell_aspect = probe_terminal_cell_aspect();
        let detected_color_scheme = probe_terminal_color_scheme(in_tmux);

        let mut options = self.options;
        options.graphics = resolve_live_graphics(options.graphics);

        let mut translator =
            CrosstermInputTranslator::new(self.options.metrics, self.tty.ctrl_c_quits, row_origin);
        if matches!(self.tty.viewport, TuiViewport::Inline(_)) {
            translator.set_inline_region(row_origin, Some(rows));
        }

        Ok(CrosstermSurface {
            grid: DoubleCellGrid::new(cols, rows),
            options,
            tty: self.tty,
            color_tier,
            detected_cell_aspect,
            detected_color_scheme,
            last_term_size: (term_cols, term_rows),
            row_origin,
            in_tmux,
            encoder: AnsiDiffEncoder::new(),
            translator,
            cursor: None,
            cursor_dirty: false,
            local_clipboard: None,
            dirty_resize: false,
            first_poll_of_frame: true,
            frame_events_dispatched: 0,
            frame_poll_start: None,
            last_size_poll: Instant::now(),
            idle_frames: 0,
            guard: Some(guard),
        })
    }
}

impl TuiSurfaceBuilder for CrosstermSurfaceBuilder {
    fn tui_options_mut(&mut self) -> &mut TuiOptions {
        &mut self.options
    }
}

/// Convert a Unix `TIOCGWINSZ` `(cols, rows, xpixel, ypixel)` measurement into a logical cell
/// pixel aspect ratio (`cell_w_px / cell_h_px`), falling back to `Fixed::HALF` (`0.5`) when
/// pixel dimensions are unavailable or outside the plausible monospace range `[0.30, 0.85]`.
pub(crate) fn cell_aspect_from_winsize(cols: u16, rows: u16, xpixel: u16, ypixel: u16) -> Fixed {
    if cols > 0 && rows > 0 && xpixel > 0 && ypixel > 0 {
        let ratio = (f64::from(xpixel) * f64::from(rows)) / (f64::from(ypixel) * f64::from(cols));
        if (0.30..=0.85).contains(&ratio) {
            return Fixed::from_f32(ratio as f32);
        }
    }
    Fixed::HALF
}

/// Probe the live terminal cell pixel aspect ratio (`cell_w_px / cell_h_px`) via `TIOCGWINSZ`
/// without blocking or emitting escape sequences.
///
/// Falls back to `Fixed::HALF` (`0.5`, standard 1:2 terminal cell) when the PTY does not report
/// pixel dimensions or reports an implausible ratio outside `[0.30, 0.85]`.
fn probe_terminal_cell_aspect() -> Fixed {
    #[cfg(unix)]
    {
        // SAFETY: `ioctl(STDOUT_FILENO, TIOCGWINSZ, &mut ws)` only writes into `ws`.
        let mut ws: libc::winsize = unsafe { core::mem::zeroed() };
        let rc = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) };
        if rc == 0 {
            return cell_aspect_from_winsize(ws.ws_col, ws.ws_row, ws.ws_xpixel, ws.ws_ypixel);
        }
    }
    Fixed::HALF
}

/// Parse an XTerm OSC 11 background-color response (`ESC ] 11 ; rgb:r/g/b ST|BEL`)
/// into [`crate::ui::ColorScheme`]. Supports 1- to 4-digit hex channels per `XParseColor`.
pub(crate) fn parse_osc11_color_scheme(buf: &[u8]) -> Option<crate::ui::ColorScheme> {
    const PREFIX: &[u8] = b"\x1b]11;rgb:";
    let start = buf.windows(PREFIX.len()).position(|w| w == PREFIX)? + PREFIX.len();
    let tail = &buf[start..];
    let end = tail
        .iter()
        .position(|&b| b == 0x07 || b == 0x1b)
        .unwrap_or(tail.len());
    let payload = core::str::from_utf8(&tail[..end]).ok()?;
    let mut parts = payload.split('/');
    let parse_chan = |s: &str| -> Option<u8> {
        let len = s.len();
        if !(1..=4).contains(&len) {
            return None;
        }
        let val = u16::from_str_radix(s, 16).ok()?;
        Some(match len {
            1 => (val as u8).saturating_mul(17),
            2 => val as u8,
            3 => (val >> 4) as u8,
            4 => (val >> 8) as u8,
            _ => unreachable!(),
        })
    };
    let r = parse_chan(parts.next()?)?;
    let g = parse_chan(parts.next()?)?;
    let b = parse_chan(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    let luma = (r as u32) * 299 + (g as u32) * 587 + (b as u32) * 114;
    Some(if luma > 128_000 {
        crate::ui::ColorScheme::Light
    } else {
        crate::ui::ColorScheme::Dark
    })
}

/// Parse `$COLORFGBG` (e.g. `"15;0"` or `"0;default;15"`) into [`crate::ui::ColorScheme`].
pub(crate) fn parse_colorfgbg_color_scheme(val: &str) -> Option<crate::ui::ColorScheme> {
    let bg = val
        .rsplit(';')
        .find(|part| !part.is_empty())?
        .trim()
        .parse::<u8>()
        .ok()?;
    match bg {
        0..=6 | 8 => Some(crate::ui::ColorScheme::Dark),
        7 | 9..=15 => Some(crate::ui::ColorScheme::Light),
        _ => None,
    }
}

/// Probe the terminal background polarity using a bounded non-stalling OSC 11 + DA1
/// sentinel query (`<= 40 ms`), falling back to `$COLORFGBG` or `None`.
fn probe_terminal_color_scheme(in_tmux: bool) -> Option<crate::ui::ColorScheme> {
    #[cfg(unix)]
    if !in_tmux && std::env::var_os("STY").is_none() {
        // SAFETY: `isatty` queries whether standard file descriptors refer to a TTY.
        let is_tty = unsafe {
            libc::isatty(libc::STDIN_FILENO) != 0 && libc::isatty(libc::STDOUT_FILENO) != 0
        };
        if is_tty {
            let mut out = io::stdout().lock();
            if out.write_all(b"\x1b]11;?\x1b\\\x1b[c").is_ok() && out.flush().is_ok() {
                drop(out);
                let deadline = Instant::now() + Duration::from_millis(40);
                let mut buf = [0u8; 256];
                let mut len = 0usize;
                while len < buf.len() {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    let timeout_ms = remaining.as_millis().clamp(1, 40) as libc::c_int;
                    let mut pfd = libc::pollfd {
                        fd: libc::STDIN_FILENO,
                        events: libc::POLLIN,
                        revents: 0,
                    };
                    // SAFETY: `pfd` points to one valid `pollfd` for the duration of `poll`.
                    let ready = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
                    if ready < 0 && io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                        continue;
                    }
                    if ready <= 0 || (pfd.revents & libc::POLLIN) == 0 {
                        break;
                    }
                    // SAFETY: `buf[len..]` is a valid writable slice of length `buf.len() - len`.
                    let n = unsafe {
                        libc::read(
                            libc::STDIN_FILENO,
                            buf[len..].as_mut_ptr().cast::<libc::c_void>(),
                            buf.len() - len,
                        )
                    };
                    if n < 0 && io::Error::last_os_error().raw_os_error() == Some(libc::EINTR) {
                        continue;
                    }
                    if n <= 0 {
                        break;
                    }
                    len += n as usize;
                    // Stop as soon as the trailing DA1 (`ESC [ ... c`) response completes.
                    if let Some(da_pos) = buf[..len].windows(2).rposition(|w| w == b"\x1b[")
                        && buf[da_pos + 2..len].contains(&b'c')
                    {
                        break;
                    }
                }
                if let Some(scheme) = parse_osc11_color_scheme(&buf[..len]) {
                    return Some(scheme);
                }
            }
        }
    }
    #[cfg(not(unix))]
    let _ = in_tmux;

    std::env::var("COLORFGBG")
        .ok()
        .and_then(|v| parse_colorfgbg_color_scheme(&v))
}

/// Number of consecutive quiet frames (no emitted ANSI diff and no input) before
/// `CrosstermSurface::poll_event` engages its interruptible 16ms idle wait.
///
/// Keeping active animation frames non-blocking lets `App`'s `FpsLimit` (`FramePacing`) hit
/// exact 60/120 FPS cadences without double-sleeping inside `crossterm::event::poll`, while
/// paused or static TUIs settle into ~0% CPU idle polling within two ticks (~33ms).
const IDLE_WAIT_THRESHOLD: u8 = 2;

#[inline]
pub(crate) const fn should_wait_for_idle_input(
    first_poll_of_frame: bool,
    has_guard: bool,
    needs_redraw: bool,
    idle_frames: u8,
) -> bool {
    first_poll_of_frame && has_guard && !needs_redraw && idle_frames >= IDLE_WAIT_THRESHOLD
}

/// Maximum translated input events drained per render tick before yielding so a continuous
/// high-rate stream (e.g. macOS trackpad momentum scroll or mouse drag burst) can never starve
/// frame rendering.
const MAX_EVENTS_PER_FRAME: u16 = 8;

/// Maximum wall time spent draining input inside a single tick before yielding to render.
const MAX_POLL_BUDGET: Duration = Duration::from_millis(4);

#[inline]
pub(crate) fn should_yield_input_budget(events_dispatched: u16, elapsed: Duration) -> bool {
    events_dispatched >= MAX_EVENTS_PER_FRAME
        || (events_dispatched > 0 && elapsed >= MAX_POLL_BUDGET)
}

/// Live terminal [`Surface`] backed by `crossterm`, automatically pairing with
/// [`TuiRendererFactory`] and [`crate::render::font::terminal::TerminalFontProvider`].
pub struct CrosstermSurface {
    grid: DoubleCellGrid,
    options: TuiOptions,
    tty: LiveTtyConfig,
    color_tier: ResolvedTuiColor,
    detected_cell_aspect: Fixed,
    detected_color_scheme: Option<crate::ui::ColorScheme>,
    last_term_size: (u16, u16),
    row_origin: u16,
    in_tmux: bool,
    encoder: AnsiDiffEncoder,
    translator: CrosstermInputTranslator,
    cursor: Option<HardwareCursor>,
    cursor_dirty: bool,
    local_clipboard: Option<String>,
    dirty_resize: bool,
    first_poll_of_frame: bool,
    frame_events_dispatched: u16,
    frame_poll_start: Option<Instant>,
    last_size_poll: Instant,
    idle_frames: u8,
    guard: Option<TerminalGuard>,
}

impl CrosstermSurface {
    /// Open the live terminal with default fullscreen TUI settings.
    pub fn open() -> io::Result<Self> {
        Self::builder().open()
    }

    /// Configure a [`CrosstermSurface`] via [`CrosstermSurfaceBuilder`].
    pub const fn builder() -> CrosstermSurfaceBuilder {
        CrosstermSurfaceBuilder {
            options: TuiOptions::new(),
            tty: LiveTtyConfig {
                viewport: TuiViewport::Fullscreen,
                kitty_keyboard: true,
                mouse: true,
                bracketed_paste: true,
                focus_events: true,
                ctrl_c_quits: true,
            },
        }
    }

    /// Active TUI rendering options.
    #[inline]
    pub const fn options(&self) -> TuiOptions {
        self.options
    }

    /// Switch subcell or inline image graphics mode (`HalfBlock` / `Braille` / `Kitty` / `Sixel` /
    /// `Placeholder` / `Off`) and trigger a full redraw on the next frame.
    ///
    /// Automatically downgrades `Kitty` / `Sixel` to `HalfBlock` on terminals without support.
    pub fn set_graphics(&mut self, mode: super::TuiGraphics) {
        let resolved = resolve_live_graphics(mode);
        if self.options.graphics != resolved {
            self.options.graphics = resolved;
            self.grid.invalidate_front();
            self.idle_frames = 0;
        }
    }

    /// Read-only view of the last committed frame's cell grid.
    #[inline]
    pub const fn grid(&self) -> CellGrid<'_> {
        CellGrid::from_front(&self.grid)
    }

    /// Dynamically adjust the height of a [`TuiViewport::Inline`] viewport at runtime
    /// (e.g., to follow an auto-growing chat prompt or transient picker).
    ///
    /// No-op in [`TuiViewport::Fullscreen`] mode.
    pub fn resize_inline(&mut self, rows: u16) -> io::Result<()> {
        if !matches!(self.tty.viewport, TuiViewport::Inline(_)) {
            return Ok(());
        }
        let requested_rows = rows.max(1);
        let (term_cols, term_rows) = terminal::size()?;
        let new_rows = requested_rows.min(term_rows.max(1));
        let old_rows = self.grid.rows();
        self.tty.viewport = TuiViewport::inline(requested_rows);
        self.last_term_size = (term_cols, term_rows);
        if self.guard.is_some() {
            let mut out = io::stdout().lock();
            self.row_origin = write_resize_inline_sequences(
                &mut out,
                self.row_origin,
                old_rows,
                new_rows,
                term_rows,
            )?;
            out.flush()?;
        }
        self.translator
            .set_inline_region(self.row_origin, Some(new_rows));
        ACTIVE_INLINE_END_ROW.store(
            u32::from(self.row_origin.saturating_add(new_rows)),
            Ordering::Release,
        );
        self.grid.resize(term_cols.max(1), new_rows);
        self.encoder.invalidate_cursor();
        self.dirty_resize = true;
        self.idle_frames = 0;
        Ok(())
    }

    /// Flush permanent completed lines (history, logs, diffs) into the host terminal's
    /// native scrollback buffer **above** the live [`TuiViewport::Inline`] viewport.
    ///
    /// Invalidates the live inline region so the next frame cleanly repaints below the
    /// flushed output. No-op in [`TuiViewport::Fullscreen`] mode.
    pub fn insert_before(&mut self, lines: &[&str]) -> io::Result<()> {
        if lines.is_empty() || !matches!(self.tty.viewport, TuiViewport::Inline(_)) {
            return Ok(());
        }
        let (term_cols, term_rows) = terminal::size()?;
        if self.guard.is_some() {
            let mut out = io::stdout().lock();
            self.row_origin = write_insert_before_sequences(
                &mut out,
                self.row_origin,
                self.grid.rows(),
                term_cols,
                term_rows,
                lines,
            )?;
            out.flush()?;
        }
        self.translator
            .set_inline_region(self.row_origin, Some(self.grid.rows()));
        ACTIVE_INLINE_END_ROW.store(
            u32::from(self.row_origin.saturating_add(self.grid.rows())),
            Ordering::Release,
        );
        self.grid.invalidate_front();
        self.encoder.invalidate_cursor();
        self.dirty_resize = true;
        self.idle_frames = 0;
        Ok(())
    }

    fn refresh_detected_cell_aspect(&mut self) {
        let probed = probe_terminal_cell_aspect();
        if probed != self.detected_cell_aspect {
            self.detected_cell_aspect = probed;
            self.grid.invalidate_front();
        }
    }

    fn apply_resize(&mut self, term_cols: u16, term_rows: u16) {
        let term_changed = self.last_term_size != (term_cols, term_rows);
        self.last_term_size = (term_cols, term_rows);
        if term_changed {
            self.refresh_detected_cell_aspect();
        }
        let cols = term_cols.max(1);
        let rows = match self.tty.viewport {
            TuiViewport::Fullscreen => term_rows.max(1),
            TuiViewport::Inline(h) => h.get().min(term_rows.max(1)),
        };
        let mut origin_changed = false;
        if matches!(self.tty.viewport, TuiViewport::Inline(_)) {
            let clamped_origin = self.row_origin.min(term_rows.saturating_sub(rows));
            if clamped_origin != self.row_origin {
                self.row_origin = clamped_origin;
                origin_changed = true;
            }
            self.translator
                .set_inline_region(self.row_origin, Some(rows));
            ACTIVE_INLINE_END_ROW.store(
                u32::from(self.row_origin.saturating_add(rows)),
                Ordering::Release,
            );
        }
        if cols != self.grid.cols() || rows != self.grid.rows() {
            self.grid.resize(cols, rows);
            self.encoder.invalidate_cursor();
            self.dirty_resize = true;
            self.idle_frames = 0;
        } else if origin_changed {
            self.grid.invalidate_front();
            self.encoder.invalidate_cursor();
            self.dirty_resize = true;
            self.idle_frames = 0;
        }
    }

    fn sync_terminal_size_fallback(&mut self) {
        // `Event::Resize` delivers `SIGWINCH` resizes immediately; throttle the fallback
        // `terminal::size()` probe (which opens `/dev/tty` on Unix) to 4 Hz so steady
        // 60/120 FPS animation loops don't burn syscalls opening `/dev/tty` every frame.
        const FALLBACK_POLL_INTERVAL: Duration = Duration::from_millis(250);
        let now = Instant::now();
        if now.duration_since(self.last_size_poll) < FALLBACK_POLL_INTERVAL {
            return;
        }
        self.last_size_poll = now;
        if let Ok((cols, rows)) = terminal::size() {
            if (cols, rows) != self.last_term_size {
                self.apply_resize(cols, rows);
            }
        }
    }

    #[cfg(unix)]
    fn reenter_after_signal_resume(&mut self) {
        if self.guard.is_none() {
            if let Ok((guard, row_origin)) = TerminalGuard::enter(self.tty) {
                self.guard = Some(guard);
                self.row_origin = row_origin;
                if matches!(self.tty.viewport, TuiViewport::Inline(_)) {
                    self.translator
                        .set_inline_region(row_origin, Some(self.grid.rows()));
                } else {
                    self.translator.set_row_origin(row_origin);
                }
                if let Ok((cols, rows)) = terminal::size() {
                    self.last_term_size = (0, 0);
                    self.last_size_poll = Instant::now();
                    self.apply_resize(cols, rows);
                }
                self.grid.invalidate_front();
                self.encoder.invalidate_cursor();
                self.dirty_resize = true;
            }
        }
    }
}

impl Surface for CrosstermSurface {
    fn display_info(&self) -> DisplayInfo {
        let (w, h) = self
            .options
            .metrics
            .logical_size(self.grid.cols(), self.grid.rows());
        let cell_aspect = self
            .options
            .cell_aspect
            .unwrap_or(self.detected_cell_aspect);
        DisplayInfo::new(w, h, Fixed::ONE, ColorFormat::RGBA8888)
            .with_pixel_aspect(self.options.metrics.logical_pixel_aspect(cell_aspect))
    }

    fn physical_size(&self) -> (u32, u32) {
        let (w, h) = self
            .options
            .metrics
            .logical_size(self.grid.cols(), self.grid.rows());
        (u32::from(w), u32::from(h))
    }

    fn host_capabilities(&self) -> HostCapabilities {
        HostCapabilities {
            headless: false,
            touch_capable: false,
            coarse_pointer: false,
            ..HostCapabilities::default()
        }
    }

    fn color_scheme(&self) -> Option<crate::ui::ColorScheme> {
        self.detected_color_scheme
    }

    fn persistence(&self) -> BackbufferPersistence {
        BackbufferPersistence::Persistent
    }

    fn redraw_strategy(&self) -> RedrawStrategy {
        RedrawStrategy::Adaptive
    }

    fn needs_redraw(&self) -> bool {
        self.dirty_resize || self.grid.force_full_redraw
    }

    fn flush(&mut self, _area: PhysicalRect) -> Result<(), RenderError> {
        Ok(())
    }

    fn end_flush(&mut self) -> Result<(), RenderError> {
        if self.guard.is_none() {
            return Ok(());
        }
        let bytes = self.encoder.encode(
            &self.grid,
            self.color_tier,
            self.options.transparent_bg,
            self.row_origin,
            self.cursor,
        );
        if !bytes.is_empty() {
            let mut out = io::stdout().lock();
            if out.write_all(bytes).and_then(|()| out.flush()).is_err() {
                self.encoder.rollback_last_encode();
                return Err(RenderError::BackendFailure);
            }
            self.idle_frames = 0;
        }
        self.grid.commit();
        self.dirty_resize = false;
        self.cursor_dirty = false;
        Ok(())
    }

    fn poll_event(&mut self) -> Option<InputEvent> {
        #[cfg(unix)]
        {
            if SIGNAL_QUIT.swap(false, Ordering::AcqRel) {
                self.idle_frames = 0;
                return Some(InputEvent::Quit);
            }
            if SIGNAL_SUSPEND.swap(false, Ordering::AcqRel) {
                self.idle_frames = 0;
                let had_guard = self.guard.take().is_some();
                re_raise_sigtstp();
                // Execution resumes here after the shell sends `SIGCONT` (`fg`).
                if had_guard {
                    self.reenter_after_signal_resume();
                }
                SIGNAL_RESUME.store(false, Ordering::Release);
                return Some(InputEvent::AppResume);
            }
            if SIGNAL_RESUME.swap(false, Ordering::AcqRel) {
                self.idle_frames = 0;
                self.reenter_after_signal_resume();
                return Some(InputEvent::AppResume);
            }
        }

        if self.first_poll_of_frame {
            self.frame_events_dispatched = 0;
            self.frame_poll_start = Some(Instant::now());
        }

        // Always drain any already-queued events from the current raw terminal event
        // (e.g. an ASCII keystroke's paired `(Key, TextCommitted)`) before checking the
        // frame input budget so a single user action is never torn across frames.
        if let Some(ev) = self.translator.pop_outbox() {
            self.first_poll_of_frame = false;
            self.frame_events_dispatched = self.frame_events_dispatched.saturating_add(1);
            self.idle_frames = 0;
            return Some(ev);
        }

        if !self.first_poll_of_frame
            && should_yield_input_budget(
                self.frame_events_dispatched,
                self.frame_poll_start
                    .map_or(Duration::ZERO, |t| t.elapsed()),
            )
        {
            // Yield back to `App` so the current frame renders on schedule while keeping
            // `idle_frames = 0` so the next tick immediately drains the remaining events.
            self.first_poll_of_frame = true;
            self.frame_events_dispatched = 0;
            self.frame_poll_start = None;
            self.idle_frames = 0;
            return None;
        }

        let mut feed = LiveCrosstermFeed;
        if let Some(ev) = self.translator.poll_from(&mut feed) {
            if let Some((c, r)) = self.translator.take_resize() {
                self.apply_resize(c, r);
            }
            self.first_poll_of_frame = false;
            self.frame_events_dispatched = self.frame_events_dispatched.saturating_add(1);
            self.idle_frames = 0;
            return Some(ev);
        }
        if let Some((c, r)) = self.translator.take_resize() {
            self.apply_resize(c, r);
            self.first_poll_of_frame = true;
            self.frame_events_dispatched = 0;
            self.frame_poll_start = None;
            self.idle_frames = 0;
            return None;
        }

        if self.guard.is_some() {
            self.sync_terminal_size_fallback();
        }

        // Only engage interruptible 16ms idle wait after consecutive quiet frames so active
        // 60/120 FPS animations are paced exclusively by `FpsLimit` without double-sleeping,
        // while paused/static TUIs drop to ~0% CPU and still wake immediately on input.
        if should_wait_for_idle_input(
            self.first_poll_of_frame,
            self.guard.is_some(),
            self.needs_redraw(),
            self.idle_frames,
        ) {
            if crossterm::event::poll(Duration::from_millis(16)).unwrap_or(false) {
                if let Ok(raw) = crossterm::event::read() {
                    // Start active-drain budget *after* waking from the idle wait so a
                    // quiet-frame wakeup never immediately trips `MAX_POLL_BUDGET`.
                    self.frame_poll_start = Some(Instant::now());
                    self.idle_frames = 0;
                    self.translator.push_event(raw, &mut feed);
                    let mut resized = false;
                    if let Some((c, r)) = self.translator.take_resize() {
                        self.apply_resize(c, r);
                        resized = true;
                    }
                    if let Some(ev) = self.translator.pop_outbox() {
                        self.first_poll_of_frame = false;
                        self.frame_events_dispatched =
                            self.frame_events_dispatched.saturating_add(1);
                        return Some(ev);
                    }
                    if resized {
                        self.first_poll_of_frame = true;
                        self.frame_events_dispatched = 0;
                        self.frame_poll_start = None;
                        return None;
                    }
                }
            }
            self.sync_terminal_size_fallback();
        }
        // End of this tick's drain loop: arm idle tracking for the next tick.
        self.idle_frames = self.idle_frames.saturating_add(1);
        self.first_poll_of_frame = true;
        self.frame_events_dispatched = 0;
        self.frame_poll_start = None;
        None
    }

    fn frame_end(&mut self) -> Result<(), RenderError> {
        self.first_poll_of_frame = true;
        if self.guard.is_some() && self.cursor_dirty {
            let bytes = self
                .encoder
                .encode_cursor_only(self.row_origin, self.cursor);
            if !bytes.is_empty() {
                let mut out = io::stdout().lock();
                if out.write_all(bytes).and_then(|()| out.flush()).is_err() {
                    self.encoder.rollback_last_encode();
                    return Err(RenderError::BackendFailure);
                }
                self.idle_frames = 0;
            }
            self.cursor_dirty = false;
        }
        Ok(())
    }

    fn set_text_input(&mut self, state: Option<TextInputState>) {
        let next = state.and_then(|s| {
            let rect = s.caret?;
            let cw = i32::from(self.options.metrics.cell_width_px());
            let ch = i32::from(self.options.metrics.cell_height_px());
            let col = (rect.x.to_int().max(0) / cw)
                .min(i32::from(self.grid.cols().saturating_sub(1))) as u16;
            let row = (rect.y.to_int().max(0) / ch)
                .min(i32::from(self.grid.rows().saturating_sub(1))) as u16;
            Some(HardwareCursor {
                col,
                row,
                shape: s.cursor_shape,
                blinking: s.blinking,
            })
        });
        if next != self.cursor {
            self.cursor = next;
            self.cursor_dirty = true;
        }
    }

    fn write_clipboard(&mut self, request: ClipboardWrite) -> ClipboardDispatch {
        let result = match request.data().plain_text() {
            Ok(text) => {
                // Keep an in-process fallback buffer so in-app Copy -> Paste works even
                // when the terminal disables OSC 52 readback (most terminals block OSC 52 reads).
                self.local_clipboard = Some(String::from(text));
                if self.guard.is_some() {
                    let seq = encode_osc52_clipboard(text, self.in_tmux);
                    let mut out = io::stdout().lock();
                    out.write_all(&seq)
                        .and_then(|()| out.flush())
                        .map_err(|_| ClipboardError::Platform)
                } else {
                    Ok(())
                }
            }
            Err(err) => Err(err),
        };
        ClipboardDispatch::Complete(request.complete(result))
    }

    fn read_clipboard(&mut self, request: ClipboardRead) -> ClipboardDispatch {
        let result = match self.local_clipboard.as_deref() {
            Some(text) => ClipboardData::text(text),
            None => Err(ClipboardError::Unsupported),
        };
        ClipboardDispatch::Complete(request.complete(result))
    }

    fn on_suspend(&mut self) {
        // Release raw mode, alternate screen, mouse/kitty protocols, signals & stderr suppression.
        self.guard.take();
    }

    fn on_resume(&mut self) {
        if self.guard.is_none() {
            if let Ok((guard, row_origin)) = TerminalGuard::enter(self.tty) {
                self.guard = Some(guard);
                self.row_origin = row_origin;
                if matches!(self.tty.viewport, TuiViewport::Inline(_)) {
                    self.translator
                        .set_inline_region(row_origin, Some(self.grid.rows()));
                } else {
                    self.translator.set_row_origin(row_origin);
                }
                if let Ok((cols, rows)) = terminal::size() {
                    self.last_term_size = (0, 0);
                    self.last_size_poll = Instant::now();
                    self.apply_resize(cols, rows);
                }
                self.grid.invalidate_front();
                self.encoder.invalidate_cursor();
                self.cursor_dirty = true;
            }
        }
    }
}

impl super::sealed::Sealed for CrosstermSurface {}

impl TuiSurfaceAccess for CrosstermSurface {
    #[inline]
    fn tui_options(&self) -> TuiOptions {
        self.options
    }

    #[inline]
    fn cell_grid_target(&mut self) -> TuiGridTarget<'_> {
        TuiGridTarget(&mut self.grid)
    }
}

impl DefaultRenderer for CrosstermSurface {
    type Factory = TuiRendererFactory;

    fn default_renderer(&self) -> Self::Factory {
        TuiRendererFactory::new(self.options)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/surface/tui/crossterm_surface.rs"]
mod tests;
