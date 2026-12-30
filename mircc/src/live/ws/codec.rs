//! RFC 6455 WebSocket URL parsing and frame encoding/decoding.

use super::crypto::next_nonce_bytes;

pub(crate) const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

pub(crate) fn parse_ws_url(url: &str) -> Result<(String, u16, String, String), String> {
    let rest = url
        .trim()
        .strip_prefix("ws://")
        .ok_or_else(|| format!("only plain `ws://` bridge URLs are supported, got `{url}`"))?;
    let (authority, path) = match rest.find(['/', '?']) {
        Some(idx) if rest.as_bytes()[idx] == b'?' => (&rest[..idx], format!("/{}", &rest[idx..])),
        Some(idx) => (&rest[..idx], rest[idx..].to_string()),
        None => (rest, "/".to_string()),
    };
    if authority.is_empty() {
        return Err(format!("missing host in WebSocket URL `{url}`"));
    }
    let (host, port) = if let Some(after_bracket) = authority.strip_prefix('[') {
        let end = after_bracket
            .find(']')
            .ok_or_else(|| format!("unterminated IPv6 host in `{url}`"))?;
        let host = &after_bracket[..end];
        let rem = &after_bracket[end + 1..];
        let port = if let Some(p) = rem.strip_prefix(':') {
            p.parse::<u16>()
                .map_err(|_| format!("invalid port `{p}` in `{url}`"))?
        } else if rem.is_empty() {
            80
        } else {
            return Err(format!("invalid authority `{authority}` in `{url}`"));
        };
        (host.to_string(), port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        let port = p
            .parse::<u16>()
            .map_err(|_| format!("invalid port `{p}` in `{url}`"))?;
        (h.to_string(), port)
    } else {
        (authority.to_string(), 80)
    };
    let host_header = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    Ok((host, port, path, host_header))
}

pub(crate) fn encode_frame(opcode: u8, payload: &[u8], masked: bool) -> Vec<u8> {
    let mask_bit = if masked { 0x80 } else { 0x00 };
    let header_extra = if payload.len() < 126 {
        0
    } else if payload.len() <= usize::from(u16::MAX) {
        2
    } else {
        8
    };
    let mut frame =
        Vec::with_capacity(2 + header_extra + if masked { 4 } else { 0 } + payload.len());
    frame.push(0x80 | (opcode & 0x0F));
    if payload.len() < 126 {
        frame.push(mask_bit | (payload.len() as u8));
    } else if payload.len() <= usize::from(u16::MAX) {
        frame.push(mask_bit | 126);
        frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    } else {
        frame.push(mask_bit | 127);
        frame.extend_from_slice(&(payload.len() as u64).to_be_bytes());
    }
    if masked {
        let nonce = next_nonce_bytes();
        let mask = [nonce[0], nonce[1], nonce[2], nonce[3]];
        frame.extend_from_slice(&mask);
        for (i, &b) in payload.iter().enumerate() {
            frame.push(b ^ mask[i & 3]);
        }
    } else {
        frame.extend_from_slice(payload);
    }
    frame
}

pub(crate) struct ParsedFrame {
    pub(crate) fin: bool,
    pub(crate) opcode: u8,
    pub(crate) payload: Vec<u8>,
    pub(crate) consumed: usize,
}

pub(crate) fn try_decode_frame(buf: &[u8]) -> Result<Option<ParsedFrame>, String> {
    if buf.len() < 2 {
        return Ok(None);
    }
    let fin = (buf[0] & 0x80) != 0;
    if (buf[0] & 0x70) != 0 {
        return Err("WebSocket frame has unsupported non-zero RSV bits".into());
    }
    let opcode = buf[0] & 0x0F;
    let masked = (buf[1] & 0x80) != 0;
    let mut pos = 2usize;
    let payload_len = match buf[1] & 0x7F {
        n @ 0..=125 => usize::from(n),
        126 => {
            if buf.len() < pos + 2 {
                return Ok(None);
            }
            let len = usize::from(u16::from_be_bytes([buf[pos], buf[pos + 1]]));
            pos += 2;
            len
        }
        127 => {
            if buf.len() < pos + 8 {
                return Ok(None);
            }
            let raw = u64::from_be_bytes([
                buf[pos],
                buf[pos + 1],
                buf[pos + 2],
                buf[pos + 3],
                buf[pos + 4],
                buf[pos + 5],
                buf[pos + 6],
                buf[pos + 7],
            ]);
            pos += 8;
            usize::try_from(raw).map_err(|_| "WebSocket frame length overflow".to_string())?
        }
        _ => unreachable!(),
    };
    if opcode >= 0x8 && (!fin || payload_len > 125) {
        return Err("WebSocket control frame must be unfragmented and <= 125 bytes".into());
    }
    if payload_len > MAX_MESSAGE_BYTES {
        return Err(format!(
            "WebSocket frame payload ({payload_len} B) exceeds {MAX_MESSAGE_BYTES} B limit"
        ));
    }
    let mask = if masked {
        if buf.len() < pos + 4 {
            return Ok(None);
        }
        let m = [buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]];
        pos += 4;
        Some(m)
    } else {
        None
    };
    let end = pos
        .checked_add(payload_len)
        .ok_or_else(|| "WebSocket frame size overflow".to_string())?;
    if buf.len() < end {
        return Ok(None);
    }
    let mut payload = buf[pos..end].to_vec();
    if let Some(m) = mask {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= m[i & 3];
        }
    }
    Ok(Some(ParsedFrame {
        fin,
        opcode,
        payload,
        consumed: end,
    }))
}

#[cfg(test)]
#[path = "../../../tests/unit/live/ws/codec.rs"]
mod tests;
