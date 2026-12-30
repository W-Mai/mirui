//! Sliding-window `.mirx` module uploader with automatic Copy-Literal differential
//! transfer, `seq`-matched ACKs, `OutOfOrder` rewind, and transparent full fallback.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::client::{HostClient, HostError};
use super::events::{HostEvent, UploadKind, UploadStats};
use crate::wire::{
    Caps, DELTA_MIN_TARGET_BYTES, LiveLink, ModuleBegin, ModuleChunk, ModuleCommit,
    ModuleDeltaBegin, StatusCode, TransferId, WireMessage, crc32, crc32c,
    encode_delta_from_chunk_digests_if_smaller, encode_delta_if_smaller, mirx_chunk_count,
};

struct DeltaPlan {
    kind: UploadKind,
    base_len: u32,
    base_crc32: u32,
    patch: Vec<u8>,
}

pub(crate) fn upload_module<L: LiveLink>(
    client: &mut HostClient<L>,
    token: &str,
    bytes: &[u8],
    preview_idx: u16,
    dark: bool,
    theme: &str,
    allow_delta: bool,
) -> Result<HostEvent, HostError<L::Error>> {
    let info = client
        .device_info()
        .cloned()
        .ok_or_else(|| HostError::Rejected {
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

    let target_digest = crc32c(bytes);
    if allow_delta
        && info.caps.contains(Caps::DELTA_TRANSFER)
        && info.active_mirx_len > 0
        && bytes.len() > DELTA_MIN_TARGET_BYTES
        && let Some(plan) =
            build_delta_plan(client, info.active_mirx_len, info.active_mirx_crc32, bytes)
    {
        match attempt_delta_upload(
            client,
            token,
            bytes,
            target_digest,
            &plan,
            preview_idx,
            dark,
            theme,
        ) {
            Ok(ev) => {
                client.set_last_upload_stats(UploadStats {
                    kind: plan.kind,
                    target_bytes: bytes.len(),
                    wire_bytes: plan.patch.len(),
                });
                if matches!(ev, HostEvent::ModuleStatus { ok: true, .. }) {
                    client.record_active_mirx(bytes.to_vec());
                }
                return Ok(ev);
            }
            Err(HostError::Rejected { status, .. })
                if matches!(
                    status,
                    StatusCode::BaseMismatch | StatusCode::OutOfMemory | StatusCode::Unsupported
                ) =>
            {
                client.invalidate_base_cache(status == StatusCode::BaseMismatch);
            }
            Err(e) => return Err(e),
        }
    }

    let ev = upload_full(client, token, bytes, crc32(bytes), preview_idx, dark, theme)?;
    client.set_last_upload_stats(UploadStats {
        kind: UploadKind::Full,
        target_bytes: bytes.len(),
        wire_bytes: bytes.len(),
    });
    if matches!(ev, HostEvent::ModuleStatus { ok: true, .. }) {
        client.record_active_mirx(bytes.to_vec());
    }
    Ok(ev)
}

fn build_delta_plan<L: LiveLink>(
    client: &mut HostClient<L>,
    active_len: u32,
    active_crc32: u32,
    target: &[u8],
) -> Option<DeltaPlan> {
    if let Some(base) = client.matching_base_mirx(active_len, active_crc32) {
        let patch = encode_delta_if_smaller(base, target)?;
        return Some(DeltaPlan {
            kind: UploadKind::DeltaFullBase,
            base_len: active_len,
            base_crc32: active_crc32,
            patch,
        });
    }
    if mirx_chunk_count(target) == 0 {
        return None;
    }
    let chunks = if let Some(cached) = client.cached_active_chunks(active_len, active_crc32) {
        cached.to_vec()
    } else {
        client
            .query_active_chunks(Duration::from_millis(1500))
            .ok()?
    };
    let (base_len, base_crc32) = client
        .device_info()
        .map(|d| (d.active_mirx_len, d.active_mirx_crc32))
        .unwrap_or((active_len, active_crc32));
    if base_len == 0 || chunks.is_empty() {
        return None;
    }
    let patch = encode_delta_from_chunk_digests_if_smaller(&chunks, target)?;
    Some(DeltaPlan {
        kind: UploadKind::DeltaChunkBase,
        base_len,
        base_crc32,
        patch,
    })
}

#[allow(clippy::too_many_arguments)]
fn attempt_delta_upload<L: LiveLink>(
    client: &mut HostClient<L>,
    token: &str,
    target: &[u8],
    target_crc: u32,
    plan: &DeltaPlan,
    preview_idx: u16,
    dark: bool,
    theme: &str,
) -> Result<HostEvent, HostError<L::Error>> {
    for attempt in 0..2 {
        let transfer = client
            .next_transfer_id()
            .ok_or_else(|| HostError::Rejected {
                status: StatusCode::OutOfOrder,
                msg: "new handshake required".into(),
            })?;
        match begin_and_stream_delta(
            client,
            token,
            target.len() as u32,
            target_crc,
            plan,
            transfer,
        ) {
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
                if !matches!(
                    e,
                    HostError::Rejected {
                        status: StatusCode::BaseMismatch
                            | StatusCode::OutOfMemory
                            | StatusCode::Unsupported,
                        ..
                    }
                ) {
                    let _ = client.abort_module();
                }
                return Err(e);
            }
        }
    }
    unreachable!()
}

fn begin_and_stream_delta<L: LiveLink>(
    client: &mut HostClient<L>,
    token: &str,
    target_len: u32,
    target_crc32: u32,
    plan: &DeltaPlan,
    transfer: TransferId,
) -> Result<(), HostError<L::Error>> {
    client.clear_acks();
    client.link_mut().send_sync_pulse()?;

    let begin_seq = client.send(&ModuleDeltaBegin {
        transfer,
        base_len: plan.base_len,
        base_crc32: plan.base_crc32,
        target_len,
        target_crc32,
        patch_len: plan.patch.len() as u32,
        patch_crc32: crc32(&plan.patch),
        token,
    })?;
    let (status, _) =
        client.wait_ack(begin_seq, ModuleDeltaBegin::ID, Duration::from_millis(2500))?;
    if !status.is_ok() {
        return Err(HostError::Rejected {
            status,
            msg: format!(
                "ModuleDeltaBegin rejected (patch {} B -> target {} B)",
                plan.patch.len(),
                target_len
            ),
        });
    }
    stream_chunks(client, &plan.patch, transfer)
}

fn upload_full<L: LiveLink>(
    client: &mut HostClient<L>,
    token: &str,
    bytes: &[u8],
    bytes_crc: u32,
    preview_idx: u16,
    dark: bool,
    theme: &str,
) -> Result<HostEvent, HostError<L::Error>> {
    for attempt in 0..2 {
        let transfer = client
            .next_transfer_id()
            .ok_or_else(|| HostError::Rejected {
                status: StatusCode::OutOfOrder,
                msg: "new handshake required".into(),
            })?;
        match begin_and_stream_full(client, token, bytes, bytes_crc, transfer) {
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

fn begin_and_stream_full<L: LiveLink>(
    client: &mut HostClient<L>,
    token: &str,
    bytes: &[u8],
    bytes_crc: u32,
    transfer: TransferId,
) -> Result<(), HostError<L::Error>> {
    client.clear_acks();
    client.link_mut().send_sync_pulse()?;

    let begin_seq = client.send(&ModuleBegin {
        transfer,
        total_len: bytes.len() as u32,
        crc32: bytes_crc,
        token,
    })?;
    let (status, _) = client.wait_ack(begin_seq, ModuleBegin::ID, Duration::from_millis(2500))?;
    if !status.is_ok() {
        return Err(HostError::Rejected {
            status,
            msg: format!("ModuleBegin rejected ({} B)", bytes.len()),
        });
    }
    stream_chunks(client, bytes, transfer)
}

fn stream_chunks<L: LiveLink>(
    client: &mut HostClient<L>,
    bytes: &[u8],
    transfer: TransferId,
) -> Result<(), HostError<L::Error>> {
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
