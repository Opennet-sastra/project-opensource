//! OS-backed credential vault for sastrakit.
//!
//! [`OsVault`] implements [`sastrakit_storage::Vault`] with envelope
//! encryption: a random 32-byte data key seals every secret with AES-256-GCM
//! (fresh random 12-byte nonce per call, the key alias bound in as associated
//! data). The data key itself lives in OS secure storage, never in the SQLite
//! file:
//!
//! * Linux / Windows / macOS: the `keyring` crate (Secret Service, with a
//!   kernel keyutils fallback on headless boxes; Credential Manager; Keychain).
//! * Android: wrapped by a non-exportable `AndroidKeyStore` AES key; the
//!   wrapped blob is a file in a host-supplied directory.
//!
//! # Threat model
//!
//! Protects secrets at rest: a copied or backed-up database, or another app
//! reading the file, yields only ciphertext. It does not defend against
//! malware running as the same user on desktop (it can ask the keyring too),
//! or a rooted device whose keystore is unlocked. If the key is lost
//! ([`OsVault::forget`], wiped keyring, new device), old ciphertext is
//! unrecoverable and `decrypt` returns an error (never panics): the host
//! should then ask the user to log in again. Secret bytes are never logged
//! and the cached key is zeroized on drop.

#[cfg(target_os = "android")]
#[allow(unsafe_code)]
mod android;
#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
mod desktop;

use std::path::PathBuf;
use std::sync::Mutex;

use aes_gcm::aead::{Aead, KeyInit, OsRng, Payload};
use aes_gcm::{AeadCore, Aes256Gcm, Key, Nonce};
use zeroize::Zeroizing;

pub use sastrakit_storage::{Sealed, Vault, VaultError};

const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;

/// Where and under which name the data key is kept.
#[derive(Debug, Clone)]
pub struct VaultConfig {
    /// Keyring service name, e.g. `"opennet"`. Also part of the key alias.
    pub service: String,
    /// Keyring user / account, e.g. `"default"`.
    pub account: String,
    /// Directory the host owns. Used on Android for the wrapped key file
    /// (app-private files dir); ignored on desktop.
    pub data_dir: PathBuf,
}

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("key store: {0}")]
    KeyStore(String),
    #[error("stored data key is corrupt")]
    CorruptKey,
    #[error("vault key was forgotten; reopen the vault")]
    Forgotten,
    #[error("sealed by a different key ({0})")]
    AliasMismatch(String),
    #[error("malformed sealed data")]
    Malformed,
    #[error("decryption failed (wrong key or tampered data)")]
    Decrypt,
    #[error("encryption failed")]
    Encrypt,
    #[error("no OS key store on this platform")]
    #[allow(dead_code)]
    Unsupported,
}

type Result<T> = std::result::Result<T, Error>;

/// Persistence for the 32-byte data key. Private so tests can use memory.
trait KeyStore: Send + Sync {
    fn load(&self) -> Result<Option<Zeroizing<Vec<u8>>>>;
    fn store(&self, key: &[u8]) -> Result<()>;
    fn delete(&self) -> Result<()>;
}

/// AES-256-GCM envelope over an abstract [`KeyStore`].
struct Envelope {
    alias: String,
    store: Box<dyn KeyStore>,
    key: Mutex<Option<Zeroizing<Vec<u8>>>>,
}

impl Envelope {
    fn open(alias: String, store: Box<dyn KeyStore>) -> Result<Self> {
        let key = match store.load()? {
            Some(k) if k.len() == KEY_LEN => k,
            Some(_) => return Err(Error::CorruptKey),
            None => {
                let k = Zeroizing::new(Aes256Gcm::generate_key(OsRng).to_vec());
                store.store(&k)?;
                k
            }
        };
        Ok(Self {
            alias,
            store,
            key: Mutex::new(Some(key)),
        })
    }

    fn with_cipher<T>(&self, f: impl FnOnce(&Aes256Gcm) -> Result<T>) -> Result<T> {
        let guard = self
            .key
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = guard.as_ref().ok_or(Error::Forgotten)?;
        f(&Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key)))
    }

    fn encrypt(&self, plaintext: &[u8]) -> Result<Sealed> {
        self.with_cipher(|c| {
            let nonce = Aes256Gcm::generate_nonce(OsRng);
            let ciphertext = c
                .encrypt(
                    &nonce,
                    Payload {
                        msg: plaintext,
                        aad: self.alias.as_bytes(),
                    },
                )
                .map_err(|_| Error::Encrypt)?;
            Ok(Sealed {
                ciphertext,
                nonce: nonce.to_vec(),
                key_alias: self.alias.clone(),
            })
        })
    }

    fn decrypt(&self, sealed: &Sealed) -> Result<Vec<u8>> {
        if sealed.key_alias != self.alias {
            return Err(Error::AliasMismatch(sealed.key_alias.clone()));
        }
        if sealed.nonce.len() != NONCE_LEN {
            return Err(Error::Malformed);
        }
        self.with_cipher(|c| {
            c.decrypt(
                Nonce::from_slice(&sealed.nonce),
                Payload {
                    msg: &sealed.ciphertext,
                    aad: self.alias.as_bytes(),
                },
            )
            .map_err(|_| Error::Decrypt)
        })
    }

    fn forget(&self) -> Result<()> {
        *self
            .key
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        self.store.delete()
    }
}

/// The production vault: AES-256-GCM with the data key in OS secure storage.
pub struct OsVault(Envelope);

impl std::fmt::Debug for OsVault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OsVault")
            .field("key_alias", &self.0.alias)
            .finish()
    }
}

impl OsVault {
    /// Open the vault, creating the data key on first use.
    #[allow(clippy::needless_pass_by_value)] // by-value keeps the host call site simple
    pub fn open(config: VaultConfig) -> std::result::Result<Self, VaultError> {
        let alias = format!("sastrakit-v1:{}:{}", config.service, config.account);
        let store = platform_store(&config, &alias)?;
        Ok(Self(Envelope::open(alias, store)?))
    }

    /// Alias stamped on every [`Sealed`] this vault produces.
    pub fn key_alias(&self) -> &str {
        &self.0.alias
    }

    /// Delete the data key (logout / wipe). Everything sealed so far becomes
    /// unreadable, and this instance refuses further use; call
    /// [`OsVault::open`] again for a fresh key.
    pub fn forget(&self) -> std::result::Result<(), VaultError> {
        Ok(self.0.forget()?)
    }
}

impl Vault for OsVault {
    fn encrypt(&self, plaintext: &[u8]) -> std::result::Result<Sealed, VaultError> {
        Ok(self.0.encrypt(plaintext)?)
    }

    fn decrypt(&self, sealed: &Sealed) -> std::result::Result<Vec<u8>, VaultError> {
        Ok(self.0.decrypt(sealed)?)
    }
}

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
fn platform_store(config: &VaultConfig, _alias: &str) -> Result<Box<dyn KeyStore>> {
    Ok(Box::new(desktop::KeyringStore::new(
        &config.service,
        &config.account,
    )?))
}

#[cfg(target_os = "android")]
fn platform_store(config: &VaultConfig, alias: &str) -> Result<Box<dyn KeyStore>> {
    Ok(Box::new(android::KeystoreStore::new(
        alias,
        &config.data_dir,
    )))
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "windows",
    target_os = "macos",
    target_os = "android"
)))]
fn platform_store(_config: &VaultConfig, _alias: &str) -> Result<Box<dyn KeyStore>> {
    Err(Error::Unsupported)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[derive(Clone, Default)]
    struct MemStore(Arc<Mutex<Option<Vec<u8>>>>);

    impl KeyStore for MemStore {
        fn load(&self) -> Result<Option<Zeroizing<Vec<u8>>>> {
            Ok(self.0.lock().unwrap().clone().map(Zeroizing::new))
        }
        fn store(&self, key: &[u8]) -> Result<()> {
            *self.0.lock().unwrap() = Some(key.to_vec());
            Ok(())
        }
        fn delete(&self) -> Result<()> {
            *self.0.lock().unwrap() = None;
            Ok(())
        }
    }

    fn vault(store: &MemStore) -> Envelope {
        Envelope::open("sastrakit-v1:t:default".into(), Box::new(store.clone())).unwrap()
    }

    #[test]
    fn round_trip_and_key_persistence() {
        let store = MemStore::default();
        let sealed = vault(&store).encrypt(b"hunter2").unwrap();
        assert_ne!(sealed.ciphertext, b"hunter2");
        assert_eq!(sealed.nonce.len(), NONCE_LEN);
        // A second open loads the same key from the store.
        assert_eq!(vault(&store).decrypt(&sealed).unwrap(), b"hunter2");
    }

    #[test]
    fn nonces_are_unique() {
        let v = vault(&MemStore::default());
        let (a, b) = (v.encrypt(b"x").unwrap(), v.encrypt(b"x").unwrap());
        assert_ne!(a.nonce, b.nonce);
        assert_ne!(a.ciphertext, b.ciphertext);
    }

    #[test]
    fn tampered_ciphertext_fails() {
        let v = vault(&MemStore::default());
        let mut s = v.encrypt(b"secret").unwrap();
        s.ciphertext[0] ^= 1;
        assert!(matches!(v.decrypt(&s), Err(Error::Decrypt)));
    }

    #[test]
    fn wrong_nonce_fails() {
        let v = vault(&MemStore::default());
        let mut s = v.encrypt(b"secret").unwrap();
        s.nonce[0] ^= 1;
        assert!(matches!(v.decrypt(&s), Err(Error::Decrypt)));
        s.nonce.pop();
        assert!(matches!(v.decrypt(&s), Err(Error::Malformed)));
    }

    #[test]
    fn wrong_key_or_alias_fails() {
        let sealed = vault(&MemStore::default()).encrypt(b"secret").unwrap();
        assert!(matches!(
            vault(&MemStore::default()).decrypt(&sealed),
            Err(Error::Decrypt)
        ));
        let mut other = sealed;
        other.key_alias = "sastrakit-v1:other".into();
        assert!(matches!(
            vault(&MemStore::default()).decrypt(&other),
            Err(Error::AliasMismatch(_))
        ));
    }

    #[test]
    fn forget_deletes_key_and_blocks_use() {
        let store = MemStore::default();
        let v = vault(&store);
        let sealed = v.encrypt(b"secret").unwrap();
        v.forget().unwrap();
        assert!(store.load().unwrap().is_none());
        assert!(matches!(v.decrypt(&sealed), Err(Error::Forgotten)));
        assert!(matches!(v.encrypt(b"x"), Err(Error::Forgotten)));
        // A reopened vault gets a fresh key and cannot read old data.
        assert!(matches!(
            vault(&store).decrypt(&sealed),
            Err(Error::Decrypt)
        ));
    }

    #[test]
    fn corrupt_stored_key_is_an_error() {
        let store = MemStore::default();
        store.store(&[1, 2, 3]).unwrap();
        assert!(matches!(
            Envelope::open("a".into(), Box::new(store)),
            Err(Error::CorruptKey)
        ));
    }

    /// Needs a real keyring (Secret Service / keyutils / Keychain / Credential
    /// Manager): `cargo test -p sastrakit-vault -- --ignored`.
    #[test]
    #[ignore = "touches the real OS keyring"]
    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    fn real_keyring_round_trip() {
        let cfg = VaultConfig {
            service: "sastrakit-vault-test".into(),
            account: format!("test-{}", std::process::id()),
            data_dir: std::env::temp_dir(),
        };
        let v = OsVault::open(cfg.clone()).unwrap();
        let sealed = v.encrypt(b"hello").unwrap();
        drop(v);
        let v = OsVault::open(cfg).unwrap();
        assert_eq!(v.decrypt(&sealed).unwrap(), b"hello");
        v.forget().unwrap();
    }
}
