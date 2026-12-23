#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_verify)]
#[derive(Clone, Copy, Debug)]
pub(super) enum BufferError {
    SizeOverflow,
    Truncated { offset: usize },
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(super) struct Cursor<'a> {
    pub(super) bytes: &'a [u8],
    pub(super) position: usize,
}
#[cfg_attr(verus_keep_ghost, verus_verify)]
impl<'a> Cursor<'a> {
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                ret.bytes == bytes && ret.position == 0,
    ))]
    pub(super) fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                ret == (self.position == self.bytes.len()),
    ))]
    pub(super) fn is_empty(&self) -> bool {
        self.position == self.bytes.len()
    }
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            requires
                old(self).position <= old(self).bytes.len(),
            ensures
                final(self).bytes == old(self).bytes,
                final(self).position <= final(self).bytes.len(),
                match ret {
                    Ok(slice) => {
                        slice.len() == count
                            && final(self).position == old(self).position + count
                            && count <= final(self).bytes.len() - old(self).position
                    },
                    Err(_) => final(self).position == old(self).position,
                },
    ))]
    pub(super) fn take(&mut self, count: usize) -> Result<&'a [u8], BufferError> {
        let end = self
            .position
            .checked_add(count)
            .ok_or(BufferError::SizeOverflow)?;
        if end > self.bytes.len() {
            return Err(BufferError::Truncated {
                offset: self.position,
            });
        }
        let bytes = &self.bytes[self.position..end];
        self.position = end;
        Ok(bytes)
    }
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            requires
                old(self).position <= old(self).bytes.len(),
            ensures
                final(self).bytes == old(self).bytes,
                final(self).position <= final(self).bytes.len(),
                match ret {
                    Ok(_) => final(self).position == old(self).position + 1,
                    Err(_) => final(self).position == old(self).position,
                },
    ))]
    pub(super) fn byte(&mut self) -> Result<u8, BufferError> {
        Ok(self.take(1)?[0])
    }
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(super) struct Emitter<'a> {
    pub(super) output: Option<&'a mut [u8]>,
    pub(super) position: usize,
}
#[cfg_attr(verus_keep_ghost, verus_verify)]
impl Emitter<'_> {
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            ensures
                ret.output.is_none() && ret.position == 0,
    ))]
    pub(super) fn count() -> Self {
        Self {
            output: None,
            position: 0,
        }
    }
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ret =>
            requires
                match old(self).output {
                    Some(out) => old(self).position as int + bytes.len() as int <= out.len() as int,
                    None => true,
                },
            ensures
                match ret {
                    Ok(()) => final(self).position == old(self).position + bytes.len(),
                    Err(_) => final(self).position == old(self).position,
                },
    ))]
    pub(super) fn put(&mut self, bytes: &[u8]) -> Result<(), BufferError> {
        let end = self
            .position
            .checked_add(bytes.len())
            .ok_or(BufferError::SizeOverflow)?;
        if let Some(output) = &mut self.output {
            output[self.position..end].copy_from_slice(bytes);
        }
        self.position = end;
        Ok(())
    }
}
