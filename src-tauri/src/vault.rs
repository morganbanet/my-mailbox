//! The lock on the mailbox. With a password set, the copy of your mail on this computer is
//! encrypted: the letter index and every whole letter are sealed with XChaCha20-Poly1305 under a
//! random key, and that key is itself sealed under one derived from your password (Argon2id).
//! The password is never stored. `lock.json` sits in the mail folder, so a copy carried to
//! another computer (say on an external drive) opens there with the same password.

use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine as _;
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::XChaCha20Poly1305;
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

pub const LOCK_FILE: &str = "lock.json";
/// Every sealed file starts with this, so sealed and plain files can be told apart.
pub const MAGIC: &[u8; 4] = b"MMX1";

/// The key that seals the mail. Wiped from memory when dropped.
#[derive(Clone)]
pub struct Key(Zeroizing<[u8; 32]>);

impl Key {
    fn cipher(&self) -> XChaCha20Poly1305 {
        let arr: [u8; 32] = *self.0;
        XChaCha20Poly1305::new(&arr.into())
    }

    pub fn seal(&self, plain: &[u8]) -> Result<Vec<u8>> {
        let mut nonce = [0u8; 24];
        getrandom::fill(&mut nonce).map_err(|e| anyhow!("no randomness: {e}"))?;
        let sealed = self.cipher().encrypt(&nonce.into(), plain).map_err(|_| anyhow!("could not seal"))?;
        let mut out = Vec::with_capacity(4 + 24 + sealed.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&sealed);
        Ok(out)
    }

    pub fn open(&self, sealed: &[u8]) -> Result<Vec<u8>> {
        if !is_sealed(sealed) || sealed.len() < 28 {
            bail!("not a sealed file");
        }
        let nonce: [u8; 24] = sealed[4..28].try_into().unwrap();
        self.cipher()
            .decrypt(&nonce.into(), &sealed[28..])
            .map_err(|_| anyhow!("this file could not be unsealed (wrong key or damaged)"))
    }
}

impl Key {
    /// For remembering the key in Windows Credential Manager (when you don't want to be asked
    /// for the password each time the app starts).
    pub fn to_text(&self) -> String {
        B64.encode(*self.0)
    }

    pub fn from_text(text: &str) -> Option<Key> {
        let mut raw = B64.decode(text.trim()).ok()?;
        if raw.len() != 32 {
            raw.zeroize();
            return None;
        }
        let mut key = Zeroizing::new([0u8; 32]);
        key.copy_from_slice(&raw);
        raw.zeroize();
        Some(Key(key))
    }
}

pub fn is_sealed(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

#[derive(Serialize, Deserialize)]
struct LockFile {
    v: u32,
    salt: String,
    m_cost: u32,
    t_cost: u32,
    p_cost: u32,
    /// The mail key, sealed under the password key.
    wrapped: String,
}

const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

fn derive(password: &str, salt: &[u8], m: u32, t: u32, p: u32) -> Result<Key> {
    let params = Params::new(m, t, p, Some(32)).map_err(|e| anyhow!("{e}"))?;
    let mut out = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, &mut *out)
        .map_err(|e| anyhow!("{e}"))?;
    Ok(Key(out))
}

pub fn is_locked(dir: &Path) -> bool {
    dir.join(LOCK_FILE).exists()
}

fn write_lock(dir: &Path, password: &str, key: &Key) -> Result<()> {
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(|e| anyhow!("no randomness: {e}"))?;
    let (m, t, p) = (64 * 1024, 3, 1); // 64 MB, 3 passes: about half a second
    let kek = derive(password, &salt, m, t, p)?;
    let wrapped = kek.seal(&key.0[..])?;
    let file = LockFile { v: 1, salt: B64.encode(salt), m_cost: m, t_cost: t, p_cost: p, wrapped: B64.encode(wrapped) };
    std::fs::create_dir_all(dir)?;
    let path = dir.join(LOCK_FILE);
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&file)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

/// Makes a new mail key and seals it under `password`.
pub fn create(dir: &Path, password: &str) -> Result<Key> {
    let mut raw = Zeroizing::new([0u8; 32]);
    getrandom::fill(&mut *raw).map_err(|e| anyhow!("no randomness: {e}"))?;
    let key = Key(raw);
    write_lock(dir, password, &key)?;
    Ok(key)
}

/// Opens the lock with `password`. A wrong password is reported as such.
pub fn unlock(dir: &Path, password: &str) -> Result<Key> {
    let text = std::fs::read_to_string(dir.join(LOCK_FILE)).context("reading the lock")?;
    let file: LockFile = serde_json::from_str(&text).context("the lock file is damaged")?;
    let salt = B64.decode(&file.salt)?;
    let kek = derive(password, &salt, file.m_cost, file.t_cost, file.p_cost)?;
    let mut raw = kek.open(&B64.decode(&file.wrapped)?).map_err(|_| anyhow!("That isn’t the password."))?;
    if raw.len() != 32 {
        raw.zeroize();
        bail!("the lock file is damaged");
    }
    let mut key = Zeroizing::new([0u8; 32]);
    key.copy_from_slice(&raw);
    raw.zeroize();
    Ok(Key(key))
}

/// Seals the same mail key under a new password (nothing else has to change).
pub fn change_password(dir: &Path, old: &str, new: &str) -> Result<()> {
    let key = unlock(dir, old)?;
    write_lock(dir, new, &key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("my-mailbox-vault-test-{tag}-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        d
    }

    #[test]
    fn seal_unlock_and_change_password() {
        let dir = temp_dir("lock");
        let key = create(&dir, "correct horse").unwrap();
        assert!(is_locked(&dir));
        let sealed = key.seal(b"Dear Juniper").unwrap();
        assert!(is_sealed(&sealed));
        assert!(!sealed.windows(12).any(|w| w == b"Dear Juniper"), "plain text must not show");

        assert!(unlock(&dir, "wrong").is_err());
        let again = unlock(&dir, "correct horse").unwrap();
        assert_eq!(again.open(&sealed).unwrap(), b"Dear Juniper");

        change_password(&dir, "correct horse", "battery staple").unwrap();
        assert!(unlock(&dir, "correct horse").is_err());
        let third = unlock(&dir, "battery staple").unwrap();
        assert_eq!(third.open(&sealed).unwrap(), b"Dear Juniper", "same data key after a password change");

        let mut tampered = sealed.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 1;
        assert!(third.open(&tampered).is_err(), "tampering is caught");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sealed_store_round_trip() {
        let dir = temp_dir("store");
        let key = create(&dir, "pw123456").unwrap();
        {
            let store = crate::local::LocalStore::open(dir.clone(), Some(key.clone())).unwrap();
            store.write_body(7, b"Subject: hello\r\n\r\nsecret body").unwrap();
            store.persist().unwrap();
        }
        // Nothing readable on disk.
        for entry in walk(&dir) {
            let bytes = std::fs::read(&entry).unwrap();
            assert!(!bytes.windows(11).any(|w| w == b"secret body"), "{} holds plain text", entry.display());
        }
        let key = unlock(&dir, "pw123456").unwrap();
        let store = crate::local::LocalStore::open(dir.clone(), Some(key)).unwrap();
        assert_eq!(store.read_body(7).unwrap(), b"Subject: hello\r\n\r\nsecret body");
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
        let mut out = vec![];
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() { out.extend(walk(&p)) } else { out.push(p) }
        }
        out
    }
}
