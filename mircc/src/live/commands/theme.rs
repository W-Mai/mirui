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
    if args.reset {
        session.reset_color_tokens()?;
    }
    if args.dark || args.light || !args.name.is_empty() {
        let dark = !args.light;
        session.set_theme(dark, &args.name)?;
    }
    let mut applied = Vec::new();
    for raw in &args.tokens {
        let (name, rgba) = parse_token_override(raw)?;
        session.set_color_token(&name, rgba)?;
        applied.push((name, rgba));
    }
    if !args.reset && !args.dark && !args.light && args.name.is_empty() && applied.is_empty() {
        return Err(
            "specify `--dark`, `--light`, `--name <NAME>`, `--token <NAME=#RRGGBB>`, or `--reset`"
                .into(),
        );
    }
    if as_json {
        writeln!(
            io_ctx.out,
            "{}",
            json!({
                "ok": true,
                "reset": args.reset,
                "dark": args.dark.then_some(true).or(args.light.then_some(false)),
                "name": (!args.name.is_empty()).then_some(args.name.as_str()),
                "tokens": applied.iter().map(|(n, rgba)| json!({"name": n, "rgba": rgba})).collect::<Vec<_>>(),
            })
        )
        .map_err(|e| e.to_string())?;
    } else {
        writeln!(io_ctx.out, "Theme updated").map_err(|e| e.to_string())?;
    }
    Ok(())
}
