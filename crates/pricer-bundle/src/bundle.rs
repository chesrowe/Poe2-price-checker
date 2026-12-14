//! One `.bundle.bin`: a header, then Oodle-compressed blocks that each
//! decompress to `granularity` bytes (the last one to what is left).
//!
//! ```text
//! u32 uncompressed_size, u32 total_payload_size, u32 head_payload_size
//! u32 first_file_encode, u32 unknown, u64 uncompressed_size,
//! u64 total_payload_size, u32 block_count, u32 granularity, u32 unknown[4]
//! u32 block_sizes[block_count]
//! blocks
//! ```

use std::ops::Range;

use crate::Error;

const HEAD_FIXED: usize = 60;
/// The largest block accepted (the game's are 256 KiB).
const MAX_BLOCK: usize = 64 << 20;

pub struct Bundle {
    data: Vec<u8>,
    uncompressed_size: usize,
    granularity: usize,
    /// Each block's bytes within `data`.
    blocks: Vec<Range<usize>>,
}

impl Bundle {
    /// Reads a bundle's header; `name` is for errors.
    pub fn parse(data: Vec<u8>, name: &str) -> Result<Self, Error> {
        let bad = |why: &str| Error::Format(format!("{name}: {why}"));
        let u32_at = |at: usize| -> Result<u32, Error> {
            data.get(at..at + 4)
                .map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")))
                .ok_or_else(|| bad("too short"))
        };
        let u64_at = |at: usize| -> Result<u64, Error> {
            data.get(at..at + 8)
                .map(|b| u64::from_le_bytes(b.try_into().expect("8 bytes")))
                .ok_or_else(|| bad("too short"))
        };
        let uncompressed_size =
            usize::try_from(u64_at(20)?).map_err(|_| bad("uncompressed size too large"))?;
        let block_count = u32_at(36)? as usize;
        let granularity = u32_at(40)? as usize;
        if granularity == 0 {
            return Err(bad("block size 0"));
        }
        // Blocks are 256 KiB in the game's files; each is decompressed into a
        // buffer of this size, so a damaged one mustn't ask for gigabytes.
        if granularity > MAX_BLOCK {
            return Err(bad("blocks too big"));
        }
        if block_count != uncompressed_size.div_ceil(granularity) {
            return Err(bad("block count doesn't match the size"));
        }
        // The block sizes must all be there before anything is sized from
        // the count: a damaged or half-written file (a patch in progress)
        // could otherwise ask for gigabytes and abort the program.
        let sizes_end = block_count
            .checked_mul(4)
            .and_then(|n| n.checked_add(HEAD_FIXED))
            .filter(|end| *end <= data.len())
            .ok_or_else(|| bad("too short for its block count"))?;
        let mut blocks = Vec::with_capacity(block_count);
        let mut at = sizes_end;
        for i in 0..block_count {
            let size = u32_at(HEAD_FIXED + 4 * i)? as usize;
            let end = at + size;
            if end > data.len() {
                return Err(bad("a block runs past the end"));
            }
            blocks.push(at..end);
            at = end;
        }
        Ok(Self {
            data,
            uncompressed_size,
            granularity,
            blocks,
        })
    }

    pub fn uncompressed_size(&self) -> usize {
        self.uncompressed_size
    }

    pub fn block_count(&self) -> usize {
        self.blocks.len()
    }

    /// Decompresses block `i`.
    pub fn block(&self, i: usize) -> Result<Vec<u8>, Error> {
        let start = i * self.granularity;
        let len = self.granularity.min(self.uncompressed_size - start);
        let mut out = vec![0; len];
        // The decoder panics on some damaged blocks instead of failing: that
        // is an error here, not the end of the thread (or a poisoned lock).
        let input = &self.data[self.blocks[i].clone()];
        let written = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            oozextract::Extractor::new().read_from_slice(input, &mut out)
        }))
        .map_err(|_| Error::Decompress(format!("block {i}: damaged")))?
        .map_err(|e| Error::Decompress(format!("block {i}: {e:?}")))?;
        if written != len {
            return Err(Error::Decompress(format!(
                "block {i}: {written} bytes, expected {len}"
            )));
        }
        Ok(out)
    }

    /// `len` bytes from `offset` of the uncompressed content, decompressing
    /// only the blocks they span.
    pub fn read(&self, offset: usize, len: usize) -> Result<Vec<u8>, Error> {
        let end = offset
            .checked_add(len)
            .filter(|e| *e <= self.uncompressed_size)
            .ok_or_else(|| Error::Format("a file runs past its bundle's end".into()))?;
        let mut out = Vec::with_capacity(len);
        for i in offset / self.granularity..end.div_ceil(self.granularity) {
            let block = self.block(i)?;
            let block_start = i * self.granularity;
            let from = offset.saturating_sub(block_start);
            let to = (end - block_start).min(block.len());
            out.extend_from_slice(&block[from..to]);
        }
        Ok(out)
    }

    /// A reader over the content that decompresses blocks only as it goes.
    pub fn reader(&self) -> Reader<'_> {
        Reader {
            bundle: self,
            buf: Vec::new(),
            next_block: 0,
            pos: 0,
        }
    }
}

/// Reads a bundle's content from the start, block by block (the index needs
/// only its first tables, not the whole content).
pub struct Reader<'a> {
    bundle: &'a Bundle,
    buf: Vec<u8>,
    next_block: usize,
    pos: usize,
}

impl Reader<'_> {
    pub fn take(&mut self, n: usize) -> Result<&[u8], Error> {
        if self.buf.len() < self.pos + n {
            // What was read is done with: keep only the unread rest.
            self.buf.drain(..self.pos);
            self.pos = 0;
        }
        while self.buf.len() < self.pos + n {
            if self.next_block == self.bundle.block_count() {
                return Err(Error::Format("the index ends early".into()));
            }
            let block = self.bundle.block(self.next_block)?;
            self.buf.extend_from_slice(&block);
            self.next_block += 1;
        }
        let out = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }

    pub fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().expect("4 bytes"),
        ))
    }

    pub fn u64(&mut self) -> Result<u64, Error> {
        Ok(u64::from_le_bytes(
            self.take(8)?.try_into().expect("8 bytes"),
        ))
    }

    /// Everything not read yet, to the content's end.
    pub fn rest(&mut self) -> Result<Vec<u8>, Error> {
        let mut out = self.buf.split_off(self.pos);
        self.buf.clear();
        self.pos = 0;
        while self.next_block < self.bundle.block_count() {
            out.extend_from_slice(&self.bundle.block(self.next_block)?);
            self.next_block += 1;
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bundle header of `size` bytes, `count` blocks of `granularity`.
    fn header(size: u64, count: u32, granularity: u32) -> Vec<u8> {
        let mut data = vec![0; HEAD_FIXED];
        data[20..28].copy_from_slice(&size.to_le_bytes());
        data[36..40].copy_from_slice(&count.to_le_bytes());
        data[40..44].copy_from_slice(&granularity.to_le_bytes());
        data
    }

    #[test]
    fn a_damaged_header_is_an_error_not_a_huge_buffer() {
        // Counts as a half-written file could give: refused before anything
        // is sized from them (the first asked for 68 GB and aborted).
        let huge = header(0xFFFF_FFFF, 0xFFFF_FFFF, 1);
        assert!(Bundle::parse(huge, "b").is_err());
        let big_blocks = header(0xFFFF_FFFF, 1, 0xFFFF_FFFF);
        assert!(Bundle::parse(big_blocks, "b").is_err());
        let mut fine = header(4, 1, 4);
        fine.extend_from_slice(&0u32.to_le_bytes());
        assert!(Bundle::parse(fine, "b").is_ok(), "one empty block");
    }
}
