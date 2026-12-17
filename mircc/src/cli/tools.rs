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
}

pub(super) fn run_preview(args: PreviewArgs) -> ExitCode {
    if args.list {
        let target = args.input.unwrap_or_else(|| PathBuf::from("."));
        return run_preview_list(&target, args.json);
    }

    let Some(input) = args.input else {
        eprintln!("error: missing preview input path");
        return ExitCode::FAILURE;
    };

    let mut config = mircc::preview::PreviewConfig::new(input)
        .with_format(args.format)
        .with_strict_extensions(args.strict_extensions)
        .with_watch(!args.no_watch)
        .with_hud(!args.no_hud)
        .with_at_ms(args.at_ms);

    if let Some(entry) = args.entry {
        config = config.with_entry(entry);
    }
    if let Some((w, h)) = args.size {
        config = config.with_size(w, h);
    }
    if let Some(scale) = args.scale {
        config = config.with_scale(scale);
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

fn run_preview_list(target: &Path, as_json: bool) -> ExitCode {
    if !target.exists() {
        eprintln!("error: path `{}` does not exist", target.display());
        return ExitCode::FAILURE;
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
            .map(|item| PreviewJson {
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
