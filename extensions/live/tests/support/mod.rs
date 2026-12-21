#![allow(dead_code)]

use mirui::app::{App, HeadlessFlush};
use mirui::surface::framebuf::FramebufSurface;
use mirui_live::wire::{Hello, PROTOCOL_VERSION, WireMessage, encode_message};

pub type TestApp = App<FramebufSurface<HeadlessFlush>>;

/// Encode a wire message into an owned frame buffer sized up to `capacity`.
pub fn encode_frame<'m>(seq: u16, msg: impl WireMessage<'m>, capacity: usize) -> Vec<u8> {
    let mut out = vec![0u8; capacity];
    let len = encode_message(seq, &msg, &mut out).expect("encode wire message");
    out.truncate(len);
    out
}

/// Encode a wire message directly into a reusable buffer without reallocating
/// when `buf` already has `capacity`.
pub fn encode_into<'m>(seq: u16, msg: impl WireMessage<'m>, buf: &mut Vec<u8>, capacity: usize) {
    buf.resize(capacity, 0);
    let len = encode_message(seq, &msg, buf).expect("encode wire message");
    buf.truncate(len);
}

/// Encode a `Hello` handshake frame with standard window size 1.
pub fn encode_hello(
    seq: u16,
    proto_version: u8,
    max_frame: u16,
    buf: &mut Vec<u8>,
    capacity: usize,
) {
    encode_into(
        seq,
        Hello {
            proto_version,
            max_frame,
            window_size: 1,
        },
        buf,
        capacity,
    );
}

pub fn default_hello(seq: u16, max_frame: u16, buf: &mut Vec<u8>, capacity: usize) {
    encode_hello(seq, PROTOCOL_VERSION, max_frame, buf, capacity);
}
