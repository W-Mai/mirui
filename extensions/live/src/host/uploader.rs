//! Sliding-window `.mirx` module uploader with `seq`-matched ACKs, `OutOfOrder` rewind,
//! and automatic single retry with `ModuleAbort`.

use alloc::format;
use alloc::string::String;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::client::{HostClient, HostError};
use super::events::HostEvent;
use crate::wire::{
    LiveLink, ModuleAbort, ModuleBegin, ModuleChunk, ModuleCommit, StatusCode, WireMessage, crc32,
};

pub(crate) fn upload_module<L: LiveLink>(
    client: &mut HostClient<L>,
    token: &str,
    bytes: &[u8],
    preview_idx: u8,
    dark: bool,
    theme: &str,
) -> Result<HostEvent, HostError<L::Error>> {
    let mut last_err = None;
    for attempt in 0..2 {
        if attempt > 0 {
            let _ = client.send(&ModuleAbort);
            if !client.poll_sleep().is_zero() {
                std::thread::sleep(Duration::from_millis(40));
            }
            let _ = client.poll();
            client.clear_acks();
        }
        match upload_once(client, token, bytes, preview_idx, dark, theme) {
            Ok(status) => return Ok(status),
            Err(HostError::Timeout(msg)) => last_err = Some(HostError::Timeout(msg)),
            Err(other) => return Err(other),
        }
    }
    Err(last_err.unwrap_or_else(|| HostError::Timeout(String::from("upload failed"))))
}

fn upload_once<L: LiveLink>(
    client: &mut HostClient<L>,
    token: &str,
    bytes: &[u8],
    preview_idx: u8,
    dark: bool,
    theme: &str,
) -> Result<HostEvent, HostError<L::Error>> {
    client.clear_acks();
    client.link_mut().send_sync_pulse()?;

    let begin_seq = client.send(&ModuleBegin {
        total_len: bytes.len() as u32,
        crc32: crc32(bytes),
        token,
    })?;
    let (status, _) = client.wait_ack(begin_seq, ModuleBegin::ID, Duration::from_millis(2500))?;
    if !status.is_ok() {
        return Err(HostError::Rejected {
            status,
            msg: format!("ModuleBegin rejected ({} B)", bytes.len()),
        });
    }

    let chunk_size = client.negotiated_chunk().max(32);
    let window = client.negotiated_window().max(1);
    let mut send_offset = 0usize;
    let mut in_flight = VecDeque::with_capacity(window);
    let mut last_rewind = None;

    while send_offset < bytes.len() || !in_flight.is_empty() {
        while send_offset < bytes.len() && in_flight.len() < window {
            let end = (send_offset + chunk_size).min(bytes.len());
            let seq = client.send(&ModuleChunk {
                offset: send_offset as u32,
                data: &bytes[send_offset..end],
            })?;
            in_flight.push_back((seq, send_offset));
            send_offset = end;
        }

        if let Some((oldest_seq, chunk_start)) = in_flight.pop_front() {
            let (st, expected_off) =
                client.wait_ack(oldest_seq, ModuleChunk::ID, Duration::from_millis(2000))?;
            match st {
                StatusCode::Ok => {}
                StatusCode::OutOfOrder => {
                    // A missing byte cannot be ahead of the rejected chunk.
                    // A second rewind must have made progress since the first.
                    let expected = expected_off as usize;
                    if expected > chunk_start || last_rewind.is_some_and(|last| expected <= last) {
                        let _ = client.abort_module();
                        return Err(HostError::Rejected {
                            status: st,
                            msg: format!(
                                "ModuleChunk rejected invalid or repeated offset {expected} at {chunk_start}"
                            ),
                        });
                    }
                    last_rewind = Some(expected);
                    send_offset = expected;
                    in_flight.clear();
                    client.clear_acks();
                }
                other => {
                    return Err(HostError::Rejected {
                        status: other,
                        msg: format!("ModuleChunk NACK at expected={expected_off}"),
                    });
                }
            }
        }
    }

    client.send(&ModuleCommit {
        preview_idx,
        dark,
        theme,
    })?;

    let deadline = Instant::now() + Duration::from_millis(4000);
    loop {
        client.poll()?;
        if let Some(ev) = client.take_event(|e| matches!(e, HostEvent::ModuleStatus { .. })) {
            return Ok(ev);
        }
        if Instant::now() >= deadline {
            return Err(HostError::Timeout(String::from("waiting for ModuleStatus")));
        }
        if !client.poll_sleep().is_zero() {
            std::thread::sleep(client.poll_sleep());
        }
    }
}
