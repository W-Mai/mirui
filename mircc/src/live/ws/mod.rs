//! Minimal, dependency-free, `unsafe`-free RFC 6455 WebSocket client for
//! multiplexing `mirui-live` CLI commands through a running local Studio Bridge.

mod codec;
mod crypto;

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use codec::{MAX_MESSAGE_BYTES, encode_frame, parse_ws_url, try_decode_frame};
use crypto::next_nonce_bytes;

pub use crypto::ws_accept_key;
pub(crate) use crypto::{base64_decode, base64_encode};

const MAX_HANDSHAKE_BYTES: usize = 16 * 1024;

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
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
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
        let is_101 = status_line
            .strip_prefix("HTTP/1.1 101")
            .or_else(|| status_line.strip_prefix("HTTP/1.0 101"))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t']));
        if !is_101 {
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

        // Once upgraded, widen the TCP write timeout so large multi-megabyte uploads
        // never inherit a short auto-discovery probe timeout (e.g. 800 ms).
        let _ = stream.set_write_timeout(Some(timeout.max(Duration::from_secs(30))));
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
                        let pong = encode_frame(0xA, &frame.payload, true);
                        self.stream
                            .write_all(&pong)
                            .and_then(|()| self.stream.flush())
                            .map_err(|err| format!("WebSocket pong failed: {err}"))?;
                    }
                    0xA => {}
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
                    _ => {}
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
