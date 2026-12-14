//! `Bundles2/_.index.bin`: itself a bundle, whose content starts with the
//! bundle list and the file table (path hash -> bundle, offset, size).
//! Files are found by hash; the path tables after them are read only to
//! list every path ([`all_paths`]).
//!
//! ```text
//! u32 bundle_count, { u32 name_len, name, u32 uncompressed_size }[]
//! u32 file_count,   { u64 path_hash, u32 bundle, u32 offset, u32 size }[]
//! u32 dir_count,    { u64 dir_hash, u32 offset, u32 size, u32 recursive_size }[]
//! a bundle of path data: each directory's `size` bytes at its `offset`
//! ```

use std::collections::{HashMap, HashSet};

use crate::Error;
use crate::bundle::Bundle;

/// The most entries reserved ahead from a count read in the index: the
/// lists still grow past it for a real count, while a damaged one runs out
/// of data and fails instead of asking for gigabytes up front.
const RESERVE_MOST: usize = 1 << 20;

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
        let mut bundles = Vec::with_capacity(bundle_count.min(RESERVE_MOST));
        for _ in 0..bundle_count {
            let len = r.u32()? as usize;
            let name = String::from_utf8(r.take(len)?.to_vec())
                .map_err(|_| Error::Format("a bundle name isn't UTF-8".into()))?;
            let _uncompressed_size = r.u32()?;
            bundles.push(name);
        }
        let file_count = r.u32()? as usize;
        let mut files =
            HashMap::with_capacity(wanted.map_or(file_count, HashSet::len).min(RESERVE_MOST));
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

/// Every file's path, as the index's path tables spell them (case kept).
/// Slow (the whole index is read and its path data decompressed): for
/// looking around the files, not for finding one.
pub fn all_paths(index: &Bundle) -> Result<Vec<String>, Error> {
    let mut r = index.reader();
    let bundle_count = r.u32()? as usize;
    for _ in 0..bundle_count {
        let len = r.u32()? as usize;
        r.take(len + 4)?;
    }
    let file_count = r.u32()? as usize;
    for _ in 0..file_count {
        r.take(20)?;
    }
    let dir_count = r.u32()? as usize;
    let mut dirs = Vec::with_capacity(dir_count.min(RESERVE_MOST));
    for _ in 0..dir_count {
        let _hash = r.u64()?;
        let offset = r.u32()? as usize;
        let size = r.u32()? as usize;
        let _recursive_size = r.u32()?;
        dirs.push((offset, size));
    }
    let data = Bundle::parse(r.rest()?, "the index's paths")?;
    let data = data.read(0, data.uncompressed_size())?;
    let mut paths = Vec::new();
    for (offset, size) in dirs {
        let dir = offset
            .checked_add(size)
            .and_then(|end| data.get(offset..end))
            .ok_or_else(|| Error::Format("a directory's paths run past their end".into()))?;
        paths.extend(dir_paths(dir)?);
    }
    Ok(paths)
}

/// One directory's paths. The data alternates two phases, each started by
/// a 0: in the first, strings are stems kept for later; in the second,
/// each string is a path. Either way a string is `u32 n` then text up to a
/// NUL, and `n > 0` prefixes it with stem `n - 1` when there is one.
fn dir_paths(data: &[u8]) -> Result<Vec<String>, Error> {
    let mut stems: Vec<String> = Vec::new();
    let mut paths = Vec::new();
    let mut stems_phase = false;
    let mut at = 0;
    while at + 4 <= data.len() {
        let n = u32::from_le_bytes(data[at..at + 4].try_into().expect("4 bytes")) as usize;
        at += 4;
        if n == 0 {
            stems_phase = !stems_phase;
            if stems_phase {
                stems.clear();
            }
            continue;
        }
        let end = data[at..]
            .iter()
            .position(|b| *b == 0)
            .ok_or_else(|| Error::Format("a path runs past its table".into()))?;
        let text = std::str::from_utf8(&data[at..at + end])
            .map_err(|_| Error::Format("a path isn't UTF-8".into()))?;
        at += end + 1;
        let path = match stems.get(n - 1) {
            Some(stem) => format!("{stem}{text}"),
            None => text.to_owned(),
        };
        if stems_phase {
            stems.push(path);
        } else {
            paths.push(path);
        }
    }
    Ok(paths)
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

    fn entry(out: &mut Vec<u8>, n: u32, text: &str) {
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(text.as_bytes());
        out.push(0);
    }

    #[test]
    fn a_directory_s_paths_are_built_from_its_stems() {
        let mut data = Vec::new();
        data.extend_from_slice(&0u32.to_le_bytes()); // stems
        entry(&mut data, 1, "Art/UI/");
        entry(&mut data, 1, "Fonts/"); // stem 0 + "Fonts/"
        data.extend_from_slice(&0u32.to_le_bytes()); // paths
        entry(&mut data, 2, "Fontin.ttf");
        entry(&mut data, 1, "Frame.dds");
        entry(&mut data, 9, "Lone.txt"); // no such stem: as it is
        assert_eq!(
            dir_paths(&data).unwrap(),
            ["Art/UI/Fonts/Fontin.ttf", "Art/UI/Frame.dds", "Lone.txt"]
        );
        assert!(dir_paths(&[1, 0, 0, 0, b'x']).is_err(), "no NUL");
    }

    #[test]
    fn paths_are_hashed_lowercased() {
        assert_eq!(
            path_hash("Art/2DItems/Currency/CurrencyRerollRare.dds"),
            path_hash("art/2ditems/currency/currencyrerollrare.dds")
        );
    }
}
