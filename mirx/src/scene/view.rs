use crate::PayloadLimits;

use super::{Scene, VectorReadError};

/// Zero-copy, preflight-validated borrowed view over an encoded `VECTOR` chunk payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VectorView<'a> {
    payload: &'a [u8],
    decoded_bytes: usize,
}

impl<'a> VectorView<'a> {
    /// Validates the `VECTOR` chunk header, CRC32, and bounded syntax without
    /// allocating an owned [`Scene`].
    pub fn open(payload: &'a [u8], limits: &PayloadLimits) -> Result<Self, VectorReadError> {
        let decoded_bytes = super::codec::decoded_bytes(payload, limits)?;
        Ok(Self {
            payload,
            decoded_bytes,
        })
    }

    /// Heap payload of the owned scene as measured by the validating scan.
    pub const fn decoded_bytes(self) -> usize {
        self.decoded_bytes
    }

    /// Returns the raw validated `VECTOR` chunk payload bytes.
    pub const fn payload(self) -> &'a [u8] {
        self.payload
    }

    /// Decodes this payload into an owned [`Scene`] within `limits`.
    pub fn decode(self, limits: &PayloadLimits) -> Result<Scene, VectorReadError> {
        Scene::decode_with_limits(self.payload, limits)
    }
}
