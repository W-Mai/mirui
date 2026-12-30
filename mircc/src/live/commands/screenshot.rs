//! `screenshot` subcommand: zero-copy RLE/raw framebuffer capture to PNG
//! with opt-in `--mask-corners` physical glass aperture masking (default OFF).

use std::path::Path;
use std::time::Duration;

use mirui::render::texture::{ColorFormat, Texture};
use mirui_live::host::{CapturedFramebuffer, DeviceInfo};
use mirui_live::wire::FrameEncoding;
use serde_json::json;

use super::LiveIo;
use crate::live::args::ScreenshotArgs;
use crate::live::session::LiveSession;
use crate::preview::PhysicalDisplaySpec;
use crate::preview::assets::apply_physical_corner_mask_rgba;

pub(crate) fn save_captured_png(
    fb: &CapturedFramebuffer,
    info: &DeviceInfo,
    out: &Path,
    mask_corners: bool,
) -> Result<(), String> {
    if let Some(parent) = out.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create `{}`: {e}", parent.display()))?;
    }
    let mut rgba = fb.rgba.clone();
    if mask_corners {
        let physical = PhysicalDisplaySpec {
            scale_q8: info.scale_q8,
            screen_radius: info.screen_radius,
            screen_insets: info.screen_insets,
            safe_insets: None,
        };
        apply_physical_corner_mask_rgba(&mut rgba, fb.width, fb.height, physical);
    }
    let tex = Texture::new(&mut rgba, fb.width, fb.height, ColorFormat::RGBA8888)
        .map_err(|e| format!("failed to wrap framebuffer texture: {e:?}"))?;
    mirui::preview::save_png(out, &tex)
        .map_err(|e| format!("failed to write PNG `{}`: {e}", out.display()))
}

pub(super) fn run(
    session: &mut dyn LiveSession,
    args: &ScreenshotArgs,
    timeout: Duration,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let encoding = if args.raw {
        FrameEncoding::Raw
    } else {
        FrameEncoding::Rle
    };
    let fb = session.query_framebuffer(encoding, timeout)?;
    let info = session.device_info().clone();
    save_captured_png(&fb, &info, &args.out, args.mask_corners)?;

    let raw_bytes = usize::from(fb.width)
        * usize::from(fb.height)
        * mirui_live::wire::wire_format_bpp(fb.color_format);
    let ratio = if raw_bytes > 0 {
        (fb.wire_bytes as f64 * 100.0) / (raw_bytes as f64)
    } else {
        100.0
    };
    let enc_label = match fb.encoding {
        FrameEncoding::Raw => "raw",
        FrameEncoding::Rle => "rle",
    };

    if as_json {
        writeln!(
            io_ctx.out,
            "{}",
            json!({
                "ok": true,
                "out": args.out.display().to_string(),
                "width": fb.width,
                "height": fb.height,
                "color_format": fb.color_format.label(),
                "encoding": enc_label,
                "wire_bytes": fb.wire_bytes,
                "raw_bytes": raw_bytes,
                "mask_corners": args.mask_corners,
            })
        )
        .map_err(|e| e.to_string())?;
    } else {
        writeln!(
            io_ctx.out,
            "saved {}x{} ({}, {enc_label} {} B / {:.0}% of raw{}) -> {}",
            fb.width,
            fb.height,
            fb.color_format.label(),
            fb.wire_bytes,
            ratio,
            if args.mask_corners { ", masked" } else { "" },
            args.out.display()
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}
