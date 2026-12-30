//! Minimal, dependency-free, `unsafe`-free RFC 6455 WebSocket client and RFC 4648
//! Base64 / RFC 3174 SHA-1 primitives for multiplexing `mirui-live` CLI commands
//! through a running local Studio Bridge (`ws://...`).

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const MAX_HANDSHAKE_BYTES: usize = 16 * 1024;
const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

static NONCE_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Standard RFC 3174 SHA-1 digest used exclusively for RFC 6455 `Sec-WebSocket-Accept`.
pub(crate) fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 80];
    for chunk in padded.chunks_exact(64) {
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }

        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

const B64_ENC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard RFC 4648 Base64 encoder with `=` padding.
pub(crate) fn base64_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    let mut i = 0;
    while i + 3 <= input.len() {
        let n =
            (u32::from(input[i]) << 16) | (u32::from(input[i + 1]) << 8) | u32::from(input[i + 2]);
        out.push(B64_ENC[((n >> 18) & 0x3F) as usize] as char);
        out.push(B64_ENC[((n >> 12) & 0x3F) as usize] as char);
        out.push(B64_ENC[((n >> 6) & 0x3F) as usize] as char);
        out.push(B64_ENC[(n & 0x3F) as usize] as char);
        i += 3;
    }
    match input.len() - i {
        1 => {
            let n = u32::from(input[i]) << 16;
            out.push(B64_ENC[((n >> 18) & 0x3F) as usize] as char);
            out.push(B64_ENC[((n >> 12) & 0x3F) as usize] as char);
            out.push('=');
            out.push('=');
        }
        2 => {
            let n = (u32::from(input[i]) << 16) | (u32::from(input[i + 1]) << 8);
            out.push(B64_ENC[((n >> 18) & 0x3F) as usize] as char);
            out.push(B64_ENC[((n >> 12) & 0x3F) as usize] as char);
            out.push(B64_ENC[((n >> 6) & 0x3F) as usize] as char);
            out.push('=');
        }
        _ => {}
    }
    out
}

fn b64_val(b: u8) -> Option<u8> {
    match b {
        b'A'..=b'Z' => Some(b - b'A'),
        b'a'..=b'z' => Some(b - b'a' + 26),
        b'0'..=b'9' => Some(b - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Standard RFC 4648 Base64 decoder (ignores ASCII whitespace).
pub(crate) fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.is_empty() {
        return Ok(Vec::new());
    }
    if clean.len() % 4 != 0 {
        return Err(format!("invalid base64 length {}", clean.len()));
    }
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    for (idx, chunk) in clean.chunks_exact(4).enumerate() {
        let is_last = (idx + 1) * 4 == clean.len();
        let a = b64_val(chunk[0]).ok_or_else(|| "invalid base64 character".to_string())?;
        let b = b64_val(chunk[1]).ok_or_else(|| "invalid base64 character".to_string())?;
        if chunk[2] == b'=' && chunk[3] == b'=' {
            if !is_last {
                return Err("unexpected base64 padding before end".into());
            }
            out.push((a << 2) | (b >> 4));
        } else if chunk[3] == b'=' {
            if !is_last {
                return Err("unexpected base64 padding before end".into());
            }
            let c = b64_val(chunk[2]).ok_or_else(|| "invalid base64 character".to_string())?;
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
        } else {
            let c = b64_val(chunk[2]).ok_or_else(|| "invalid base64 character".to_string())?;
            let d = b64_val(chunk[3]).ok_or_else(|| "invalid base64 character".to_string())?;
            out.push((a << 2) | (b >> 4));
            out.push((b << 4) | (c >> 2));
            out.push((c << 6) | d);
        }
    }
    Ok(out)
}

/// Compute RFC 6455 `Sec-WebSocket-Accept` from `Sec-WebSocket-Key`.
pub fn ws_accept_key(client_key: &str) -> String {
    let mut combined = String::with_capacity(client_key.len() + WS_GUID.len());
    combined.push_str(client_key.trim());
    combined.push_str(WS_GUID);
    base64_encode(&sha1(combined.as_bytes()))
}

fn next_nonce_bytes() -> [u8; 16] {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let seq = NONCE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = u64::from(std::process::id());
    let mut seed = [0u8; 24];
    seed[0..8].copy_from_slice(&nanos.to_le_bytes());
    seed[8..16].copy_from_slice(&seq.to_le_bytes());
    seed[16..24].copy_from_slice(&pid.to_le_bytes());
    let digest = sha1(&seed);
    let mut out = [0u8; 16];
    out.copy_from_slice(&digest[..16]);
    out
}

fn parse_ws_url(url: &str) -> Result<(String, u16, String, String), String> {
    let rest = url
        .trim()
        .strip_prefix("ws://")
        .ok_or_else(|| format!("only plain `ws://` bridge URLs are supported, got `{url}`"))?;
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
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
    Ok((host, port, path.to_string(), host_header))
}

fn encode_frame(opcode: u8, payload: &[u8], masked: bool) -> Vec<u8> {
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

struct ParsedFrame {
    fin: bool,
    opcode: u8,
    payload: Vec<u8>,
    consumed: usize,
}

fn try_decode_frame(buf: &[u8]) -> Result<Option<ParsedFrame>, String> {
    if buf.len() < 2 {
        return Ok(None);
    }
    let fin = (buf[0] & 0x80) != 0;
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

/// Blocking RFC 6455 WebSocket client with buffered, timeout-safe message assembly.
pub(crate) struct WsClient {
    stream: TcpStream,
    rx_buf: Vec<u8>,
    rx_pos: usize,
    fragment_buf: Vec<u8>,
    in_fragment: bool,
}

impl WsClient {
    pub(crate) fn connect(url: &str, timeout: Duration) -> Result<Self, String> {
        let (host, port, path, host_header) = parse_ws_url(url)?;
        let addrs: Vec<_> = (host.as_str(), port)
            .to_socket_addrs()
            .map_err(|err| format!("failed to resolve `{host}:{port}`: {err}"))?
            .collect();
        if addrs.is_empty() {
            return Err(format!("no addresses resolved for `{host}:{port}`"));
        }
        let mut last_err = None;
        let mut stream = None;
        for addr in addrs {
            match TcpStream::connect_timeout(&addr, timeout) {
                Ok(s) => {
                    stream = Some(s);
                    break;
                }
                Err(err) => last_err = Some(err),
            }
        }
        let mut stream = stream.ok_or_else(|| {
            format!(
                "failed to connect to `{url}`: {}",
                last_err
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "connection failed".into())
            )
        })?;
        let _ = stream.set_nodelay(true);
        let _ = stream.set_write_timeout(Some(timeout));
        let _ = stream.set_read_timeout(Some(timeout));

        let key = base64_encode(&next_nonce_bytes());
        let expected_accept = ws_accept_key(&key);
        let req = format!(
            "GET {path} HTTP/1.1\r\n\
             Host: {host_header}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: {key}\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        );
        stream
            .write_all(req.as_bytes())
            .map_err(|err| format!("WebSocket handshake write failed: {err}"))?;
        stream
            .flush()
            .map_err(|err| format!("WebSocket handshake flush failed: {err}"))?;

        let mut header_buf = Vec::with_capacity(512);
        let mut tmp = [0u8; 512];
        let deadline = Instant::now() + timeout;
        let header_end = loop {
            if let Some(pos) = header_buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
            if header_buf.len() >= MAX_HANDSHAKE_BYTES {
                return Err("WebSocket handshake header exceeded 16 KiB".into());
            }
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                return Err(format!("WebSocket handshake timed out for `{url}`"));
            }
            let _ = stream.set_read_timeout(Some(rem));
            match stream.read(&mut tmp) {
                Ok(0) => return Err(format!("WebSocket peer closed during handshake (`{url}`)")),
                Ok(n) => header_buf.extend_from_slice(&tmp[..n]),
                Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return Err(format!("WebSocket handshake timed out for `{url}`"));
                }
                Err(err) => return Err(format!("WebSocket handshake read failed: {err}")),
            }
        };

        let header_text = std::str::from_utf8(&header_buf[..header_end])
            .map_err(|_| "WebSocket handshake response is not valid UTF-8".to_string())?;
        let mut lines = header_text.split("\r\n");
        let status_line = lines.next().unwrap_or("");
        if !status_line.starts_with("HTTP/1.1 101") && !status_line.starts_with("HTTP/1.0 101") {
            return Err(format!(
                "WebSocket upgrade rejected by `{url}`: `{status_line}`"
            ));
        }
        let accept = lines
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.trim().eq_ignore_ascii_case("sec-websocket-accept"))
            .map(|(_, val)| val.trim());
        if accept != Some(expected_accept.as_str()) {
            return Err(format!(
                "WebSocket `Sec-WebSocket-Accept` mismatch from `{url}`"
            ));
        }

        let leftover = header_buf[header_end..].to_vec();
        Ok(Self {
            stream,
            rx_buf: leftover,
            rx_pos: 0,
            fragment_buf: Vec::new(),
            in_fragment: false,
        })
    }

    pub(crate) fn send_text(&mut self, text: &str) -> Result<(), String> {
        let frame = encode_frame(0x1, text.as_bytes(), true);
        self.stream
            .write_all(&frame)
            .and_then(|()| self.stream.flush())
            .map_err(|err| format!("WebSocket write failed: {err}"))
    }

    pub(crate) fn send_close(&mut self) {
        let frame = encode_frame(0x8, &[], true);
        let _ = self.stream.write_all(&frame);
        let _ = self.stream.flush();
    }

    fn compact_rx(&mut self) {
        if self.rx_pos == 0 {
            return;
        }
        if self.rx_pos >= self.rx_buf.len() {
            self.rx_buf.clear();
            self.rx_pos = 0;
        } else if self.rx_pos >= 4096 {
            self.rx_buf.drain(..self.rx_pos);
            self.rx_pos = 0;
        }
    }

    pub(crate) fn recv_text(&mut self, timeout: Duration) -> Result<Option<String>, String> {
        let deadline = Instant::now() + timeout;
        let mut tmp = [0u8; 4096];
        loop {
            if let Some(frame) = try_decode_frame(&self.rx_buf[self.rx_pos..])? {
                self.rx_pos += frame.consumed;
                self.compact_rx();
                match frame.opcode {
                    0x9 => {
                        // Ping -> reply with Pong carrying identical payload.
                        let pong = encode_frame(0xA, &frame.payload, true);
                        self.stream
                            .write_all(&pong)
                            .and_then(|()| self.stream.flush())
                            .map_err(|err| format!("WebSocket pong failed: {err}"))?;
                    }
                    0xA => {
                        // Unsolicited Pong -> ignore.
                    }
                    0x8 => {
                        self.send_close();
                        return Err("WebSocket closed by bridge".into());
                    }
                    0x1 => {
                        if frame.fin && !self.in_fragment {
                            return String::from_utf8(frame.payload)
                                .map(Some)
                                .map_err(|_| "WebSocket text frame is not valid UTF-8".into());
                        }
                        self.fragment_buf.clear();
                        self.fragment_buf.extend_from_slice(&frame.payload);
                        self.in_fragment = !frame.fin;
                        if frame.fin {
                            let bytes = core::mem::take(&mut self.fragment_buf);
                            return String::from_utf8(bytes)
                                .map(Some)
                                .map_err(|_| "WebSocket text frame is not valid UTF-8".into());
                        }
                    }
                    0x0 if self.in_fragment => {
                        if self.fragment_buf.len().saturating_add(frame.payload.len())
                            > MAX_MESSAGE_BYTES
                        {
                            self.fragment_buf.clear();
                            self.in_fragment = false;
                            return Err("WebSocket fragmented message exceeded size limit".into());
                        }
                        self.fragment_buf.extend_from_slice(&frame.payload);
                        if frame.fin {
                            self.in_fragment = false;
                            let bytes = core::mem::take(&mut self.fragment_buf);
                            return String::from_utf8(bytes)
                                .map(Some)
                                .map_err(|_| "WebSocket text frame is not valid UTF-8".into());
                        }
                    }
                    _ => {
                        // Ignore binary or unexpected continuation frames cleanly.
                    }
                }
                continue;
            }

            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                return Ok(None);
            }
            let _ = self.stream.set_read_timeout(Some(rem));
            match self.stream.read(&mut tmp) {
                Ok(0) => return Err("WebSocket connection closed by peer".into()),
                Ok(n) => self.rx_buf.extend_from_slice(&tmp[..n]),
                Err(err) if matches!(err.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    return Ok(None);
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) => return Err(format!("WebSocket read failed: {err}")),
            }
        }
    }
}

impl Drop for WsClient {
    fn drop(&mut self) {
        self.send_close();
    }
}

#[cfg(test)]
#[path = "../../tests/unit/live/ws.rs"]
mod tests;
