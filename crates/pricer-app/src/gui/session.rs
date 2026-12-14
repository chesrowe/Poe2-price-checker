//! The user's POESESSID for live search alerts, kept encrypted with
//! Windows' DPAPI (`CryptProtectData`, tied to the Windows account) in its
//! own file, never in the config, never logged. The user decided on
//! 2026-12-12 to allow it (CLAUDE.md rule 7).

use std::path::{Path, PathBuf};

use pricer_net::live::Session;
use windows::Win32::Foundation::{HLOCAL, LocalFree};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};

/// Where the encrypted session lives: beside the cache folder.
pub fn file(cache_dir: &Path) -> PathBuf {
    cache_dir.parent().unwrap_or(cache_dir).join("session.dat")
}

/// Encrypts and saves the session.
pub fn save(path: &Path, session: &Session) -> anyhow::Result<()> {
    let sealed = protect(session.expose().as_bytes())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, sealed)?;
    Ok(())
}

/// The saved session, if there is one this Windows account can open. One
/// that can't be (saved on another PC or Windows account: DPAPI ties it to
/// the account) is logged, and counts as none.
pub fn load(path: &Path) -> Option<Session> {
    let session = open(path);
    if session.is_none() && path.is_file() {
        tracing::warn!(
            file = %path.display(),
            "the saved POESESSID can't be opened on this Windows account; paste it again"
        );
    }
    session
}

/// Whether a session file is there that this Windows account can't open.
pub fn unreadable(path: &Path) -> bool {
    path.is_file() && open(path).is_none()
}

fn open(path: &Path) -> Option<Session> {
    let sealed = std::fs::read(path).ok()?;
    let plain = unprotect(&sealed).ok()?;
    Session::new(std::str::from_utf8(&plain).ok()?)
}

/// Deletes the saved session.
pub fn forget(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

fn protect(plain: &[u8]) -> anyhow::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(plain.len())?,
        pbData: plain.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: `input` points at `plain`, alive for the call; DPAPI only
    // reads it. `output` is filled by the call and freed below.
    unsafe {
        CryptProtectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )?;
    }
    Ok(take(output))
}

fn unprotect(sealed: &[u8]) -> anyhow::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(sealed.len())?,
        pbData: sealed.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: as in `protect`.
    unsafe {
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )?;
    }
    Ok(take(output))
}

/// Copies DPAPI's output out and frees it.
fn take(blob: CRYPT_INTEGER_BLOB) -> Vec<u8> {
    if blob.pbData.is_null() {
        return Vec::new();
    }
    // SAFETY: DPAPI gave `cbData` bytes at `pbData`, allocated with
    // LocalAlloc; they are copied, then freed once.
    unsafe {
        let bytes = std::slice::from_raw_parts(blob.pbData, blob.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(blob.pbData.cast())));
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_round_trips_encrypted() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.dat");
        let session = Session::new("0123456789abcdef").unwrap();
        save(&path, &session).unwrap();
        let raw = std::fs::read(&path).unwrap();
        assert!(
            !raw.windows(16).any(|w| w == b"0123456789abcdef"),
            "the file mustn't hold the session in the clear"
        );
        assert_eq!(load(&path), Some(session));
        forget(&path).unwrap();
        assert_eq!(load(&path), None);
        assert!(!unreadable(&path), "no file: nothing to say");
        forget(&path).unwrap();
    }

    #[test]
    fn a_damaged_file_is_no_session_and_saving_makes_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.dat");
        std::fs::write(&path, b"not a DPAPI blob").unwrap();
        assert_eq!(load(&path), None, "unreadable: as if none were saved");
        assert!(unreadable(&path), "but said to be there");

        let deeper = dir.path().join("new").join("session.dat");
        let session = Session::new("abc123").unwrap();
        save(&deeper, &session).unwrap();
        assert_eq!(load(&deeper), Some(session));
    }

    #[test]
    fn the_session_file_sits_beside_the_cache_folder() {
        let cache = Path::new("C:/Users/u/AppData/Local/poe2-pricer/cache");
        assert_eq!(
            file(cache),
            Path::new("C:/Users/u/AppData/Local/poe2-pricer/session.dat"),
            "kept apart from the cached answers"
        );
    }
}
