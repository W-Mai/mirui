//! Shared argument parsing and capability-flag formatting helpers for Live CLI commands.

use std::time::Duration;

use mirui_live::wire::Caps;

pub(crate) fn caps_names(caps: Caps) -> Vec<&'static str> {
    const FLAGS: &[(Caps, &str)] = &[
        (Caps::HOT_RELOAD, "hot_reload"),
        (Caps::XRAY_OVERLAY, "xray_overlay"),
        (Caps::REMOTE_INPUT, "remote_input"),
        (Caps::COLOR_TOKENS, "color_tokens"),
        (Caps::MODEL_MIRROR, "model_mirror"),
        (Caps::LAYOUT_MIRROR, "layout_mirror"),
        (Caps::PLAYBACK, "playback"),
        (Caps::LOCALE, "locale"),
        (Caps::MULTI_TARGET, "multi_target"),
        (Caps::NATIVE_MANIFEST, "native_manifest"),
        (Caps::PIN_MODULE, "pin_module"),
        (Caps::DELTA_TRANSFER, "delta_transfer"),
        (Caps::PERF_STATS, "perf_stats"),
        (Caps::PERF_TRACE, "perf_trace"),
        (Caps::SCREENSHOT, "screenshot"),
        (Caps::NODE_INSPECT, "node_inspect"),
        (Caps::LOG_HISTORY, "log_history"),
        (Caps::CRASH_LOG, "crash_log"),
        (Caps::MODEL_SCHEMA, "model_schema"),
    ];
    FLAGS
        .iter()
        .filter(|(flag, _)| caps.contains(*flag))
        .map(|(_, name)| *name)
        .collect()
}

pub(crate) fn parse_hex_color(raw: &str) -> Result<[u8; 4], String> {
    let hex = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
    if !hex.is_ascii() {
        return Err(format!("invalid hex color `{raw}`"));
    }
    match hex.len() {
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16)
                .map_err(|_| format!("invalid hex color `{raw}`"))?;
            let g = u8::from_str_radix(&hex[2..4], 16)
                .map_err(|_| format!("invalid hex color `{raw}`"))?;
            let b = u8::from_str_radix(&hex[4..6], 16)
                .map_err(|_| format!("invalid hex color `{raw}`"))?;
            Ok([r, g, b, 255])
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16)
                .map_err(|_| format!("invalid hex color `{raw}`"))?;
            let g = u8::from_str_radix(&hex[2..4], 16)
                .map_err(|_| format!("invalid hex color `{raw}`"))?;
            let b = u8::from_str_radix(&hex[4..6], 16)
                .map_err(|_| format!("invalid hex color `{raw}`"))?;
            let a = u8::from_str_radix(&hex[6..8], 16)
                .map_err(|_| format!("invalid hex color `{raw}`"))?;
            Ok([r, g, b, a])
        }
        _ => Err(format!(
            "expected `#RRGGBB` or `#RRGGBBAA` color, got `{raw}`"
        )),
    }
}

pub(crate) fn parse_token_override(raw: &str) -> Result<(String, [u8; 4]), String> {
    let Some((name, hex)) = raw.split_once('=') else {
        return Err(format!("expected `<TokenName>=<#RRGGBB>`, got `{raw}`"));
    };
    let name = name.trim();
    if name.is_empty() {
        return Err(format!("empty color token name in `{raw}`"));
    }
    Ok((name.to_string(), parse_hex_color(hex)?))
}

pub(crate) fn parse_state_target(raw: &str) -> Result<(u32, u16), String> {
    let Some((slot_str, field_str)) = raw.split_once('.') else {
        return Err(format!("expected `<slot>.<field_idx>`, got `{raw}`"));
    };
    let slot = slot_str
        .trim()
        .parse::<u32>()
        .map_err(|_| format!("invalid slot id `{slot_str}`"))?;
    let field_idx = field_str
        .trim()
        .parse::<u16>()
        .map_err(|_| format!("invalid field index `{field_str}`"))?;
    Ok((slot, field_idx))
}

pub(crate) fn parse_duration_secs(sec: Option<f64>) -> Result<Option<Duration>, String> {
    match sec {
        None => Ok(None),
        Some(v) => Duration::try_from_secs_f64(v).map(Some).map_err(|_| {
            format!(
                "duration must be a non-negative finite number of seconds within range, got `{v}`"
            )
        }),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/live/commands/parse.rs"]
mod tests;
