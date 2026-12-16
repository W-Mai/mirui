//! Sliding-window `.mirx` module uploader with `seq`-matched ACKs, `OutOfOrder` rewind,
//! and automatic single retry with `ModuleAbort`.

use alloc::format;
use alloc::string::String;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::client::{HostClient, HostError};
use super::events::HostEvent;
use crate::wire::{
    LiveLink, ModuleBegin, ModuleChunk, ModuleCommit, StatusCode, TransferId, WireMessage, crc32,
};

pub(crate) fn upload_module<L: LiveLink>(
    client: &mut HostClient<L>,
    token: &str,
    bytes: &[u8],
    preview_idx: u16,
    dark: bool,
    theme: &str,
) -> Result<HostEvent, HostError<L::Error>> {
    let info = client.device_info().ok_or_else(|| HostError::Rejected {
        status: StatusCode::Unsupported,
        msg: "Hello required before uploading".into(),
    })?;
    if bytes.is_empty()
        || bytes.len() > info.max_module_bytes as usize
        || token.len() > 64
        || theme.len() > 64
    {
        return Err(HostError::Rejected {
            status: StatusCode::TooLarge,
            msg: format!(
                "module or metadata exceeds device limit ({} B)",
                bytes.len()
            ),
        });
    }
    for attempt in 0..2 {
        let transfer = client
            .next_transfer_id()
            .ok_or_else(|| HostError::Rejected {
                status: StatusCode::OutOfOrder,
                msg: "new handshake required".into(),
            })?;
        match upload_bytes(client, token, bytes, transfer) {
            Ok(()) => {
                return commit(
                    client,
                    ModuleCommit {
                        transfer,
                        preview_idx,
                        dark,
                        theme,
                    },
                );
            }
            Err(HostError::Timeout(_)) if attempt == 0 => {
                let _ = client.abort_module();
            }
            Err(e) => {
                let _ = client.abort_module();
                return Err(e);
            }
        }
    }
    unreachable!()
}

fn upload_bytes<L: LiveLink>(
    client: &mut HostClient<L>,
    token: &str,
    bytes: &[u8],
    transfer: TransferId,
) -> Result<(), HostError<L::Error>> {
    client.clear_acks();
    client.link_mut().send_sync_pulse()?;

    let begin_seq = client.send(&ModuleBegin {
        transfer,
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
    let mut replays = 0;

    while send_offset < bytes.len() || !in_flight.is_empty() {
        while send_offset < bytes.len() && in_flight.len() < window {
            let end = (send_offset + chunk_size).min(bytes.len());
            let seq = client.send(&ModuleChunk {
                transfer,
                offset: send_offset as u32,
                data: &bytes[send_offset..end],
            })?;
            in_flight.push_back((seq, send_offset, end));
            send_offset = end;
        }

        // A cumulative ACK may be the only surviving reply for a window.
        // Replay just the unconfirmed suffix before the receiver times out.
        let ack = match client.wait_for_ack(ModuleChunk::ID, Duration::from_millis(650), |seq| {
            in_flight.iter().any(|p| p.0 == seq)
        }) {
            Err(HostError::Timeout(_)) if replays < 2 => {
                replays += 1;
                send_offset = in_flight[0].1;
                in_flight.clear();
                continue;
            }
            result => result?,
        };
        let expected = ack.arg as usize;
        let &(_, start, end) = in_flight
            .iter()
            .find(|p| p.0 == ack.req_seq)
            .expect("only outstanding requests can satisfy wait_for_ack");
        match ack.status {
            StatusCode::Ok => {
                let Some(through) = in_flight
                    .iter()
                    .position(|p| p.2 == expected && expected >= end)
                else {
                    return Err(HostError::Rejected {
                        status: StatusCode::InvalidPayload,
                        msg: format!("invalid cumulative ACK {expected}"),
                    });
                };
                in_flight.drain(..=through);
            }
            StatusCode::OutOfOrder => {
                // Rewind only to the start of an outstanding chunk, and
                // require progress between successive gaps.
                if expected > start
                    || last_rewind.is_some_and(|last| expected <= last)
                    || !in_flight.iter().any(|p| p.1 == expected)
                {
                    return Err(HostError::Rejected {
                        status: ack.status,
                        msg: format!(
                            "ModuleChunk rejected invalid or repeated offset {expected} at {start}"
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
                    msg: format!("ModuleChunk NACK at expected={expected}"),
                });
            }
        }
        replays = 0;
    }

    Ok(())
}

// A lost success reply only retries the same commit. A fresh Begin here
// would install the application twice and could discard live state.
fn commit<L: LiveLink>(
    client: &mut HostClient<L>,
    request: ModuleCommit<'_>,
) -> Result<HostEvent, HostError<L::Error>> {
    for _ in 0..2 {
        client.send(&request)?;
        let deadline = Instant::now() + Duration::from_millis(4000);
        while Instant::now() < deadline {
            client.poll()?;
            if let Some(ev) = client.take_event(|e| matches!(e, HostEvent::ModuleStatus { .. })) {
                return Ok(ev);
            }
            if !client.poll_sleep().is_zero() {
                std::thread::sleep(client.poll_sleep());
            }
        }
    }
    Err(HostError::Timeout(String::from("waiting for ModuleStatus")))
}
