//! `theme` subcommand: switch dark/light mode, select preset, or override color tokens.

use serde_json::json;

use super::LiveIo;
use super::parse::parse_token_override;
use crate::live::args::ThemeArgs;
use crate::live::session::LiveSession;

pub(super) fn run(
    session: &mut dyn LiveSession,
    args: &ThemeArgs,
    as_json: bool,
    io_ctx: &mut LiveIo<'_>,
) -> Result<(), String> {
    let mut parsed_tokens = Vec::with_capacity(args.tokens.len());
    for raw in &args.tokens {
        parsed_tokens.push(parse_token_override(raw)?);
    }
    let changes_theme = args.dark || args.light || !args.name.is_empty();
    if !args.reset && !changes_theme && parsed_tokens.is_empty() {
        return Err(
            "specify `--dark`, `--light`, `--name <NAME>`, `--token <NAME=#RRGGBB>`, or `--reset`"
                .into(),
        );
    }
    if args.reset {
        session.reset_color_tokens()?;
    }
    let applied_dark = if changes_theme {
        let dark = !args.light;
        session.set_theme(dark, &args.name)?;
        Some(dark)
    } else {
        None
    };
    for (name, rgba) in &parsed_tokens {
        session.set_color_token(name, *rgba)?;
    }
    if as_json {
        writeln!(
            io_ctx.out,
            "{}",
            json!({
                "ok": true,
                "reset": args.reset,
                "dark": applied_dark,
                "name": (!args.name.is_empty()).then_some(args.name.as_str()),
                "tokens": parsed_tokens.iter().map(|(n, rgba)| json!({"name": n, "rgba": rgba})).collect::<Vec<_>>(),
            })
        )
        .map_err(|e| e.to_string())?;
    } else {
        writeln!(io_ctx.out, "Theme updated").map_err(|e| e.to_string())?;
    }
    Ok(())
}
