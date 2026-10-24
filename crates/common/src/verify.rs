//! Checking a downloaded model is the one pinned, by its size and sha256,
//! so a file changed upstream or cut short is never taken for it.

use anyhow::{Context, bail};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

/// Fail unless the file at `path` has at least `min_bytes` and hashes to
/// `sha256`, in lower-case hex.
pub fn verify(path: &Path, sha256: &str, min_bytes: u64) -> anyhow::Result<()> {
    let meta = std::fs::metadata(path).with_context(|| format!("{} is missing", path.display()))?;
    if meta.len() < min_bytes {
        bail!(
            "{} is {} bytes, expected at least {min_bytes}",
            path.display(),
            meta.len()
        );
    }
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual = format!("{:x}", hasher.finalize());
    if actual != sha256 {
        bail!("{} has sha256 {actual}, not {sha256}", path.display());
    }
    Ok(())
}

/// The sha256 of `bytes`, in lower-case hex: a pin's, for bytes already
/// in memory.
pub fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn sha256_hex_is_lower_case_hex() {
        assert_eq!(
            sha256_hex(b"hello"),
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
    }

    #[test]
    fn verify_rejects_short_and_mismatched_files() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("x.bin");
        std::fs::File::create(&file)
            .unwrap()
            .write_all(b"hello")
            .unwrap();
        // sha256("hello")
        let good = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        assert!(verify(&file, good, 5).is_ok());
        assert!(verify(&file, good, 6).is_err(), "too short");
        assert!(verify(&file, &"0".repeat(64), 5).is_err(), "hash mismatch");
        assert!(verify(&dir.path().join("missing"), good, 1).is_err());
    }
}
