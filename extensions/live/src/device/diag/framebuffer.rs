//! Zero-full-copy paged framebuffer screenshot readback (`QueryFramebuffer` / `FramebufferPage`).
//!
//! Streams raw or pixel-width RLE encoded slices directly out of the surface's
//! active framebuffer into `DeviceTx`'s frame buffer with zero heap allocation.

use mirui::render::texture::Texture;

use crate::device::channel::DeviceTx;
use crate::wire::{
    FrameEncoding, FramebufferPage, LiveLink, QueryFramebuffer, StatusCode, WireColorFormat,
    WireMessage, encode_message, stream_rle_pixels, wire_format_bpp,
};

#[derive(Clone, Copy, Default)]
struct CaptureMeta {
    token: u16,
    width: u16,
    height: u16,
    color_format: WireColorFormat,
    encoding: FrameEncoding,
    total: u32,
    crc32c: u32,
}

pub(super) struct FramebufferService {
    last: Option<CaptureMeta>,
}

impl FramebufferService {
    pub(super) const fn new() -> Self {
        Self { last: None }
    }

    pub(super) fn reset(&mut self) {
        self.last = None;
    }

    /// Serve one [`QueryFramebuffer`] page directly from `tex` with zero heap allocation.
    pub(super) fn reply_from_texture<L: LiveLink>(
        &mut self,
        tx: &mut DeviceTx<'_, L>,
        req_seq: u16,
        query: QueryFramebuffer,
        tex: &Texture<'_>,
    ) {
        let Ok(pixels) = tex.read_pixels() else {
            tx.ack(req_seq, QueryFramebuffer::ID, StatusCode::Unsupported, 0);
            return;
        };
        let Some(direct_fmt) = pixels.direct_format() else {
            tx.ack(req_seq, QueryFramebuffer::ID, StatusCode::Unsupported, 0);
            return;
        };
        let width = pixels.width();
        let height = pixels.height();
        let color_format = WireColorFormat::from(direct_fmt);
        let bpp = wire_format_bpp(color_format);
        let Some(row_bytes) = usize::from(width).checked_mul(bpp) else {
            tx.ack(req_seq, QueryFramebuffer::ID, StatusCode::InvalidPayload, 0);
            return;
        };
        let stride = pixels.stride();
        if stride < row_bytes {
            tx.ack(req_seq, QueryFramebuffer::ID, StatusCode::InvalidPayload, 0);
            return;
        }
        let raw_bytes = pixels.bytes();
        let Some(total_raw) = row_bytes.checked_mul(usize::from(height)) else {
            tx.ack(req_seq, QueryFramebuffer::ID, StatusCode::TooLarge, 0);
            return;
        };

        // Recompute (total, crc32c) on a fresh capture token or offset 0, or if geometry changed.
        let need_meta = query.offset == 0
            || self.last.is_none_or(|m| {
                m.token != query.token
                    || m.width != width
                    || m.height != height
                    || m.color_format != color_format
                    || m.encoding != query.encoding
            });

        let meta = if need_meta {
            let mut crc_state = !0u32;
            let mut total = 0usize;
            match query.encoding {
                FrameEncoding::Raw => {
                    for y in 0..usize::from(height) {
                        let Some(row) = y
                            .checked_mul(stride)
                            .and_then(|s| s.checked_add(row_bytes).map(|e| (s, e)))
                            .and_then(|(s, e)| raw_bytes.get(s..e))
                        else {
                            tx.ack(req_seq, QueryFramebuffer::ID, StatusCode::InvalidPayload, 0);
                            return;
                        };
                        crc_state = crc32c_update(crc_state, row);
                        total += row.len();
                    }
                }
                FrameEncoding::Rle => {
                    if stride == row_bytes && raw_bytes.len() >= total_raw {
                        stream_rle_pixels(&raw_bytes[..total_raw], bpp, |chunk| {
                            crc_state = crc32c_update(crc_state, chunk);
                            total += chunk.len();
                            true
                        });
                    } else {
                        for y in 0..usize::from(height) {
                            let Some(row) = y
                                .checked_mul(stride)
                                .and_then(|s| s.checked_add(row_bytes).map(|e| (s, e)))
                                .and_then(|(s, e)| raw_bytes.get(s..e))
                            else {
                                tx.ack(
                                    req_seq,
                                    QueryFramebuffer::ID,
                                    StatusCode::InvalidPayload,
                                    0,
                                );
                                return;
                            };
                            stream_rle_pixels(row, bpp, |chunk| {
                                crc_state = crc32c_update(crc_state, chunk);
                                total += chunk.len();
                                true
                            });
                        }
                    }
                }
            }
            let meta = CaptureMeta {
                token: query.token,
                width,
                height,
                color_format,
                encoding: query.encoding,
                total: total as u32,
                crc32c: !crc_state,
            };
            self.last = Some(meta);
            meta
        } else {
            self.last.expect("checked Some above")
        };

        let offset = query.offset as usize;
        let total = meta.total as usize;
        if offset > total {
            tx.ack(
                req_seq,
                QueryFramebuffer::ID,
                StatusCode::InvalidPayload,
                meta.total,
            );
            return;
        }

        let res = tx.send_encoded(|buf| {
            let max_data = buf.len().saturating_sub(FramebufferPage::HEADER);
            if max_data == 0 && offset < total {
                return Err(StatusCode::TooLarge);
            }
            let want = max_data.min(total - offset);
            // Collect `[offset..offset + want]` directly into a stack slice (<= DEFAULT_MAX_FRAME).
            let mut page_buf = [0u8; 512];
            let want = want.min(page_buf.len());
            let mut collector = WindowCollector {
                buf: &mut page_buf,
                offset,
                want,
                written: 0,
                cursor: 0,
            };

            match query.encoding {
                FrameEncoding::Raw => {
                    if stride == row_bytes && raw_bytes.len() >= total_raw {
                        let slice_end = (offset + want).min(total_raw);
                        if offset < slice_end {
                            let slice = &raw_bytes[offset..slice_end];
                            collector.buf[..slice.len()].copy_from_slice(slice);
                            collector.written = slice.len();
                        }
                    } else {
                        for y in 0..usize::from(height) {
                            let row = y
                                .checked_mul(stride)
                                .and_then(|s| s.checked_add(row_bytes).map(|e| (s, e)))
                                .and_then(|(s, e)| raw_bytes.get(s..e))
                                .ok_or(StatusCode::InvalidPayload)?;
                            collector.push(row);
                            if collector.is_full() {
                                break;
                            }
                        }
                    }
                }
                FrameEncoding::Rle => {
                    if stride == row_bytes && raw_bytes.len() >= total_raw {
                        stream_rle_pixels(&raw_bytes[..total_raw], bpp, |chunk| {
                            collector.push(chunk);
                            !collector.is_full()
                        });
                    } else {
                        for y in 0..usize::from(height) {
                            let row = y
                                .checked_mul(stride)
                                .and_then(|s| s.checked_add(row_bytes).map(|e| (s, e)))
                                .and_then(|(s, e)| raw_bytes.get(s..e))
                                .ok_or(StatusCode::InvalidPayload)?;
                            stream_rle_pixels(row, bpp, |chunk| {
                                collector.push(chunk);
                                !collector.is_full()
                            });
                            if collector.is_full() {
                                break;
                            }
                        }
                    }
                }
            }
            let written = collector.written;

            let page = FramebufferPage {
                token: meta.token,
                width: meta.width,
                height: meta.height,
                color_format: meta.color_format,
                encoding: meta.encoding,
                offset: query.offset,
                total: meta.total,
                crc32c: meta.crc32c,
                data: &page_buf[..written],
            };
            encode_message(req_seq, &page, buf).ok_or(StatusCode::TooLarge)
        });
        if let Err(status) = res {
            tx.ack(req_seq, QueryFramebuffer::ID, status, 0);
        }
    }
}

struct WindowCollector<'a> {
    buf: &'a mut [u8],
    offset: usize,
    want: usize,
    written: usize,
    cursor: usize,
}

impl WindowCollector<'_> {
    #[inline]
    fn is_full(&self) -> bool {
        self.written >= self.want
    }

    #[inline]
    fn push(&mut self, chunk: &[u8]) {
        let end = self.cursor + chunk.len();
        if end > self.offset && self.written < self.want {
            let src_start = self.offset.saturating_sub(self.cursor);
            let avail = chunk.len() - src_start;
            let take = avail.min(self.want - self.written);
            self.buf[self.written..self.written + take]
                .copy_from_slice(&chunk[src_start..src_start + take]);
            self.written += take;
        }
        self.cursor = end;
    }
}

#[inline]
fn crc32c_update(mut crc: u32, data: &[u8]) -> u32 {
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if (crc & 1) != 0 {
                (crc >> 1) ^ 0x82F6_3B78
            } else {
                crc >> 1
            };
        }
    }
    crc
}
