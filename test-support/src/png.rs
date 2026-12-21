//! Minimal PNG validation and synthetic RGBA PNG fixture encoding.

use std::path::Path;

const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

/// Read a PNG file from `path`, assert its signature and minimum size, and return its bytes.
pub fn assert_valid_png_file(path: &Path) -> Vec<u8> {
    let bytes = std::fs::read(path)
        .unwrap_or_else(|err| panic!("failed to read PNG {}: {err}", path.display()));
    assert_valid_png_bytes(&bytes);
    bytes
}

/// Assert that `bytes` start with the PNG signature and contain a valid IHDR header.
pub fn assert_valid_png_bytes(bytes: &[u8]) {
    assert!(bytes.len() > 64, "PNG too small: {} bytes", bytes.len());
    assert_eq!(&bytes[..8], &PNG_SIGNATURE, "missing PNG signature");
    assert_eq!(&bytes[12..16], b"IHDR", "missing PNG IHDR chunk");
}

/// Minimal uncompressed RGBA PNG generator (valid IHDR + stored IDAT + IEND).
pub fn minimal_rgba_png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if (crc & 1) != 0 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    fn adler32(data: &[u8]) -> u32 {
        let (mut a, mut b) = (1u32, 0u32);
        for &byte in data {
            a = (a + u32::from(byte)) % 65_521;
            b = (b + a) % 65_521;
        }
        (b << 16) | a
    }

    fn push_chunk(out: &mut Vec<u8>, tag: &[u8; 4], payload: &[u8]) {
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(tag);
        out.extend_from_slice(payload);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }

    let mut row = Vec::with_capacity(1 + (width * 4) as usize);
    row.push(0); // filter type None
    for _ in 0..width {
        row.extend_from_slice(&rgba);
    }
    let mut raw = Vec::with_capacity(height as usize * row.len());
    for _ in 0..height {
        raw.extend_from_slice(&row);
    }
    assert!(
        raw.len() <= usize::from(u16::MAX),
        "minimal_rgba_png supports payloads up to 65535 bytes"
    );

    let mut zlib = Vec::with_capacity(2 + 5 + raw.len() + 4);
    zlib.extend_from_slice(&[0x78, 0x01]);
    let len = raw.len() as u16;
    zlib.push(0x01); // BFINAL=1, BTYPE=00 (stored)
    zlib.extend_from_slice(&len.to_le_bytes());
    zlib.extend_from_slice(&(!len).to_le_bytes());
    zlib.extend_from_slice(&raw);
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA

    let mut png = Vec::new();
    png.extend_from_slice(&PNG_SIGNATURE);
    push_chunk(&mut png, b"IHDR", &ihdr);
    push_chunk(&mut png, b"IDAT", &zlib);
    push_chunk(&mut png, b"IEND", &[]);
    png
}
