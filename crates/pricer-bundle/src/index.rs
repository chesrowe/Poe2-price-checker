//! `Bundles2/_.index.bin`: itself a bundle, whose content starts with the
//! bundle list and the file table (path hash -> bundle, offset, size).
//! The path tables after them aren't needed: files are found by hash.
//!
//! ```text
//! u32 bundle_count, { u32 name_len, name, u32 uncompressed_size }[]
//! u32 file_count,   { u64 path_hash, u32 bundle, u32 offset, u32 size }[]
//! ```

use std::collections::{HashMap, HashSet};

use crate::Error;
use crate::bundle::Bundle;

/// Where one file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileLoc {
    pub bundle: u32,
    pub offset: u32,
    pub size: u32,
}

pub struct Index {
    /// Bundle names, e.g. `Folders/art/2ditems/currency`, without `.bundle.bin`.
    pub bundles: Vec<String>,
    pub files: HashMap<u64, FileLoc>,
}

impl Index {
    /// Reads the bundle list and the file table; with `wanted`, keeps only
    /// the files whose path hash it holds (a few instead of ~5 million).
    pub fn parse(index: &Bundle, wanted: Option<&HashSet<u64>>) -> Result<Self, Error> {
        let mut r = index.reader();
        let bundle_count = r.u32()? as usize;
        let mut bundles = Vec::with_capacity(bundle_count);
        for _ in 0..bundle_count {
            let len = r.u32()? as usize;
            let name = String::from_utf8(r.take(len)?.to_vec())
                .map_err(|_| Error::Format("a bundle name isn't UTF-8".into()))?;
            let _uncompressed_size = r.u32()?;
            bundles.push(name);
        }
        let file_count = r.u32()? as usize;
        let mut files = HashMap::with_capacity(wanted.map_or(file_count, HashSet::len));
        for _ in 0..file_count {
            let hash = r.u64()?;
            let loc = FileLoc {
                bundle: r.u32()?,
                offset: r.u32()?,
                size: r.u32()?,
            };
            if loc.bundle as usize >= bundles.len() {
                return Err(Error::Format(
                    "a file names a bundle that isn't there".into(),
                ));
            }
            if wanted.is_none_or(|w| w.contains(&hash)) {
                files.insert(hash, loc);
            }
        }
        Ok(Self { bundles, files })
    }
}

/// GGG's path hash: MurmurHash64A of the lowercased path, seed `0x1337b33f`.
pub fn path_hash(path: &str) -> u64 {
    murmur64a(path.to_lowercase().as_bytes(), 0x1337_b33f)
}

/// MurmurHash64A (Austin Appleby's 64-bit MurmurHash2).
pub fn murmur64a(key: &[u8], seed: u64) -> u64 {
    const M: u64 = 0xc6a4_a793_5bd1_e995;
    const R: u32 = 47;
    let mut h = seed ^ (key.len() as u64).wrapping_mul(M);
    let (chunks, tail) = key.as_chunks::<8>();
    for chunk in chunks {
        let mut k = u64::from_le_bytes(*chunk);
        k = k.wrapping_mul(M);
        k ^= k >> R;
        k = k.wrapping_mul(M);
        h ^= k;
        h = h.wrapping_mul(M);
    }
    if !tail.is_empty() {
        for (i, b) in tail.iter().enumerate() {
            h ^= u64::from(*b) << (8 * i);
        }
        h = h.wrapping_mul(M);
    }
    h ^= h >> R;
    h = h.wrapping_mul(M);
    h ^= h >> R;
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_path_hashes_as_in_the_game_s_index() {
        // This hash found the Exalted Orb icon in the live index (December 2026).
        assert_eq!(
            path_hash("Art/2DItems/Currency/CurrencyAddModToRare.dds"),
            0x7864_0e60_ffb6_4764
        );
        assert_eq!(murmur64a(b"", 0), 0, "an empty key with seed 0");
    }

    #[test]
    fn paths_are_hashed_lowercased() {
        assert_eq!(
            path_hash("Art/2DItems/Currency/CurrencyRerollRare.dds"),
            path_hash("art/2ditems/currency/currencyrerollrare.dds")
        );
    }
}
