use std::path::{Path, PathBuf};
use std::process::ExitCode;

use mircc::Compiler;
use mircc::pack::{DirectPackRequest, PackOptions, check_manifest, pack_direct, pack_manifest};
use mirvm::ModulePackage;

use super::{CompileArgs, SUBCOMMAND_NAMES, has_extension_ci};
use crate::write_output_file;

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0; b.len() + 1];
    for (i, &ca) in a.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

pub(super) fn suggest_subcommand(path: &Path) -> Option<&'static str> {
    if path.exists() || path.extension().is_some() || path.components().count() != 1 {
        return None;
    }
    let word = path.to_str()?;
    SUBCOMMAND_NAMES
        .iter()
        .copied()
        .filter(|cand| edit_distance(word, cand) <= 2 || cand.starts_with(word))
        .min_by_key(|cand| edit_distance(word, cand))
}

fn resolve_input(raw: &Path) -> Result<(PathBuf, bool), String> {
    if raw.is_dir() {
        let manifest = raw.join("mirvm.toml");
        if manifest.is_file() {
            return Ok((manifest, true));
        }
        return Err(format!("no `mirvm.toml` found in `{}`", raw.display()));
    }
    if !raw.exists()
        && let Some(suggestion) = suggest_subcommand(raw)
    {
        return Err(format!(
            "input `{}` not found (did you mean `mircc {suggestion}`?)",
            raw.display()
        ));
    }
    let is_manifest = has_extension_ci(raw, "toml");
    Ok((raw.to_path_buf(), is_manifest))
}

fn sibling_bind_path(mirx_path: &Path, fallback_stem: &str) -> PathBuf {
    let mut path = mirx_path.to_path_buf();
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(fallback_stem)
        .to_string();
    path.set_file_name(format!("{stem}.bind.rs"));
    path
}

pub(super) fn run_compile(args: CompileArgs) -> ExitCode {
    let raw_input = args
        .input
        .clone()
        .expect("clap ensures INPUT when no subcommand is matched");
    let (input_path, is_manifest) = match resolve_input(&raw_input) {
        Ok(resolved) => resolved,
        Err(msg) => {
            eprintln!("error: {msg}");
            return ExitCode::FAILURE;
        }
    };

    if args.check {
        return run_check_mode(&input_path, is_manifest, &args);
    }

    if is_manifest {
        if args.has_direct_assets() {
            eprintln!(
                "error: `--image`/`--font`/`--vector`/`--frames`/`--audio`/`--i18n` are only valid in direct `<input.rs>` mode; declare assets in `{}`",
                input_path.display()
            );
            return ExitCode::FAILURE;
        }
        if args
            .out
            .as_deref()
            .is_some_and(|p| has_extension_ci(p, "mrvm"))
        {
            eprintln!(
                "error: manifest builds bundle assets into `.mirx`; pass `--mrvm <file.mrvm>` if you also want raw bytecode"
            );
            return ExitCode::FAILURE;
        }
        let opts = PackOptions {
            out_mirx: args.out,
            out_mrvm: args.mrvm,
            out_bind: args.bind,
            no_bind: args.no_bind,
            icu_bin: args.icu,
            cache_dir: args.cache_dir,
            no_cache: args.no_cache,
            offline: args.offline,
            module_name_override: args.name,
            extensions: args.extensions,
            strip_previews: args.strip_previews,
            strip_reflection: args.strip_reflection,
            payload_limits: None,
            default_image_format: None,
        };
        return print_pack_result(&input_path, pack_manifest(&input_path, &opts));
    }

    if args.has_manifest_opts() {
        eprintln!(
            "error: `--icu`/`--cache-dir`/`--no-cache`/`--offline` require a manifest `<mirvm.toml>`"
        );
        return ExitCode::FAILURE;
    }

    if args.has_direct_assets() {
        if args
            .out
            .as_deref()
            .is_some_and(|p| has_extension_ci(p, "mrvm"))
        {
            eprintln!(
                "error: raw `.mrvm` cannot carry bundled assets; output a `.mirx` file with `-o` (and optionally pass `--mrvm <file.mrvm>`)"
            );
            return ExitCode::FAILURE;
        }
        let opts = PackOptions {
            out_mirx: args.out,
            out_mrvm: args.mrvm,
            out_bind: args.bind,
            no_bind: args.no_bind,
            module_name_override: args.name,
            extensions: args.extensions,
            strip_previews: args.strip_previews,
            strip_reflection: args.strip_reflection,
            ..PackOptions::default()
        };
        let req = DirectPackRequest {
            entry: input_path.clone(),
            images: args.images,
            fonts: args.fonts,
            vectors: args.vectors,
            frames: args.frames,
            audio: args.audio,
            i18n: args.i18n,
            options: opts,
        };
        return print_pack_result(&input_path, pack_direct(&req));
    }

    run_direct_compile(&input_path, args)
}

fn run_check_mode(input_path: &Path, is_manifest: bool, args: &CompileArgs) -> ExitCode {
    let result = if is_manifest {
        let opts = PackOptions {
            module_name_override: args.name.clone(),
            extensions: args.extensions.clone(),
            strip_previews: args.strip_previews,
            strip_reflection: args.strip_reflection,
            ..PackOptions::default()
        };
        check_manifest(input_path, &opts).map_err(|err| err.to_string())
    } else {
        let mut compiler = Compiler::new()
            .with_strip_previews(args.strip_previews)
            .with_strip_reflection(args.strip_reflection);
        if let Some(name) = &args.name {
            compiler = compiler.with_module_name(name.clone());
        }
        for path in &args.extensions {
            compiler = match compiler.with_api_file(path) {
                Ok(compiler) => compiler,
                Err(msg) => {
                    eprintln!("error: {msg}");
                    return ExitCode::FAILURE;
                }
            };
        }
        compiler
            .check_file(input_path)
            .map_err(|err| err.to_string())
    };

    match result {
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

fn run_direct_compile(input_path: &Path, args: CompileArgs) -> ExitCode {
    let out_is_mrvm = args
        .out
        .as_deref()
        .is_some_and(|p| has_extension_ci(p, "mrvm"));
    if out_is_mrvm && args.mrvm.is_some() {
        eprintln!("error: `-o <file.mrvm>` cannot be combined with `--mrvm`");
        return ExitCode::FAILURE;
    }

    let (out_mirx, out_mrvm) = if out_is_mrvm {
        (None, args.out)
    } else {
        (args.out, args.mrvm)
    };
    let stem = input_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("module");

    // Default (no explicit output flags): write `<stem>.mirx` + `<stem>.bind.rs` (unless `--no-bind`).
    // `-o <file.mirx>`: write `.mirx` + companion `.bind.rs` (unless `--no-bind`).
    // `-o <file.mrvm>`, `--mrvm <file.mrvm>`, or `--bind <file.bind.rs>` alone: write only requested outputs.
    let explicit_non_mirx_only = out_mirx.is_none() && (out_mrvm.is_some() || args.bind.is_some());
    let mirx_target = if explicit_non_mirx_only {
        None
    } else {
        Some(out_mirx.unwrap_or_else(|| input_path.with_extension("mirx")))
    };
    let bind_target = if args.no_bind {
        None
    } else if let Some(bind_path) = args.bind {
        Some(bind_path)
    } else {
        mirx_target
            .as_deref()
            .map(|mirx_path| sibling_bind_path(mirx_path, stem))
    };

    let mut compiler = Compiler::new()
        .with_strip_previews(args.strip_previews)
        .with_strip_reflection(args.strip_reflection);
    if let Some(name) = args.name {
        compiler = compiler.with_module_name(name);
    }
    for path in &args.extensions {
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

fn print_pack_result(
    input_path: &Path,
    result: Result<mircc::pack::PackOutput, mircc::pack::PackError>,
) -> ExitCode {
    match result {
        Ok(out) => {
            let mut written = vec![format!(
                "{} ({} B)",
                out.out_mirx.display(),
                out.mirx_bytes_len
            )];
            if let Some(mrvm) = &out.out_mrvm {
                written.push(format!("{} ({} B)", mrvm.display(), out.mrvm_bytes_len));
            }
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
