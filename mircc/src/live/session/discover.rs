//! ADB-style device discovery, serial noise filtering, fast non-destructive
//! `Hello` probing, and fuzzy `-s / --device` target resolution.

use std::path::{Path, PathBuf};
use std::time::Duration;

use mirui_live::host::{BoxedLink, DeviceInfo, HostClient, TransportRegistry, find_serial_ports};

use super::{DEFAULT_BRIDGE_WS_URL, probe_bridge};

/// One discovered local transport endpoint (Studio Bridge or USB serial port).
#[derive(Clone, Debug)]
pub struct DiscoveredDevice {
    pub target: String,
    pub transport: &'static str,
    pub info: Option<DeviceInfo>,
    pub probe_error: Option<String>,
}

/// Resolved target produced by [`resolve_device_selector`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ResolvedTarget {
    Bridge(String),
    Uri(String),
}

/// Returns `true` when a serial port basename (ignoring `/dev/` and generic `cu.`/`tty.`
/// device-node prefixes) matches a lowercase fuzzy `-s / --device` selector.
pub(crate) fn serial_port_matches_selector(path: &Path, needle_lower: &str) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    let stem = lower
        .strip_prefix("cu.")
        .or_else(|| lower.strip_prefix("tty."))
        .unwrap_or(lower.as_str());
    stem.contains(needle_lower)
}

/// Returns `true` for OS virtual/Bluetooth serial ports that are never Live-Link hardware.
pub(crate) fn is_noise_serial_port(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    lower.contains("bluetooth")
        || lower.contains("debug-console")
        || lower.contains("wlan-debug")
        || lower.contains("blth")
        || lower.contains("iphone")
}

/// Return discovered serial ports, hiding virtual/Bluetooth ports unless `include_all` is set.
pub(crate) fn filtered_serial_ports(include_all: bool) -> Vec<PathBuf> {
    find_serial_ports()
        .into_iter()
        .filter(|p| include_all || !is_noise_serial_port(p))
        .collect()
}

/// Perform a fast non-destructive `Hello`/`Welcome` probe on a single serial port path.
pub(crate) fn probe_serial_port(path: &Path, timeout: Duration) -> Result<DeviceInfo, String> {
    let uri = format!("serial://{}", path.display());
    let registry = TransportRegistry::with_defaults();
    let (link, _label) = registry
        .open(&uri)
        .map_err(|e| format!("open failed: {e}"))?;
    let mut client: HostClient<BoxedLink> = HostClient::new(link);
    client.hello(timeout).map_err(|err| {
        let msg = err.to_string();
        if let Some(rest) = msg.split("device speaks v").nth(1)
            && let Some(ver) = rest.split(',').next()
        {
            return format!(
                "proto v{ver} (need v{})",
                mirui_live::wire::PROTOCOL_VERSION
            );
        }
        if msg.starts_with("timeout:") {
            "no response".to_string()
        } else {
            msg
        }
    })
}

/// Scan available Studio Bridges and serial ports, optionally probing serial endpoints
/// with a fast `Hello` handshake for ADB-style metadata (`mode`, `device_name`, `display`, `fw`).
pub fn scan_devices(
    bridge_override: Option<&str>,
    probe: bool,
    include_all: bool,
    timeout: Duration,
) -> Vec<DiscoveredDevice> {
    let mut out = Vec::new();
    let bridge_url = bridge_override.unwrap_or(DEFAULT_BRIDGE_WS_URL);
    if let Some(info) = probe_bridge(bridge_url, timeout.min(Duration::from_millis(600))) {
        out.push(DiscoveredDevice {
            target: bridge_url.to_string(),
            transport: "bridge",
            info: Some(info),
            probe_error: None,
        });
    }
    let probe_timeout = timeout.clamp(Duration::from_millis(150), Duration::from_millis(450));
    for path in filtered_serial_ports(include_all) {
        let (info, probe_error) = if probe {
            match probe_serial_port(&path, probe_timeout) {
                Ok(info) => (Some(info), None),
                Err(err) => (None, Some(err)),
            }
        } else {
            (None, None)
        };
        out.push(DiscoveredDevice {
            target: path.display().to_string(),
            transport: "serial",
            info,
            probe_error,
        });
    }
    out
}

/// Resolve an ADB-style `-s / --device <SELECTOR>` into a concrete transport URI or Bridge URL.
///
/// Supports:
/// - Explicit schemes (`ws://`, `wss://`, `serial://`, `tcp://`)
/// - `"auto"` or empty string
/// - Existing filesystem paths (`/dev/...`) or Windows `COMn` ports
/// - Serial path suffix / basename matches (e.g. `usbmodem1234`)
/// - Probed `device_name` case-insensitive substring matches across Bridge + serial ports
pub(crate) fn resolve_device_selector(
    selector: &str,
    timeout: Duration,
) -> Result<ResolvedTarget, String> {
    let trimmed = selector.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
        return Ok(ResolvedTarget::Uri("auto".to_string()));
    }
    if trimmed.starts_with("ws://") || trimmed.starts_with("wss://") {
        return Ok(ResolvedTarget::Bridge(trimmed.to_string()));
    }
    if trimmed.starts_with("serial://") || trimmed.starts_with("tcp://") {
        return Ok(ResolvedTarget::Uri(trimmed.to_string()));
    }
    let as_path = Path::new(trimmed);
    if as_path.exists()
        || trimmed.starts_with("/dev/")
        || (trimmed.len() >= 4
            && trimmed[..3].eq_ignore_ascii_case("COM")
            && trimmed[3..].bytes().all(|b| b.is_ascii_digit()))
    {
        return Ok(ResolvedTarget::Uri(trimmed.to_string()));
    }

    let needle = trimmed.to_ascii_lowercase();
    let ports = filtered_serial_ports(false);
    let path_matches: Vec<PathBuf> = ports
        .iter()
        .filter(|p| serial_port_matches_selector(p, &needle))
        .cloned()
        .collect();
    if path_matches.len() == 1 {
        return Ok(ResolvedTarget::Uri(path_matches[0].display().to_string()));
    }
    if path_matches.len() > 1 {
        let list: Vec<String> = path_matches
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        return Err(format!(
            "ambiguous device selector `{trimmed}` matched multiple serial ports: {}",
            list.join(", ")
        ));
    }

    // Fall back to probing connected endpoints and matching `device_name` (ADB-style).
    let scanned = scan_devices(None, true, false, timeout);
    let mut name_matches: Vec<(ResolvedTarget, String)> = Vec::new();
    for dev in scanned {
        if let Some(info) = dev.info
            && info.device_name.to_ascii_lowercase().contains(&needle)
        {
            let target = if dev.transport == "bridge" {
                ResolvedTarget::Bridge(dev.target.clone())
            } else {
                ResolvedTarget::Uri(dev.target.clone())
            };
            name_matches.push((target, format!("{} ({})", dev.target, info.device_name)));
        }
    }
    match name_matches.len() {
        0 => Err(format!(
            "no connected device matched selector `{trimmed}` (run `mircc live devices --probe` to list available targets)"
        )),
        1 => Ok(name_matches.remove(0).0),
        _ => {
            let desc: Vec<String> = name_matches.into_iter().map(|(_, label)| label).collect();
            Err(format!(
                "ambiguous device selector `{trimmed}` matched multiple devices: {}",
                desc.join(", ")
            ))
        }
    }
}
