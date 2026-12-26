use std::io::{Read, Write};
use std::os::fd::FromRawFd;
use std::os::unix::process::CommandExt;
use std::process::Command;
use std::time::{Duration, Instant};

use mirui::app::App;
use mirui::input::event::input::InputEvent;
use mirui::surface::{
    CrosstermSurface, MemoryTuiSurface, Surface, TuiColor, TuiSurfaceBuilder, TuiViewport,
};
use mirui::ui::widgets::Text;

/// Verify live PTY round-trip of DEC 2026 + SGR + UTF-8 CJK/Emoji ANSI frames over an
/// authentic Unix pseudo-terminal pair (`openpty`), ensuring no corrupted bytes or hangs.
#[test]
fn unix_pty_roundtrips_mirui_tui_ansi_frame_and_cjk_emoji_cleanly() {
    let mut master_fd: libc::c_int = -1;
    let mut slave_fd: libc::c_int = -1;
    // SAFETY: `openpty` writes two valid file descriptors when returning 0.
    let rc = unsafe {
        libc::openpty(
            &mut master_fd,
            &mut slave_fd,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        )
    };
    assert_eq!(rc, 0, "openpty failed");

    // Configure non-blocking read on master end so the test can never deadlock.
    // SAFETY: valid master_fd returned by openpty.
    unsafe {
        let flags = libc::fcntl(master_fd, libc::F_GETFL);
        libc::fcntl(master_fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
    }

    // SAFETY: owned fds transferred to std::fs::File for deterministic RAII close.
    let mut master = unsafe { std::fs::File::from_raw_fd(master_fd) };
    let mut slave = unsafe { std::fs::File::from_raw_fd(slave_fd) };

    // Render a real mirui App frame to ANSI bytes and stream through the PTY slave -> master.
    let mut app = App::new(MemoryTuiSurface::new(40, 4));
    let root = app
        .spawn_root()
        .direction(mirui::ui::layout::FlexDirection::Column)
        .id();
    app.compose(root, |cx| {
        cx.spawn(Text::build("PTY 你好 👍🏽 👨‍👩‍👧‍👦").style(mirui::ui::Style::default()));
    });
    app.render().unwrap();
    let frame = app.backend.ansi_output().to_vec();
    assert!(!frame.is_empty());

    slave.write_all(&frame).unwrap();
    slave.flush().unwrap();

    // Drain bytes arriving on the PTY master side.
    let mut received = Vec::new();
    let mut buf = [0u8; 4096];
    for _ in 0..20 {
        match master.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                received.extend_from_slice(&buf[..n]);
                if received.windows(8).any(|w| w == b"\x1b[?2026l") {
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(e) => panic!("PTY read error: {e}"),
        }
    }

    let text = String::from_utf8_lossy(&received);
    assert!(
        text.contains("PTY") && text.contains("你好") && text.contains("👍🏽") && text.contains("👨‍👩‍👧‍👦"),
        "PTY output missing expected CJK/Emoji payload: {text:?}"
    );
    assert!(
        text.contains("\x1b[?2026h") && text.contains("\x1b[?2026l"),
        "PTY output missing DEC 2026 synchronized output envelope"
    );
    assert_eq!(TuiViewport::inline(0), TuiViewport::inline(1));
}

/// Exercise an authentic `CrosstermSurface` attached to a real controlling Unix PTY
/// (inside a fresh child process with `setsid` + `TIOCSCTTY`), verifying alt-screen enter,
/// live DEC 2026 ANSI frame flush with CJK/Emoji, PTY keyboard input delivery, and RAII
/// terminal restoration (`\x1b[?1049l`) on drop.
#[test]
fn real_crossterm_surface_runs_on_controlling_pty() {
    if std::env::var_os("MIRUI_REAL_PTY_CHILD").is_some() {
        let surface = CrosstermSurface::builder()
            .viewport(TuiViewport::Fullscreen)
            .color(TuiColor::TrueColor)
            .kitty_keyboard(false)
            .mouse(true)
            .open()
            .expect("CrosstermSurface::open on controlling PTY");
        let mut app = App::new(surface);
        let root = app
            .spawn_root()
            .direction(mirui::ui::layout::FlexDirection::Column)
            .id();
        app.compose(root, |cx| {
            cx.spawn(Text::build("LIVE-PTY 你好 👍🏽").style(mirui::ui::Style::default()));
        });
        app.render().expect("live CrosstermSurface render");

        let deadline = Instant::now() + Duration::from_secs(3);
        let mut saw_quit_key = false;
        while Instant::now() < deadline && !saw_quit_key {
            while let Some(ev) = app.backend.poll_event() {
                if matches!(
                    ev,
                    InputEvent::Key {
                        code: 0x71,
                        pressed: true,
                        ..
                    }
                ) {
                    saw_quit_key = true;
                    break;
                }
            }
            if !saw_quit_key {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        assert!(
            saw_quit_key,
            "child CrosstermSurface never received 'q' key over PTY"
        );
        drop(app);
        return;
    }

    let mut master_fd: libc::c_int = -1;
    let mut slave_fd: libc::c_int = -1;
    let mut ws = libc::winsize {
        ws_row: 8,
        ws_col: 48,
        ws_xpixel: 480,
        ws_ypixel: 160,
    };
    // SAFETY: `openpty` initializes both fds and applies `ws` when returning 0.
    let rc = unsafe {
        libc::openpty(
            &mut master_fd,
            &mut slave_fd,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            &mut ws,
        )
    };
    assert_eq!(rc, 0, "openpty failed");

    // SAFETY: valid master_fd returned by openpty.
    unsafe {
        let flags = libc::fcntl(master_fd, libc::F_GETFL);
        libc::fcntl(master_fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
    }

    let exe = std::env::current_exe().expect("current_exe");
    let mut cmd = Command::new(exe);
    cmd.args([
        "--exact",
        "crossterm_pty::real_crossterm_surface_runs_on_controlling_pty",
        "--nocapture",
    ])
    .env("MIRUI_REAL_PTY_CHILD", "1")
    .env("TERM", "xterm-256color")
    .env("COLORTERM", "truecolor");

    // SAFETY: `pre_exec` runs only async-signal-safe syscalls to attach `slave_fd`
    // as the child's controlling TTY and standard I/O descriptors.
    unsafe {
        cmd.pre_exec(move || {
            if libc::setsid() == -1 {
                return Err(std::io::Error::last_os_error());
            }
            #[allow(clippy::useless_conversion)]
            let tiocsctty: libc::c_ulong = libc::TIOCSCTTY.into();
            if libc::ioctl(slave_fd, tiocsctty, 0) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            libc::dup2(slave_fd, 0);
            libc::dup2(slave_fd, 1);
            libc::dup2(slave_fd, 2);
            if slave_fd > 2 {
                libc::close(slave_fd);
            }
            if master_fd > 2 {
                libc::close(master_fd);
            }
            Ok(())
        });
    }

    let mut child = cmd.spawn().expect("spawn PTY child");
    // Close parent's copy of slave_fd so EOF propagates once child exits.
    // SAFETY: slave_fd is an owned fd in the parent process.
    unsafe {
        libc::close(slave_fd);
    }
    // SAFETY: master_fd is owned by the parent process.
    let mut master = unsafe { std::fs::File::from_raw_fd(master_fd) };

    let mut received = Vec::new();
    let mut buf = [0u8; 4096];
    let mut sent_q = false;
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut exit_status = None;

    while Instant::now() < deadline {
        match master.read(&mut buf) {
            Ok(0) => {}
            Ok(n) => {
                received.extend_from_slice(&buf[..n]);
                if !sent_q && received.windows(8).any(|w| w == b"\x1b[?2026l") {
                    master.write_all(b"q").expect("write 'q' to PTY master");
                    let _ = master.flush();
                    sent_q = true;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(_) => {}
        }
        if let Some(status) = child.try_wait().expect("try_wait child") {
            exit_status = Some(status);
            // Drain any trailing restoration sequences flushed right before exit.
            std::thread::sleep(Duration::from_millis(20));
            while let Ok(n) = master.read(&mut buf) {
                if n == 0 {
                    break;
                }
                received.extend_from_slice(&buf[..n]);
            }
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    if exit_status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
        panic!(
            "real CrosstermSurface PTY child timed out; captured output: {:?}",
            String::from_utf8_lossy(&received)
        );
    }

    let status = exit_status.unwrap();
    let text = String::from_utf8_lossy(&received);
    assert!(
        status.success(),
        "real CrosstermSurface PTY child failed ({status:?}); output: {text:?}"
    );
    assert!(
        text.contains("\x1b[?1049h"),
        "expected alt-screen enter sequence from real CrosstermSurface: {text:?}"
    );
    assert!(
        text.contains("LIVE-PTY") && text.contains("你好") && text.contains("👍🏽"),
        "expected rendered CJK/Emoji payload from real CrosstermSurface: {text:?}"
    );
    assert!(
        text.contains("\x1b[?1049l"),
        "expected alt-screen restore sequence on CrosstermSurface drop: {text:?}"
    );
}
