use crate::crc32;

pub(crate) const VERSION: u8 = 1;
pub(crate) const CRC_TRAILER_LEN: usize = 4;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EnvelopeError {
    Truncated { needed: usize, available: usize },
    UnsupportedVersion(u8),
    PayloadLengthMismatch { expected: usize, actual: usize },
    CrcMismatch { expected: u32, actual: u32 },
    SizeOverflow,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Envelope<'a> {
    covered: &'a [u8],
    stored_crc: u32,
    payload_len: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ExactEnvelope<'a>(Envelope<'a>);

impl<'a> Envelope<'a> {
    pub(crate) fn open_v1(
        payload: &'a [u8],
        minimum_covered_len: usize,
    ) -> Result<Self, EnvelopeError> {
        let Some(&version) = payload.first() else {
            return Err(EnvelopeError::Truncated {
                needed: 1,
                available: 0,
            });
        };
        if version != VERSION {
            return Err(EnvelopeError::UnsupportedVersion(version));
        }

        let minimum_payload_len = checked_payload_len(minimum_covered_len.max(1))?;
        if payload.len() < minimum_payload_len {
            return Err(EnvelopeError::Truncated {
                needed: minimum_payload_len,
                available: payload.len(),
            });
        }

        let crc_offset = payload.len() - CRC_TRAILER_LEN;
        let _ = checked_payload_len(crc_offset)?;
        let (covered, trailer) = payload.split_at(crc_offset);
        let stored_crc = u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
        Ok(Self {
            covered,
            stored_crc,
            payload_len: payload.len(),
        })
    }

    pub(crate) const fn covered(self) -> &'a [u8] {
        self.covered
    }

    pub(crate) fn body(self) -> &'a [u8] {
        &self.covered[1..]
    }

    pub(crate) fn validate_exact_end(
        self,
        expected_covered_len: usize,
    ) -> Result<ExactEnvelope<'a>, EnvelopeError> {
        let expected = checked_payload_len(expected_covered_len)?;
        if expected != self.payload_len {
            return Err(EnvelopeError::PayloadLengthMismatch {
                expected,
                actual: self.payload_len,
            });
        }
        Ok(ExactEnvelope(self))
    }
}

impl<'a> ExactEnvelope<'a> {
    pub(crate) const fn covered(self) -> &'a [u8] {
        self.0.covered
    }

    pub(crate) fn body(self) -> &'a [u8] {
        &self.0.covered[1..]
    }

    pub(crate) fn validate_crc(self) -> Result<(), EnvelopeError> {
        let actual = crc32::compute(self.0.covered);
        if self.0.stored_crc != actual {
            return Err(EnvelopeError::CrcMismatch {
                expected: self.0.stored_crc,
                actual,
            });
        }
        Ok(())
    }
}

pub(crate) fn checked_payload_len(covered_len: usize) -> Result<usize, EnvelopeError> {
    let payload_len = covered_len
        .checked_add(CRC_TRAILER_LEN)
        .ok_or(EnvelopeError::SizeOverflow)?;
    let _ = u32::try_from(payload_len).map_err(|_| EnvelopeError::SizeOverflow)?;
    Ok(payload_len)
}

pub(crate) fn write_crc_trailer(covered: &[u8], trailer: &mut [u8; CRC_TRAILER_LEN]) {
    *trailer = crc32::compute(covered).to_le_bytes();
}

#[cfg(test)]
#[path = "../../tests/unit/payload/envelope.rs"]
mod tests;
