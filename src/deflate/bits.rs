//! Least-significant-bit-first output.

#[derive(Default)]
pub(crate) struct BitWriter {
    bytes: Vec<u8>,
    pending: u64,
    used: u32,
}

impl BitWriter {
    pub(super) fn write(&mut self, value: u32, count: u8) {
        self.pending |= u64::from(value) << self.used;
        self.used += u32::from(count);
        while self.used >= 8 {
            self.bytes.push(self.pending as u8);
            self.pending >>= 8;
            self.used -= 8;
        }
    }

    pub(crate) fn align(&mut self) {
        if self.used > 0 {
            self.write(0, (8 - self.used) as u8);
        }
    }

    /// Appends whole bytes. The output must be aligned.
    pub(super) fn extend(&mut self, bytes: &[u8]) {
        debug_assert_eq!(self.used, 0);
        self.bytes.extend_from_slice(bytes);
    }

    pub(super) fn append(&mut self, other: &BitWriter) {
        for &byte in &other.bytes {
            self.write(u32::from(byte), 8);
        }
        self.write(other.pending as u32, other.used as u8);
    }

    /// Removes the completed bytes, and keeps the bits of an unfinished one.
    pub(crate) fn take(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.bytes)
    }
}
