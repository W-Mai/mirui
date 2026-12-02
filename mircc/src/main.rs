use std::path::{Path, PathBuf};
use std::process::ExitCode;

use mircc::{CompileOptions, check_file, compile_file};
use mirvm::{ModulePackage, inspect_mirx, inspect_mrvm};

fn print_usage() {
    eprintln!(
        "Usage:\n  \
         mircc compile <input.rs> [--out-mirx <file.mirx>] [--out-mrvm <file.mrvm>] [--out-bind <file.bind.rs>] [--name <module>]\n  \
         mircc check <input.rs>\n  \
         mircc inspect <input.mirx|input.mrvm>"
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

fn run_compile(args: &[String]) -> ExitCode {
    let Some(input) = args.first() else {
        eprintln!("mircc compile requires <input.rs>");
        return ExitCode::FAILURE;
    };
    let input_path = Path::new(input);
    let mut out_mirx: Option<PathBuf> = None;
    let mut out_mrvm: Option<PathBuf> = None;
    let mut out_bind: Option<PathBuf> = None;
    let mut module_name: Option<String> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--out-mirx" => {
                i += 1;
                out_mirx = args.get(i).map(PathBuf::from);
            }
            "--out-mrvm" => {
                i += 1;
                out_mrvm = args.get(i).map(PathBuf::from);
            }
            "--out-bind" => {
                i += 1;
                out_bind = args.get(i).map(PathBuf::from);
            }
            "--name" => {
                i += 1;
                module_name = args.get(i).cloned();
            }
            flag => {
                eprintln!("unknown option `{flag}`");
                return ExitCode::FAILURE;
            }
        }
        i += 1;
    }

    let stem = input_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("module");
    let mirx_path = out_mirx.unwrap_or_else(|| input_path.with_extension("mirx"));
    let bind_path = out_bind.unwrap_or_else(|| {
        let mut p = input_path.to_path_buf();
        p.set_file_name(format!("{stem}.bind.rs"));
        p
    });

    let opts = CompileOptions {
        module_name,
        ..CompileOptions::default()
    };
    match compile_file(input_path, &opts) {
        Ok(output) => {
            if let Some(mrvm_path) = &out_mrvm {
                if let Some(parent) = mrvm_path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    let _ = std::fs::create_dir_all(parent);
                }
                if let Err(err) = std::fs::write(mrvm_path, &output.mrvm_bytes) {
                    eprintln!("failed to write {}: {err}", mrvm_path.display());
                    return ExitCode::FAILURE;
                }
            }
            let mirx_bytes = match ModulePackage::new(output.mrvm_bytes).encode_mirx() {
                Ok(bytes) => bytes,
                Err(err) => {
                    eprintln!("failed to package MIRX: {err}");
                    return ExitCode::FAILURE;
                }
            };
            if let Some(parent) = mirx_path.parent()
                && !parent.as_os_str().is_empty()
            {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Err(err) = std::fs::write(&mirx_path, &mirx_bytes) {
                eprintln!("failed to write {}: {err}", mirx_path.display());
                return ExitCode::FAILURE;
            }
            if let Some(parent) = bind_path.parent()
                && !parent.as_os_str().is_empty()
            {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Err(err) = std::fs::write(&bind_path, &output.bind_rs) {
                eprintln!("failed to write {}: {err}", bind_path.display());
                return ExitCode::FAILURE;
            }
            println!(
                "compiled {} -> {} ({} B) + {} ({} fns, {} blueprints)",
                input_path.display(),
                mirx_path.display(),
                mirx_bytes.len(),
                bind_path.display(),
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
    let Some(input) = args.first() else {
        eprintln!("mircc check requires <input.rs>");
        return ExitCode::FAILURE;
    };
    match check_file(Path::new(input)) {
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

fn run_inspect(args: &[String]) -> ExitCode {
    let Some(input) = args.first() else {
        eprintln!("mircc inspect requires <input.mirx|input.mrvm>");
        return ExitCode::FAILURE;
    };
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
            println!("Capabilities    : 0x{:08x}", report.capabilities.0);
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
