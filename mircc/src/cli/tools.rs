use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde::Serialize;

use super::inspect::write_report;
use super::{PreviewArgs, has_extension_ci};

pub(super) fn run_fmt(check: bool, stdin: bool, paths: &[PathBuf]) -> ExitCode {
    if stdin {
        let mut source = String::new();
        if let Err(err) = io::stdin().read_to_string(&mut source) {
            eprintln!("stdin: {err}");
            return ExitCode::FAILURE;
        }
        let formatted = mircc::format_ui_macros(&source);
        if check {
            return if source == formatted {
                ExitCode::SUCCESS
            } else {
                eprintln!("<stdin>: not formatted");
                ExitCode::FAILURE
            };
        }
        if let Err(err) = write_report(&formatted) {
            eprintln!("{err}");
            return ExitCode::FAILURE;
        }
        return ExitCode::SUCCESS;
    }

    let mut files = Vec::new();
    for path in paths {
        if path.is_dir() {
            collect_rs_files(path, &mut files);
        } else if has_extension_ci(path, "rs") {
            files.push(path.clone());
        } else {
            eprintln!(
                "error: expected a `.rs` file or directory, got `{}`",
                path.display()
            );
            return ExitCode::FAILURE;
        }
    }
    files.sort();
    files.dedup();
    if files.is_empty() {
        eprintln!("error: no `.rs` files found");
        return ExitCode::FAILURE;
    }

    let mut status = ExitCode::SUCCESS;
    for path in &files {
        let result = std::fs::read_to_string(path).and_then(|source| {
            let formatted = mircc::format_ui_macros(&source);
            if source == formatted {
                Ok(())
            } else if check {
                Err(io::Error::other("not formatted"))
            } else {
                std::fs::write(path, formatted)
            }
        });
        if let Err(error) = result {
            eprintln!("{}: {error}", path.display());
            status = ExitCode::FAILURE;
        }
    }
    status
}

#[derive(Serialize)]
struct PreviewJson<'a> {
    file: &'a str,
    line: u32,
    col: u32,
    fn_name: &'a str,
    name: &'a str,
    width: u16,
    height: u16,
    theme: Option<&'a str>,
    locale: Option<&'a str>,
    install: Option<&'a str>,
    dpr: f32,
    scale_q8: u16,
    radius: u16,
    screen_insets: [u16; 4],
    safe_insets: Option<[u16; 4]>,
    format: Option<&'a str>,
}

/// Disambiguate `mircc preview --device panel.rs` where clap's optional `--device [URI]`
/// consumes a trailing source/asset path when no separate positional `<INPUT>` was given.
pub(super) fn disambiguate_preview_device_and_input(args: &mut PreviewArgs) {
    if args.input.is_some() {
        return;
    }
    let Some(raw) = args.device.as_deref() else {
        return;
    };
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("auto")
        || trimmed.contains("://")
        || trimmed.starts_with("/dev/")
        || trimmed.starts_with("\\\\.\\")
        || (trimmed.len() >= 4
            && trimmed[..3].eq_ignore_ascii_case("COM")
            && trimmed[3..].bytes().all(|b| b.is_ascii_digit()))
    {
        return;
    }
    let path = Path::new(trimmed);
    let looks_like_project_input = path.exists()
        || matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("rs" | "mirx" | "mrvm" | "toml")
        );
    if looks_like_project_input {
        args.input = Some(path.to_path_buf());
        args.device = Some("auto".to_string());
    }
}

pub(super) fn run_preview(mut args: PreviewArgs) -> ExitCode {
    disambiguate_preview_device_and_input(&mut args);
    if args.list {
        let target = args.input.unwrap_or_else(|| PathBuf::from("."));
        return run_preview_list(&target, args.json);
    }

    let mut config = match args.input {
        Some(input) => mircc::preview::PreviewConfig::new(input),
        None if args.device.is_some() || args.bridge.is_some() => {
            mircc::preview::PreviewConfig::live_device(
                args.device.clone().unwrap_or_else(|| "auto".to_string()),
            )
        }
        None => {
            eprintln!(
                "error: missing preview input path (or pass `--device` to mirror live hardware)"
            );
            return ExitCode::FAILURE;
        }
    };

    let has_local_input = !config.input.as_os_str().is_empty();
    config = config
        .with_strict_extensions(args.strict_extensions)
        .with_watch(!args.no_watch && has_local_input)
        .with_hud(!args.no_hud)
        .with_mask_corners(args.mask_corners)
        .with_at_ms(args.at_ms);

    if let Some(format) = args.format {
        config = config.with_format(format);
    }
    if let Some(entry) = args.entry {
        config = config.with_entry(entry);
    }
    if let Some((w, h)) = args.size {
        config = config.with_size(w, h);
    }
    if let Some(scale) = args.scale {
        config = config.with_scale(scale);
    }
    if let Some(dpr_q8) = args.dpr {
        config = config.with_dpr_q8(dpr_q8);
    }
    if let Some(radius) = args.radius {
        config = config.with_screen_radius(radius);
    }
    if let Some(insets) = args.screen_insets {
        config = config.with_screen_insets(insets);
    }
    if let Some(insets) = args.safe_insets {
        config = config.with_safe_insets(insets);
    }
    if let Some(device) = args.device {
        config = config.with_device(device);
    }
    if let Some(bridge) = args.bridge {
        config = config.with_bridge(bridge);
    }
    if let Some(theme) = args.theme {
        config = config.with_theme(theme);
    }
    if let Some(locale) = args.locale {
        config = config.with_locale(locale);
    }
    for font in args.fonts {
        config = config.with_font(font);
    }
    for ext in args.extensions {
        config = config.with_extension(ext);
    }
    if let Some(asset) = args.asset {
        config = config.with_asset(asset);
    }
    if let Some(snapshot) = args.snapshot {
        config = config.with_snapshot(snapshot);
    }
    config.icu_bin = args.icu;
    config.cache_dir = args.cache_dir;
    config.offline = args.offline;

    match mircc::preview::run_preview(config) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("mircc preview: {err}");
            ExitCode::FAILURE
        }
    }
}

#[derive(Serialize)]
struct AssetListJson<'a> {
    index: usize,
    chunk_index: usize,
    kind: &'a str,
    name: &'a str,
    detail: &'a str,
    width: Option<u32>,
    height: Option<u32>,
    frame_count: Option<u32>,
    bytes: usize,
}

fn run_preview_list(target: &Path, as_json: bool) -> ExitCode {
    if !target.exists() {
        eprintln!("error: path `{}` does not exist", target.display());
        return ExitCode::FAILURE;
    }
    if target.is_file() && has_extension_ci(target, "mirx") {
        let bytes = match std::fs::read(target) {
            Ok(b) => b,
            Err(err) => {
                eprintln!("error: failed to read `{}`: {err}", target.display());
                return ExitCode::FAILURE;
            }
        };
        let assets = match mircc::preview::assets::list_mirx_assets(&bytes) {
            Ok(a) => a,
            Err(err) => {
                eprintln!("error: {err}");
                return ExitCode::FAILURE;
            }
        };
        if as_json {
            let items: Vec<AssetListJson<'_>> = assets
                .iter()
                .enumerate()
                .map(|(i, a)| AssetListJson {
                    index: i,
                    chunk_index: a.index,
                    kind: a.kind.label(),
                    name: &a.name,
                    detail: &a.detail,
                    width: a.width,
                    height: a.height,
                    frame_count: a.frame_count,
                    bytes: a.byte_len,
                })
                .collect();
            match serde_json::to_string_pretty(&items) {
                Ok(json) => println!("{json}"),
                Err(err) => {
                    eprintln!("error: failed to serialize assets: {err}");
                    return ExitCode::FAILURE;
                }
            }
        } else if assets.is_empty() {
            println!("No previewable assets found in `{}`.", target.display());
        } else {
            for (i, a) in assets.iter().enumerate() {
                println!(
                    "#{:<3} {:<16} {:<7} {:<20} {} B",
                    i,
                    a.name,
                    a.kind.label(),
                    a.detail,
                    a.byte_len
                );
            }
        }
        return ExitCode::SUCCESS;
    }
    let mut files = Vec::new();
    collect_rs_files(target, &mut files);
    files.sort();

    let mut discovered = Vec::new();
    for path in files {
        let Ok(source) = std::fs::read_to_string(&path) else {
            continue;
        };
        let display = path.display().to_string();
        discovered.extend(mircc::discover_previews_in_str(&display, &source));
    }

    if as_json {
        let items: Vec<PreviewJson<'_>> = discovered
            .iter()
            .map(|item| {
                let effective_q8 = if item.scale_q8 > 0 {
                    item.scale_q8
                } else {
                    256
                };
                PreviewJson {
                    file: &item.file,
                    line: item.line,
                    col: item.col,
                    fn_name: &item.fn_name,
                    name: &item.name,
                    width: item.width,
                    height: item.height,
                    theme: item.theme.as_deref(),
                    locale: item.locale.as_deref(),
                    install: item.install.as_deref(),
                    dpr: f32::from(effective_q8) / 256.0,
                    scale_q8: item.scale_q8,
                    radius: item.screen_radius,
                    screen_insets: item.screen_insets,
                    safe_insets: item.safe_insets,
                    format: item.format.map(|f| f.as_str()),
                }
            })
            .collect();
        match serde_json::to_string(&items) {
            Ok(json) => println!("{json}"),
            Err(err) => {
                eprintln!("error: failed to serialize previews: {err}");
                return ExitCode::FAILURE;
            }
        }
    } else if discovered.is_empty() {
        println!("No #[preview] declarations found.");
    } else {
        for item in &discovered {
            println!(
                "{}:{}:{}  {}  \"{}\"  {}x{}{}{}",
                item.file,
                item.line,
                item.col,
                item.fn_name,
                item.name,
                item.width,
                item.height,
                item.theme
                    .as_deref()
                    .map(|t| format!("  theme={t}"))
                    .unwrap_or_default(),
                item.locale
                    .as_deref()
                    .map(|l| format!("  locale={l}"))
                    .unwrap_or_default(),
            );
        }
    }
    ExitCode::SUCCESS
}

fn collect_rs_files(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_file() {
        out.push(path.to_path_buf());
        return;
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        let child = entry.path();
        if child.is_dir() {
            let skip = child
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| matches!(n, "target" | ".git" | "node_modules"));
            if !skip {
                collect_rs_files(&child, out);
            }
        } else if has_extension_ci(&child, "rs") {
            out.push(child);
        }
    }
}
