mod api_report;
mod native_profile;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use mircc::Compiler;
use mircc::pack::{DirectPackRequest, PackOptions, pack_direct, pack_manifest};
use mirvm::{CapabilityMask, ModulePackage, inspect_mirx, inspect_mrvm};

fn print_usage() {
    eprintln!(
        "Usage:\n  \
         mircc fmt [--check] <input.rs>...\n  \
         mircc compile <input.rs> [--out-mirx <file.mirx>] [--out-mrvm <file.mrvm>] [--out-bind <file.bind.rs>] [--no-bind] [--strip-previews] [--name <module>] [--extension <api.mrapi>]...\n  \
         mircc pack <mirvm.toml> [--out-mirx <file.mirx>] [--out-bind <file.bind.rs>] [--no-bind] [--name <module>] [--icu <bin>] [--cache-dir <dir>] [--no-cache] [--offline]\n  \
         mircc pack <input.rs> [--image <name>=<file.mirx>]... [--font <name>:<size>=<file.mirx>]... [--vector <name>=<file.mirx>]... [--frames <name>=<file.mirx>]... [--i18n <locale>=<file.toml|json>]... [--out-mirx <file.mirx>] [--out-bind <file.bind.rs>] [--no-bind] [--name <module>]\n  \
         mircc check <input.rs> [--extension <api.mrapi>]...\n  \
         mircc previews <path.rs|dir> [--json]\n  \
         mircc inspect <input.mirx|input.mrvm|api.mrapi>\n  \
         mircc inspect <device.rs> [--extension <api.mrapi>]...\n  \
         mircc native-profile <input.mirx|input.mrvm>... --out <file.rs> [--api <namespace=crate::Manifest>]...\n  \
         mircc --version"
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first().map(String::as_str) else {
        print_usage();
        return ExitCode::FAILURE;
    };

    match cmd {
        "fmt" => run_fmt(&args[1..]),
        "compile" => run_compile(&args[1..]),
        "pack" => run_pack(&args[1..]),
        "check" => run_check(&args[1..]),
        "previews" => run_previews(&args[1..]),
        "inspect" => match run_inspect(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("inspect failed: {err}");
                ExitCode::FAILURE
            }
        },
        "native-profile" => match native_profile::run(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("mircc native-profile: {err}");
                ExitCode::FAILURE
            }
        },
        "-V" | "--version" => {
            println!("mircc {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        "-h" | "--help" => {
            print_usage();
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("unknown subcommand `{other}`");
            print_usage();
            ExitCode::FAILURE
        }
    }
}

fn take_flag_value<'a>(args: &'a [String], idx: &mut usize, flag: &str) -> Result<&'a str, String> {
    *idx += 1;
    let Some(val) = args.get(*idx) else {
        return Err(format!("option `{flag}` requires a value"));
    };
    if val.starts_with("--") {
        return Err(format!("option `{flag}` requires a value, got `{val}`"));
    }
    Ok(val.as_str())
}

fn write_output_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        return Err(format!("failed to create {}: {err}", parent.display()));
    }
    std::fs::write(path, bytes).map_err(|err| format!("failed to write {}: {err}", path.display()))
}

fn run_fmt(args: &[String]) -> ExitCode {
    let check = args.iter().any(|arg| arg == "--check");
    let files = || args.iter().filter(|arg| *arg != "--check");
    if files().next().is_none()
        || files().any(|path| path.starts_with('-') || !path.ends_with(".rs"))
    {
        eprintln!("usage: mircc fmt [--check] <input.rs>...");
        return ExitCode::FAILURE;
    }
    let mut status = ExitCode::SUCCESS;
    for path in files() {
        let result = std::fs::read_to_string(path).and_then(|source| {
            let formatted = mircc::format_ui_macros(&source);
            if source == formatted {
                Ok(())
            } else if check {
                Err(std::io::Error::other("not formatted"))
            } else {
                std::fs::write(path, formatted)
            }
        });
        if let Err(error) = result {
            eprintln!("{path}: {error}");
            status = ExitCode::FAILURE;
        }
    }
    status
}

fn run_compile(args: &[String]) -> ExitCode {
    let Some(input) = args.first() else {
        eprintln!("mircc compile requires <input.rs>");
        return ExitCode::FAILURE;
    };
    if input.starts_with('-') {
        eprintln!("mircc compile requires <input.rs> before options");
        return ExitCode::FAILURE;
    }
    let input_path = Path::new(input);
    let mut out_mirx: Option<PathBuf> = None;
    let mut out_mrvm: Option<PathBuf> = None;
    let mut out_bind: Option<PathBuf> = None;
    let mut no_bind = false;
    let mut strip_previews = false;
    let mut module_name: Option<String> = None;
    let mut extensions: Vec<PathBuf> = Vec::new();

    let mut i = 1;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "--out-mirx" => match take_flag_value(args, &mut i, flag) {
                Ok(v) => out_mirx = Some(PathBuf::from(v)),
                Err(msg) => {
                    eprintln!("error: {msg}");
                    return ExitCode::FAILURE;
                }
            },
            "--out-mrvm" => match take_flag_value(args, &mut i, flag) {
                Ok(v) => out_mrvm = Some(PathBuf::from(v)),
                Err(msg) => {
                    eprintln!("error: {msg}");
                    return ExitCode::FAILURE;
                }
            },
            "--out-bind" => match take_flag_value(args, &mut i, flag) {
                Ok(v) => out_bind = Some(PathBuf::from(v)),
                Err(msg) => {
                    eprintln!("error: {msg}");
                    return ExitCode::FAILURE;
                }
            },
            "--no-bind" => {
                no_bind = true;
            }
            "--strip-previews" => {
                strip_previews = true;
            }
            "--name" => match take_flag_value(args, &mut i, flag) {
                Ok(v) => module_name = Some(v.to_string()),
                Err(msg) => {
                    eprintln!("error: {msg}");
                    return ExitCode::FAILURE;
                }
            },
            "--extension" => match take_flag_value(args, &mut i, flag) {
                Ok(v) => extensions.push(PathBuf::from(v)),
                Err(msg) => {
                    eprintln!("error: {msg}");
                    return ExitCode::FAILURE;
                }
            },
            unknown => {
                eprintln!("unknown option `{unknown}`");
                return ExitCode::FAILURE;
            }
        }
        i += 1;
    }

    if no_bind && out_bind.is_some() {
        eprintln!("error: `--no-bind` cannot be combined with `--out-bind`");
        return ExitCode::FAILURE;
    }

    let explicit_outputs = out_mirx.is_some() || out_mrvm.is_some() || out_bind.is_some();
    let stem = input_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("module");

    // Default behavior (when no explicit `--out-*` flags are provided): emit `.mirx` + `.bind.rs`.
    // When explicit `--out-*` flags ARE provided: emit only the requested outputs.
    let mirx_target = if explicit_outputs {
        out_mirx
    } else {
        Some(input_path.with_extension("mirx"))
    };
    let bind_target = if no_bind {
        None
    } else if explicit_outputs {
        out_bind
    } else {
        let mut p = input_path.to_path_buf();
        p.set_file_name(format!("{stem}.bind.rs"));
        Some(p)
    };

    let mut compiler = Compiler::new().with_strip_previews(strip_previews);
    if let Some(name) = module_name {
        compiler = compiler.with_module_name(name);
    }
    for path in &extensions {
        compiler = match compiler.with_api_file(path) {
            Ok(compiler) => compiler,
            Err(msg) => {
                eprintln!("error: {msg}");
                return ExitCode::FAILURE;
            }
        };
    }

    match compiler.compile_file(input_path) {
        Ok(output) => {
            let mut written: Vec<String> = Vec::new();
            if let Some(mrvm_path) = &out_mrvm {
                if let Err(err) = write_output_file(mrvm_path, &output.mrvm_bytes) {
                    eprintln!("{err}");
                    return ExitCode::FAILURE;
                }
                written.push(format!(
                    "{} ({} B)",
                    mrvm_path.display(),
                    output.mrvm_bytes.len()
                ));
            }
            if let Some(mirx_path) = &mirx_target {
                let mirx_bytes = match ModulePackage::new(output.mrvm_bytes).encode_mirx() {
                    Ok(bytes) => bytes,
                    Err(err) => {
                        eprintln!("failed to package MIRX: {err}");
                        return ExitCode::FAILURE;
                    }
                };
                if let Err(err) = write_output_file(mirx_path, &mirx_bytes) {
                    eprintln!("{err}");
                    return ExitCode::FAILURE;
                }
                written.push(format!("{} ({} B)", mirx_path.display(), mirx_bytes.len()));
            }
            if let Some(bind_path) = &bind_target {
                if let Err(err) = write_output_file(bind_path, output.bind_rs.as_bytes()) {
                    eprintln!("{err}");
                    return ExitCode::FAILURE;
                }
                written.push(bind_path.display().to_string());
            }
            println!(
                "compiled {} -> {} ({} fns, {} blueprints)",
                input_path.display(),
                written.join(" + "),
                output.summary.function_count,
                output.summary.blueprint_count,
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn parse_kv_path(raw: &str, flag: &str) -> Result<(String, PathBuf), String> {
    let Some((key, val)) = raw.split_once('=') else {
        return Err(format!("`{flag}` expects `<name>=<path>`, got `{raw}`"));
    };
    if key.is_empty() || val.is_empty() {
        return Err(format!(
            "`{flag}` expects non-empty `<name>=<path>`, got `{raw}`"
        ));
    }
    Ok((key.to_string(), PathBuf::from(val)))
}

fn parse_font_arg(raw: &str) -> Result<(String, u16, PathBuf), String> {
    let Some((lhs, path)) = raw.split_once('=') else {
        return Err(format!(
            "`--font` expects `<name>:<size>=<file.mirx>`, got `{raw}`"
        ));
    };
    let Some((name, size_str)) = lhs.split_once(':') else {
        return Err(format!(
            "`--font` expects `<name>:<size>=<file.mirx>`, got `{raw}`"
        ));
    };
    let size = size_str
        .parse::<u16>()
        .map_err(|_| format!("`--font` size must be a positive integer, got `{size_str}`"))?;
    if name.is_empty() || size == 0 || path.is_empty() {
        return Err(format!(
            "`--font` expects non-empty `<name>:<size>=<file.mirx>`, got `{raw}`"
        ));
    }
    Ok((name.to_string(), size, PathBuf::from(path)))
}

fn run_pack(args: &[String]) -> ExitCode {
    let Some(input) = args.first() else {
        eprintln!("mircc pack requires <mirvm.toml> or <input.rs>");
        return ExitCode::FAILURE;
    };
    if input.starts_with('-') {
        eprintln!("mircc pack requires <mirvm.toml> or <input.rs> before options");
        return ExitCode::FAILURE;
    }
    let input_path = PathBuf::from(input);
    let is_manifest = input_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("toml"));

    let mut opts = PackOptions::default();
    let mut images: Vec<(String, PathBuf)> = Vec::new();
    let mut fonts: Vec<(String, u16, PathBuf)> = Vec::new();
    let mut frames = Vec::new();
    let mut vectors: Vec<(String, PathBuf)> = Vec::new();
    let mut i18n: Vec<(String, PathBuf)> = Vec::new();

    let mut i = 1;
    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "--out-mirx" => match take_flag_value(args, &mut i, flag) {
                Ok(v) => opts.out_mirx = Some(PathBuf::from(v)),
                Err(msg) => {
                    eprintln!("error: {msg}");
                    return ExitCode::FAILURE;
                }
            },
            "--out-bind" => match take_flag_value(args, &mut i, flag) {
                Ok(v) => opts.out_bind = Some(PathBuf::from(v)),
                Err(msg) => {
                    eprintln!("error: {msg}");
                    return ExitCode::FAILURE;
                }
            },
            "--no-bind" => opts.no_bind = true,
            "--name" => match take_flag_value(args, &mut i, flag) {
                Ok(v) => opts.module_name_override = Some(v.to_string()),
                Err(msg) => {
                    eprintln!("error: {msg}");
                    return ExitCode::FAILURE;
                }
            },
            "--icu" => match take_flag_value(args, &mut i, flag) {
                Ok(v) => opts.icu_bin = Some(PathBuf::from(v)),
                Err(msg) => {
                    eprintln!("error: {msg}");
                    return ExitCode::FAILURE;
                }
            },
            "--cache-dir" => match take_flag_value(args, &mut i, flag) {
                Ok(v) => opts.cache_dir = Some(PathBuf::from(v)),
                Err(msg) => {
                    eprintln!("error: {msg}");
                    return ExitCode::FAILURE;
                }
            },
            "--no-cache" => opts.no_cache = true,
            "--offline" => opts.offline = true,
            "--image" => {
                match take_flag_value(args, &mut i, flag).and_then(|v| parse_kv_path(v, flag)) {
                    Ok(pair) => images.push(pair),
                    Err(msg) => {
                        eprintln!("error: {msg}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            "--vector" => {
                match take_flag_value(args, &mut i, flag).and_then(|v| parse_kv_path(v, flag)) {
                    Ok(pair) => vectors.push(pair),
                    Err(msg) => {
                        eprintln!("error: {msg}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            "--frames" => {
                match take_flag_value(args, &mut i, flag).and_then(|v| parse_kv_path(v, flag)) {
                    Ok(pair) => frames.push(pair),
                    Err(msg) => {
                        eprintln!("error: {msg}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            "--font" => match take_flag_value(args, &mut i, flag).and_then(parse_font_arg) {
                Ok(triple) => fonts.push(triple),
                Err(msg) => {
                    eprintln!("error: {msg}");
                    return ExitCode::FAILURE;
                }
            },
            "--i18n" => {
                match take_flag_value(args, &mut i, flag).and_then(|v| parse_kv_path(v, flag)) {
                    Ok(pair) => i18n.push(pair),
                    Err(msg) => {
                        eprintln!("error: {msg}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            unknown => {
                eprintln!("unknown option `{unknown}`");
                return ExitCode::FAILURE;
            }
        }
        i += 1;
    }

    let result = if is_manifest {
        if !images.is_empty()
            || !fonts.is_empty()
            || !vectors.is_empty()
            || !frames.is_empty()
            || !i18n.is_empty()
        {
            eprintln!(
                "error: `--image`/`--font`/`--vector`/`--frames`/`--i18n` are only valid in direct `<input.rs>` mode; declare assets in `{}`",
                input_path.display()
            );
            return ExitCode::FAILURE;
        }
        pack_manifest(&input_path, &opts)
    } else {
        if opts.icu_bin.is_some() || opts.cache_dir.is_some() || opts.no_cache || opts.offline {
            eprintln!(
                "error: `--icu`/`--cache-dir`/`--no-cache`/`--offline` require a manifest `<mirvm.toml>`"
            );
            return ExitCode::FAILURE;
        }
        pack_direct(&DirectPackRequest {
            entry: input_path.clone(),
            images,
            fonts,
            vectors,
            frames,
            i18n,
            options: opts,
        })
    };

    match result {
        Ok(out) => {
            let mut written = vec![format!(
                "{} ({} B)",
                out.out_mirx.display(),
                out.mirx_bytes_len
            )];
            if let Some(bind) = &out.out_bind {
                written.push(bind.display().to_string());
            }
            println!(
                "packed {} -> {} ({} fns, {} blueprints, {} assets, icu: {} runs / {} cache hits)",
                input_path.display(),
                written.join(" + "),
                out.summary.function_count,
                out.summary.blueprint_count,
                out.asset_count,
                out.icu_invocations,
                out.cache_hits,
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run_check(args: &[String]) -> ExitCode {
    let mut compiler = Compiler::new();
    let mut inputs = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--extension" => {
                let Some(path) = it.next() else {
                    eprintln!("--extension requires a value");
                    return ExitCode::FAILURE;
                };
                compiler = match compiler.with_api_file(PathBuf::from(path)) {
                    Ok(compiler) => compiler,
                    Err(msg) => {
                        eprintln!("error: {msg}");
                        return ExitCode::FAILURE;
                    }
                };
            }
            _ => inputs.push(a.clone()),
        }
    }
    if inputs.len() != 1 || inputs[0].starts_with('-') {
        eprintln!("mircc check requires exactly one <input.rs>");
        return ExitCode::FAILURE;
    }
    match compiler.check_file(&inputs[0]) {
        Ok(summary) => {
            println!(
                "ok: {} ({} files, {} models, {} composes, {} fns, {} B bytecode)",
                summary.module_name,
                summary.source_files.len(),
                summary.models.len(),
                summary.composes.len(),
                summary.function_count,
                summary.mrvm_bytes_len,
            );
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn format_capabilities(mask: CapabilityMask) -> String {
    let mut names = Vec::new();
    if mask.allows(CapabilityMask::UI_TREE) {
        names.push("UI_TREE");
    }
    if mask.allows(CapabilityMask::MODELS) {
        names.push("MODELS");
    }
    if mask.allows(CapabilityMask::HOST_READ) {
        names.push("HOST_READ");
    }
    if mask.allows(CapabilityMask::HOST_WRITE) {
        names.push("HOST_WRITE");
    }
    if mask.allows(CapabilityMask::BUNDLE_ASSETS) {
        names.push("BUNDLE_ASSETS");
    }
    if names.is_empty() {
        format!("0x{:08x} (NONE)", mask.0)
    } else {
        format!("0x{:08x} ({})", mask.0, names.join(" | "))
    }
}

fn write_report(report: &str) -> Result<(), String> {
    use std::io::{self, Write};
    match io::stdout().write_all(report.as_bytes()) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        Err(err) => Err(format!("failed to write report ({err})")),
    }
}

fn run_inspect(args: &[String]) -> Result<(), String> {
    const INPUT: &str =
        "mircc inspect requires exactly one <input.mirx|input.mrvm|api.mrapi|device.rs>";
    let mut input = None;
    let mut extensions = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--extension" => extensions.push(take_flag_value(args, &mut i, "--extension")?),
            flag if flag.starts_with('-') => return Err(format!("unknown option `{flag}`")),
            path if input.is_none() => input = Some(path),
            _ => return Err(INPUT.into()),
        }
        i += 1;
    }
    let input = input.ok_or(INPUT)?;
    let bytes = std::fs::read(input).map_err(|err| format!("failed to read `{input}`: {err}"))?;
    let module = bytes.starts_with(b"MRVM") || bytes.starts_with(b"MIRX");
    let api = bytes.starts_with(b"MIRUIAPI") || (!module && input.ends_with(".mrapi"));
    let profile = !module
        && !api
        && (input.ends_with(".rs") || bytes.starts_with(b"::mirvm::native_profile!"));
    if !profile && !extensions.is_empty() {
        return Err("--extension is only supported for a native profile".into());
    }
    if api || profile {
        let report = if api {
            api_report::inspect(&bytes)
        } else {
            native_profile::inspect(&bytes, &extensions)
        }
        .map_err(|err| format!("{input}: {err}"))?;
        return write_report(&report);
    }
    let report = if bytes.starts_with(b"MRVM") {
        inspect_mrvm(&bytes)
    } else {
        inspect_mirx(&bytes)
    }
    .map_err(|err| err.to_string())?;
    if let Some(name) = &report.module_name {
        println!("Module          : {name}");
    }
    println!("MRVM v{}.{}", report.format_major, report.format_minor);
    println!(
        "Size            : {} B file, {} B MRVM, {} instructions",
        bytes.len(),
        report.module_bytes,
        report.instruction_count
    );
    println!(
        "Sections (B)    : {}",
        report
            .section_bytes
            .iter()
            .map(|(kind, len)| format!("{kind:?}={len}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!("ABI fingerprint : 0x{:016x}", report.abi_fingerprint);
    println!(
        "Capabilities    : {}",
        format_capabilities(report.capabilities)
    );
    println!(
        "Tables          : {} strings, {} consts, {} fns, {} models, {} blueprints, {} assets",
        report.string_count,
        report.const_count,
        report.function_count,
        report.model_count,
        report.blueprint_count,
        report.bundle_asset_count
    );
    println!(
        "Exports ({})    : {}",
        report.export_count,
        report.exports.join(", ")
    );
    Ok(())
}

fn run_previews(args: &[String]) -> ExitCode {
    let mut target: Option<&str> = None;
    let mut as_json = false;
    for arg in args {
        match arg.as_str() {
            "--json" => as_json = true,
            flag if flag.starts_with('-') => {
                eprintln!("unknown option `{flag}`");
                return ExitCode::FAILURE;
            }
            path => {
                if target.replace(path).is_some() {
                    eprintln!("mircc previews accepts a single <path.rs|dir>");
                    return ExitCode::FAILURE;
                }
            }
        }
    }
    let Some(target) = target else {
        eprintln!("mircc previews requires <path.rs|dir>");
        return ExitCode::FAILURE;
    };
    let mut files = Vec::new();
    collect_rs_files(Path::new(target), &mut files);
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
        println!("{}", format_previews_json(&discovered));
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
        } else if child.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(child);
        }
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_opt_str(val: Option<&str>) -> String {
    match val {
        Some(s) => json_escape(s),
        None => "null".to_string(),
    }
}

fn format_previews_json(items: &[mircc::DiscoveredPreview]) -> String {
    use std::fmt::Write as _;
    let mut out = String::from("[");
    for (idx, item) in items.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let _ = write!(
            out,
            "{{\"file\":{},\"line\":{},\"col\":{},\"fn_name\":{},\"name\":{},\"width\":{},\"height\":{},\"theme\":{},\"locale\":{},\"install\":{}}}",
            json_escape(&item.file),
            item.line,
            item.col,
            json_escape(&item.fn_name),
            json_escape(&item.name),
            item.width,
            item.height,
            json_opt_str(item.theme.as_deref()),
            json_opt_str(item.locale.as_deref()),
            json_opt_str(item.install.as_deref()),
        );
    }
    out.push(']');
    out
}
