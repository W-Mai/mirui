use std::path::{Path, PathBuf};
use std::process::ExitCode;

use mircc::Compiler;
use mirvm::{CapabilityMask, ModulePackage, inspect_mirx, inspect_mrvm};

fn print_usage() {
    eprintln!(
        "Usage:\n  \
         mircc compile <input.rs> [--out-mirx <file.mirx>] [--out-mrvm <file.mrvm>] [--out-bind <file.bind.rs>] [--no-bind] [--name <module>]\n  \
         mircc check <input.rs>\n  \
         mircc inspect <input.mirx|input.mrvm>\n  \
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
        "compile" => run_compile(&args[1..]),
        "check" => run_check(&args[1..]),
        "inspect" => run_inspect(&args[1..]),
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
    let mut module_name: Option<String> = None;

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
            "--name" => match take_flag_value(args, &mut i, flag) {
                Ok(v) => module_name = Some(v.to_string()),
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

    let mut compiler = Compiler::new();
    if let Some(name) = module_name {
        compiler = compiler.with_module_name(name);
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

fn run_check(args: &[String]) -> ExitCode {
    if args.len() != 1 || args[0].starts_with('-') {
        eprintln!("mircc check requires exactly one <input.rs>");
        return ExitCode::FAILURE;
    }
    match Compiler::new().check_file(&args[0]) {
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

fn run_inspect(args: &[String]) -> ExitCode {
    if args.len() != 1 || args[0].starts_with('-') {
        eprintln!("mircc inspect requires exactly one <input.mirx|input.mrvm>");
        return ExitCode::FAILURE;
    }
    let input = &args[0];
    let bytes = match std::fs::read(input) {
        Ok(b) => b,
        Err(err) => {
            eprintln!("failed to read `{input}`: {err}");
            return ExitCode::FAILURE;
        }
    };
    let report = if bytes.starts_with(b"MRVM") {
        inspect_mrvm(&bytes)
    } else {
        inspect_mirx(&bytes)
    };
    match report {
        Ok(report) => {
            if let Some(name) = &report.module_name {
                println!("Module          : {name}");
            }
            println!("MRVM v{}.{}", report.format_major, report.format_minor);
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
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("inspect failed: {err}");
            ExitCode::FAILURE
        }
    }
}
