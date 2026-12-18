mod build;
mod inspect;
mod tools;

use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::builder::styling::{AnsiColor, Effects, Styles};
use clap::{ArgGroup, Args, CommandFactory, Parser, Subcommand, ValueHint};

use crate::native_profile;

const STYLES: Styles = Styles::styled()
    .header(AnsiColor::Green.on_default().effects(Effects::BOLD))
    .usage(AnsiColor::Green.on_default().effects(Effects::BOLD))
    .literal(AnsiColor::Cyan.on_default().effects(Effects::BOLD))
    .placeholder(AnsiColor::Cyan.on_default())
    .valid(AnsiColor::Green.on_default().effects(Effects::BOLD))
    .invalid(AnsiColor::Yellow.on_default().effects(Effects::BOLD))
    .error(AnsiColor::Red.on_default().effects(Effects::BOLD));

pub(super) const SUBCOMMAND_NAMES: &[&str] = &["fmt", "inspect", "link", "preview", "completions"];

/// Rust subset compiler, bundler, and toolchain for mirui dynamic modules (.mirx / .mrvm).
#[derive(Debug, Parser)]
#[command(
    name = "mircc",
    version,
    about,
    styles = STYLES,
    args_conflicts_with_subcommands = true,
    subcommand_negates_reqs = true,
    arg_required_else_help = true,
    after_help = "\
Examples:
  mircc panel.rs                             Compile to .mirx + .bind.rs
  mircc panel.rs -o dist/hud.mirx --no-bind  Custom .mirx path only
  mircc panel.rs -o dist/hud.mrvm            Raw .mrvm bytecode only
  mircc mirvm.toml                           Bundle from manifest (or `mircc .`)
  mircc --check panel.rs -e ext.mrapi        Type-check without writing outputs
  mircc preview panel.rs                     Live local preview with hot reload
  mircc preview panel.rs --snapshot out.png  Headless PNG snapshot (CI / musl)
  mircc preview --list [PATH] [--json]       List #[preview] declarations
  mircc link a.mirx b.mrvm -o device.rs      Generate firmware native_profile!"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    #[command(flatten)]
    compile: CompileArgs,
}

#[derive(Debug, Args)]
#[command(
    group(
        ArgGroup::new("direct_assets")
            .multiple(true)
            .conflicts_with("manifest_opts")
    ),
    group(
        ArgGroup::new("manifest_opts")
            .multiple(true)
            .conflicts_with("direct_assets")
    ),
)]
pub(super) struct CompileArgs {
    /// Rust source file (.rs), manifest (mirvm.toml), or project directory containing mirvm.toml
    #[arg(required = true, value_name = "INPUT", value_hint = ValueHint::AnyPath)]
    pub(super) input: Option<PathBuf>,

    /// Type-check and verify the module or manifest without writing output files
    #[arg(
        long,
        help_heading = "Output",
        conflicts_with_all = ["out", "mrvm", "bind", "no_bind", "direct_assets", "manifest_opts"]
    )]
    pub(super) check: bool,

    /// Output path (.mirx package; a .mrvm extension writes raw bytecode only in .rs mode)
    #[arg(short = 'o', long = "out", value_name = "FILE", help_heading = "Output", value_hint = ValueHint::FilePath)]
    pub(super) out: Option<PathBuf>,

    /// Write raw .mrvm bytecode to this path
    #[arg(long = "mrvm", value_name = "FILE", help_heading = "Output", value_hint = ValueHint::FilePath)]
    pub(super) mrvm: Option<PathBuf>,

    /// Write generated typed host bindings (.bind.rs) to this path
    #[arg(long = "bind", value_name = "FILE", help_heading = "Output", value_hint = ValueHint::FilePath)]
    pub(super) bind: Option<PathBuf>,

    /// Skip generating the companion .bind.rs file
    #[arg(long = "no-bind", help_heading = "Output", conflicts_with = "bind")]
    pub(super) no_bind: bool,

    /// Override the compiled module name
    #[arg(
        short = 'n',
        long = "name",
        value_name = "MODULE",
        help_heading = "Compiler"
    )]
    pub(super) name: Option<String>,

    /// Load a native extension API description (.mrapi); may be repeated
    #[arg(
        short = 'e',
        long = "extension",
        value_name = "API.mrapi",
        help_heading = "Compiler",
        value_hint = ValueHint::FilePath
    )]
    pub(super) extensions: Vec<PathBuf>,

    /// Strip `#[preview]` functions and metadata from the compiled bytecode
    #[arg(long = "strip-previews", help_heading = "Compiler")]
    pub(super) strip_previews: bool,

    /// Strip `#[model]` reflection metadata (`SectionKind::ModelTypes`) from compiled bytecode
    #[arg(long = "strip-reflection", help_heading = "Compiler")]
    pub(super) strip_reflection: bool,

    /// Bundle a pre-encoded image chunk (`<name>=<file.mirx>`)
    #[arg(
        long = "image",
        value_name = "NAME=FILE.mirx",
        group = "direct_assets",
        help_heading = "Direct Assets (.rs mode)",
        value_parser = parse_kv_path
    )]
    pub(super) images: Vec<(String, PathBuf)>,

    /// Bundle a pre-encoded font chunk (`<name>:<size>=<file.mirx>`)
    #[arg(
        long = "font",
        value_name = "NAME:SIZE=FILE.mirx",
        group = "direct_assets",
        help_heading = "Direct Assets (.rs mode)",
        value_parser = parse_font_arg
    )]
    pub(super) fonts: Vec<(String, u16, PathBuf)>,

    /// Bundle a pre-encoded vector chunk (`<name>=<file.mirx>`)
    #[arg(
        long = "vector",
        value_name = "NAME=FILE.mirx",
        group = "direct_assets",
        help_heading = "Direct Assets (.rs mode)",
        value_parser = parse_kv_path
    )]
    pub(super) vectors: Vec<(String, PathBuf)>,

    /// Bundle a pre-encoded animation frames chunk (`<name>=<file.mirx>`)
    #[arg(
        long = "frames",
        value_name = "NAME=FILE.mirx",
        group = "direct_assets",
        help_heading = "Direct Assets (.rs mode)",
        value_parser = parse_kv_path
    )]
    pub(super) frames: Vec<(String, PathBuf)>,

    /// Bundle an i18n string table (`<locale>=<file.toml|json>`)
    #[arg(
        long = "i18n",
        value_name = "LOCALE=FILE",
        group = "direct_assets",
        help_heading = "Direct Assets (.rs mode)",
        value_parser = parse_kv_path
    )]
    pub(super) i18n: Vec<(String, PathBuf)>,

    /// Path to the `icu` media transcoder binary (falls back to MIRCC_ICU, then PATH)
    #[arg(
        long = "icu",
        value_name = "BIN",
        group = "manifest_opts",
        help_heading = "Manifest & Cache (mirvm.toml mode)",
        value_hint = ValueHint::ExecutablePath
    )]
    pub(super) icu: Option<PathBuf>,

    /// Override the content-addressed transcoding cache directory
    #[arg(
        long = "cache-dir",
        value_name = "DIR",
        group = "manifest_opts",
        help_heading = "Manifest & Cache (mirvm.toml mode)",
        value_hint = ValueHint::DirPath
    )]
    pub(super) cache_dir: Option<PathBuf>,

    /// Disable reading and writing the transcoding cache
    #[arg(
        long = "no-cache",
        group = "manifest_opts",
        help_heading = "Manifest & Cache (mirvm.toml mode)"
    )]
    pub(super) no_cache: bool,

    /// Fail on transcoding cache misses instead of invoking `icu`
    #[arg(
        long = "offline",
        group = "manifest_opts",
        help_heading = "Manifest & Cache (mirvm.toml mode)"
    )]
    pub(super) offline: bool,
}

impl CompileArgs {
    pub(super) fn has_direct_assets(&self) -> bool {
        !self.images.is_empty()
            || !self.fonts.is_empty()
            || !self.vectors.is_empty()
            || !self.frames.is_empty()
            || !self.i18n.is_empty()
    }

    pub(super) fn has_manifest_opts(&self) -> bool {
        self.icu.is_some() || self.cache_dir.is_some() || self.no_cache || self.offline
    }
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Format braced `ui! { ... }` blocks in Rust source files
    Fmt {
        /// Report formatting differences without writing files
        #[arg(long)]
        check: bool,

        /// Read source from stdin and write formatted output to stdout
        #[arg(long, conflicts_with = "paths")]
        stdin: bool,

        /// Rust source files or directories to format
        #[arg(
            value_name = "PATH",
            value_hint = ValueHint::AnyPath,
            required_unless_present = "stdin"
        )]
        paths: Vec<PathBuf>,
    },

    /// Inspect a .mirx package, .mrvm bytecode, .mrapi extension, or firmware profile (.rs)
    Inspect {
        /// Artifact file to inspect
        #[arg(value_name = "FILE", value_hint = ValueHint::FilePath)]
        input: PathBuf,

        /// Extension API description (.mrapi) for resolving IDs in a firmware profile
        #[arg(
            short = 'e',
            long = "extension",
            value_name = "API.mrapi",
            value_hint = ValueHint::FilePath
        )]
        extensions: Vec<PathBuf>,

        /// Emit machine-readable JSON output
        #[arg(long)]
        json: bool,
    },

    /// Link compiled modules into a firmware `::mirvm::native_profile!` Rust file
    Link {
        /// Compiled module packages (.mirx) or raw bytecode files (.mrvm)
        #[arg(value_name = "MODULE", required = true, value_hint = ValueHint::FilePath)]
        inputs: Vec<PathBuf>,

        /// Output Rust file containing `::mirvm::native_profile! { ... }`
        #[arg(
            short = 'o',
            long = "out",
            value_name = "FILE.rs",
            value_hint = ValueHint::FilePath
        )]
        out: PathBuf,

        /// Map an external namespace to its Rust manifest type (`namespace=crate::Manifest`)
        #[arg(
            long = "api",
            value_name = "NS=PATH",
            value_parser = native_profile::parse_api_mapping
        )]
        apis: Vec<(String, String)>,
    },

    /// Live-preview a .rs module, mirvm.toml project, .mrvm bytecode, or .mirx asset
    Preview(PreviewArgs),

    /// Generate shell completion scripts (bash, zsh, fish, powershell, elvish)
    Completions {
        /// Target shell
        #[arg(value_enum)]
        shell: clap_complete::Shell,
    },
}

#[derive(Debug, Args)]
pub(super) struct PreviewArgs {
    /// Input .rs source, mirvm.toml, project directory, .mrvm bytecode, or .mirx asset
    #[arg(
        value_name = "INPUT",
        value_hint = ValueHint::AnyPath,
        required_unless_present = "list"
    )]
    pub(super) input: Option<PathBuf>,

    /// List `#[preview]` declarations in a Rust file/directory (defaults to `.`), or assets inside a `.mirx` file
    #[arg(long, help_heading = "Discovery")]
    pub(super) list: bool,

    /// Emit machine-readable JSON array (with `--list`)
    #[arg(long, requires = "list", help_heading = "Discovery")]
    pub(super) json: bool,

    /// Select a specific `#[preview]` name, 0-based index, or exported compose function
    #[arg(long, value_name = "NAME", help_heading = "Viewport & Entry")]
    pub(super) entry: Option<String>,

    /// Lock logical viewport dimensions (e.g. `240x320`, `160x80`); omit for responsive resizing
    #[arg(
        long,
        value_name = "WxH",
        help_heading = "Viewport & Entry",
        value_parser = mircc::preview::parse_size
    )]
    pub(super) size: Option<(u16, u16)>,

    /// Integer pixel magnification scale (`1..=6`) in device-frame locked mode
    #[arg(long, value_name = "N", help_heading = "Viewport & Entry")]
    pub(super) scale: Option<u8>,

    /// Override initial theme (`light` or `dark`)
    #[arg(
        long,
        value_name = "THEME",
        help_heading = "Appearance",
        value_parser = mircc::preview::PreviewTheme::parse
    )]
    pub(super) theme: Option<mircc::preview::PreviewTheme>,

    /// Override initial locale tag (e.g. `en-US`, `zh-CN`)
    #[arg(long, value_name = "TAG", help_heading = "Appearance")]
    pub(super) locale: Option<String>,

    /// Simulate target framebuffer pixel format (`rgba8888` or `rgb565`)
    #[arg(
        long,
        value_name = "FORMAT",
        default_value = "rgba8888",
        help_heading = "Appearance",
        value_parser = mircc::preview::PreviewColorFormat::parse
    )]
    pub(super) format: mircc::preview::PreviewColorFormat,

    /// Additional pre-encoded `.mirx` font file (may be repeated; takes precedence over built-in Geist)
    #[arg(
        long = "font",
        value_name = "FILE.mirx",
        help_heading = "Appearance",
        value_hint = ValueHint::FilePath
    )]
    pub(super) fonts: Vec<PathBuf>,

    /// Load a native extension API description (`.mrapi`); may be repeated
    #[arg(
        short = 'e',
        long = "extension",
        value_name = "API.mrapi",
        help_heading = "Runtime",
        value_hint = ValueHint::FilePath
    )]
    pub(super) extensions: Vec<PathBuf>,

    /// Disable automatic zero-value stubbing for custom `.mrapi` extensions
    #[arg(long = "strict-extensions", help_heading = "Runtime")]
    pub(super) strict_extensions: bool,

    /// Preview a specific embedded asset inside a composite `.mirx` package (name or index)
    #[arg(long, value_name = "NAME", help_heading = "Runtime")]
    pub(super) asset: Option<String>,

    /// Disable source file watching / hot reload
    #[arg(long = "no-watch", help_heading = "Window & HUD")]
    pub(super) no_watch: bool,

    /// Hide the bottom 28px HUD chrome bar at launch (`Tab` toggles anytime)
    #[arg(long = "no-hud", help_heading = "Window & HUD")]
    pub(super) no_hud: bool,

    /// Render headlessly and write a PNG snapshot to this path, then exit (works on musl / CI)
    #[arg(
        long,
        value_name = "FILE.png",
        help_heading = "Headless Snapshot",
        value_hint = ValueHint::FilePath
    )]
    pub(super) snapshot: Option<PathBuf>,

    /// Advance the preview clock by `MS` milliseconds before rendering / snapshotting
    #[arg(
        long = "at",
        value_name = "MS",
        default_value_t = 0,
        help_heading = "Headless Snapshot"
    )]
    pub(super) at_ms: u32,

    /// Path to the `icu` media transcoder binary (for `mirvm.toml` manifests)
    #[arg(
        long = "icu",
        value_name = "BIN",
        help_heading = "Manifest & Cache",
        value_hint = ValueHint::ExecutablePath
    )]
    pub(super) icu: Option<PathBuf>,

    /// Override the content-addressed transcoding cache directory
    #[arg(
        long = "cache-dir",
        value_name = "DIR",
        help_heading = "Manifest & Cache",
        value_hint = ValueHint::DirPath
    )]
    pub(super) cache_dir: Option<PathBuf>,

    /// Fail on transcoding cache misses instead of invoking `icu`
    #[arg(long = "offline", help_heading = "Manifest & Cache")]
    pub(super) offline: bool,
}

pub(crate) fn run() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Some(Command::Fmt {
            check,
            stdin,
            paths,
        }) => tools::run_fmt(check, stdin, &paths),
        Some(Command::Inspect {
            input,
            extensions,
            json,
        }) => match inspect::run_inspect(&input, &extensions, json) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("inspect failed: {err}");
                ExitCode::FAILURE
            }
        },
        Some(Command::Link { inputs, out, apis }) => {
            match native_profile::run(&inputs, &out, &apis) {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    eprintln!("mircc link: {err}");
                    ExitCode::FAILURE
                }
            }
        }
        Some(Command::Preview(args)) => tools::run_preview(args),
        Some(Command::Completions { shell }) => {
            let mut cmd = Cli::command();
            clap_complete::generate(shell, &mut cmd, "mircc", &mut io::stdout());
            ExitCode::SUCCESS
        }
        None => build::run_compile(cli.compile),
    }
}

pub(super) fn has_extension_ci(path: &Path, expected: &str) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(expected))
}

fn parse_kv_path(raw: &str) -> Result<(String, PathBuf), String> {
    let Some((key, val)) = raw.split_once('=') else {
        return Err(format!("expected `<name>=<path>`, got `{raw}`"));
    };
    if key.is_empty() || val.is_empty() {
        return Err(format!("expected non-empty `<name>=<path>`, got `{raw}`"));
    }
    Ok((key.to_string(), PathBuf::from(val)))
}

fn parse_font_arg(raw: &str) -> Result<(String, u16, PathBuf), String> {
    let Some((lhs, path)) = raw.split_once('=') else {
        return Err(format!("expected `<name>:<size>=<file.mirx>`, got `{raw}`"));
    };
    let Some((name, size_str)) = lhs.split_once(':') else {
        return Err(format!("expected `<name>:<size>=<file.mirx>`, got `{raw}`"));
    };
    let size = size_str
        .parse::<u16>()
        .map_err(|_| format!("font size must be a positive integer, got `{size_str}`"))?;
    if name.is_empty() || size == 0 || path.is_empty() {
        return Err(format!(
            "expected non-empty `<name>:<size>=<file.mirx>`, got `{raw}`"
        ));
    }
    Ok((name.to_string(), size, PathBuf::from(path)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clap_definition_passes_debug_assert() {
        Cli::command().debug_assert();
    }

    #[test]
    fn parses_default_compile_with_flags_before_or_after_input() {
        let a = Cli::try_parse_from(["mircc", "-o", "out.mirx", "--no-bind", "panel.rs"]).unwrap();
        assert!(a.command.is_none());
        assert_eq!(a.compile.input, Some(PathBuf::from("panel.rs")));
        assert_eq!(a.compile.out, Some(PathBuf::from("out.mirx")));
        assert!(a.compile.no_bind);

        let b =
            Cli::try_parse_from(["mircc", "panel.rs", "-e=ext.mrapi", "--strip-previews"]).unwrap();
        assert_eq!(b.compile.extensions, vec![PathBuf::from("ext.mrapi")]);
        assert!(b.compile.strip_previews);
    }

    #[test]
    fn direct_assets_allow_multiple_but_conflict_with_manifest_opts() {
        let ok = Cli::try_parse_from([
            "mircc",
            "panel.rs",
            "--image",
            "bg=bg.mirx",
            "--font",
            "hud:16=hud.mirx",
            "--i18n",
            "en=en.toml",
        ]);
        assert!(ok.is_ok(), "{ok:?}");

        let conflict =
            Cli::try_parse_from(["mircc", "panel.rs", "--image", "bg=bg.mirx", "--offline"]);
        assert!(conflict.is_err());

        let check_conflict = Cli::try_parse_from(["mircc", "--check", "panel.rs", "-o", "a.mirx"]);
        assert!(check_conflict.is_err());
    }

    #[test]
    fn parses_subcommands_cleanly() {
        let link = Cli::try_parse_from([
            "mircc",
            "link",
            "hud.mirx",
            "settings.mrvm",
            "-o",
            "device.rs",
            "--api",
            "my_ext=::my_ext::MyExt",
        ])
        .unwrap();
        assert!(matches!(link.command, Some(Command::Link { .. })));

        let comp = Cli::try_parse_from(["mircc", "completions", "zsh"]).unwrap();
        assert!(matches!(comp.command, Some(Command::Completions { .. })));

        let previews = Cli::try_parse_from(["mircc", "preview", "--list", "--json"]).unwrap();
        match previews.command {
            Some(Command::Preview(args)) => {
                assert!(args.list);
                assert!(args.json);
                assert!(args.input.is_none());
            }
            other => panic!("unexpected command: {other:?}"),
        }

        let snap = Cli::try_parse_from([
            "mircc",
            "preview",
            "panel.rs",
            "--size",
            "240x320",
            "--format",
            "rgb565",
            "--theme",
            "light",
            "--snapshot",
            "out.png",
            "--at",
            "250",
        ])
        .unwrap();
        match snap.command {
            Some(Command::Preview(args)) => {
                assert_eq!(args.input, Some(PathBuf::from("panel.rs")));
                assert_eq!(args.size, Some((240, 320)));
                assert_eq!(args.format, mircc::preview::PreviewColorFormat::Rgb565);
                assert_eq!(args.theme, Some(mircc::preview::PreviewTheme::Light));
                assert_eq!(args.snapshot, Some(PathBuf::from("out.png")));
                assert_eq!(args.at_ms, 250);
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn suggests_close_subcommand_for_missing_extensionless_input() {
        assert_eq!(
            build::suggest_subcommand(Path::new("inspec")),
            Some("inspect")
        );
        assert_eq!(build::suggest_subcommand(Path::new("lnik")), Some("link"));
        assert_eq!(build::suggest_subcommand(Path::new("panel.rs")), None);
    }
}
