//! Serialize one requested window directly into the negotiated transmit buffer.

use super::channel::DeviceTx;
use crate::wire::{
    API_FLAG_HAS_DESC, ApiDescPage, CapsManifest, LiveLink, MANIFEST_VERSION, MAX_API_DESC_BYTES,
    MAX_MANIFEST_BYTES, QueryApiDesc, QueryCaps, StatusCode, WireMessage, WireWriter,
    cobs::update_crc32,
};
use mirui_schema::api::{ApiDescription, wire as api_wire};
use mirvm::native::{NativeCalls, NativeRegistry};

// The same bytes determine the page, total length and checksum. No session
// owns a copy of the registry. Repeating a query never advances a cursor.
struct Window<'a> {
    start: usize,
    output: &'a mut [u8],
    total: usize,
    crc: u32,
}

impl Window<'_> {
    fn bytes(&mut self, data: &[u8]) -> Result<(), StatusCode> {
        let end = self
            .total
            .checked_add(data.len())
            .ok_or(StatusCode::TooLarge)?;
        if end > MAX_MANIFEST_BYTES as usize {
            return Err(StatusCode::TooLarge);
        }
        let left = self.start.max(self.total);
        let right = end.min(self.start + self.output.len());
        if left < right {
            self.output[left - self.start..right - self.start]
                .copy_from_slice(&data[left - self.total..right - self.total]);
        }
        self.total = end;
        self.crc = update_crc32(self.crc, data);
        Ok(())
    }

    fn write(
        &mut self,
        registry: &NativeRegistry,
        projective: Option<bool>,
        exported_apis: &[&'static ApiDescription],
    ) -> Result<(), StatusCode> {
        let apis = registry.installed();
        let count = u16::try_from(apis.len()).map_err(|_| StatusCode::TooLarge)?;
        let drawing = match projective {
            None => 0,
            Some(false) => 1,
            Some(true) => 2,
        };
        self.bytes(&[MANIFEST_VERSION, drawing])?;
        self.bytes(&count.to_le_bytes())?;
        for api in apis {
            let dep = api.dependency();
            let name = dep.namespace.as_bytes();
            let len = u16::try_from(name.len()).map_err(|_| StatusCode::TooLarge)?;
            self.bytes(&len.to_le_bytes())?;
            self.bytes(name)?;
            self.bytes(&dep.version.to_le_bytes())?;
            self.bytes(&dep.fingerprint.to_le_bytes())?;
            let has_desc = dep.namespace != "lang"
                && exported_apis.iter().any(|desc| {
                    desc.namespace == dep.namespace
                        && desc.version == dep.version
                        && desc.fingerprint == dep.fingerprint
                });
            let flags = if has_desc { API_FLAG_HAS_DESC } else { 0 };
            self.bytes(&[flags])?;
            let (selection, count) = match api.calls() {
                NativeCalls::Dense(n) => (0, n),
                NativeCalls::Selected(ids) => (1, ids.len() as u32),
            };
            self.bytes(&[selection])?;
            self.bytes(&count.to_le_bytes())?;
            let components = api.component_ids();
            self.bytes(&(components.len() as u32).to_le_bytes())?;
            if let NativeCalls::Selected(ids) = api.calls() {
                for id in ids {
                    self.bytes(&id.to_le_bytes())?;
                }
            }
            for id in components {
                self.bytes(&id.to_le_bytes())?;
            }
        }
        Ok(())
    }
}

pub(super) fn reply<L: LiveLink + ?Sized>(
    tx: &mut DeviceTx<'_, L>,
    seq: u16,
    query: QueryCaps,
    registry: &NativeRegistry,
    projective: Option<bool>,
    exported_apis: &[&'static ApiDescription],
) -> Result<(), StatusCode> {
    if query.offset >= MAX_MANIFEST_BYTES {
        return Err(StatusCode::OutOfOrder);
    }
    tx.send_encoded(|buf| {
        if buf.len() <= CapsManifest::HEADER {
            return Err(StatusCode::TooLarge);
        }
        let (header, data) = buf.split_at_mut(CapsManifest::HEADER);
        let mut page = Window {
            start: query.offset as usize,
            output: data,
            total: 0,
            crc: u32::MAX,
        };
        page.write(registry, projective, exported_apis)?;
        if page.start >= page.total {
            return Err(StatusCode::OutOfOrder);
        }
        let len = page.output.len().min(page.total - page.start);
        let msg = CapsManifest {
            token: query.token,
            offset: query.offset,
            total: page.total as u32,
            crc32: !page.crc,
            data: &page.output[..len],
        };
        let mut w = WireWriter::new(header);
        w.u8(CapsManifest::ID)
            .and_then(|_| w.u16(seq))
            .and_then(|_| msg.write_header(&mut w))
            .ok_or(StatusCode::TooLarge)?;
        Ok(w.finish() + len)
    })
}

/// Stream one `.mrapi` byte window directly into the negotiated transmit buffer
/// with zero heap allocations.
pub(super) fn reply_api_desc<L: LiveLink + ?Sized>(
    tx: &mut DeviceTx<'_, L>,
    seq: u16,
    query: QueryApiDesc<'_>,
    desc: &'static ApiDescription,
) -> Result<(), StatusCode> {
    if query.offset >= MAX_API_DESC_BYTES {
        return Err(StatusCode::OutOfOrder);
    }
    tx.send_encoded(|buf| {
        if buf.len() <= ApiDescPage::HEADER {
            return Err(StatusCode::TooLarge);
        }
        let (header, data) = buf.split_at_mut(ApiDescPage::HEADER);
        let window = api_wire::encode_window(desc, query.offset, data);
        if window.total_len > MAX_API_DESC_BYTES {
            return Err(StatusCode::TooLarge);
        }
        if query.offset >= window.total_len || window.written == 0 {
            return Err(StatusCode::OutOfOrder);
        }
        let msg = ApiDescPage {
            token: query.token,
            offset: query.offset,
            total: window.total_len,
            crc32: window.crc32,
            data: &data[..window.written],
        };
        let mut w = WireWriter::new(header);
        w.u8(ApiDescPage::ID)
            .and_then(|_| w.u16(seq))
            .and_then(|_| msg.write_header(&mut w))
            .ok_or(StatusCode::TooLarge)?;
        Ok(w.finish() + window.written)
    })
}
