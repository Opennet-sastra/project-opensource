//! Data key in the OS keyring (Secret Service / keyutils, Credential Manager, Keychain).

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use zeroize::Zeroizing;

use crate::{Error, KeyStore, Result};

pub struct KeyringStore(keyring::Entry);

impl KeyringStore {
    pub fn new(service: &str, account: &str) -> Result<Self> {
        let entry =
            keyring::Entry::new(service, account).map_err(|e| Error::KeyStore(e.to_string()))?;
        #[cfg(target_os = "linux")]
        let entry = Self::linux_fallback(entry, service, account);
        Ok(Self(entry))
    }

    /// The default Linux store needs a Secret Service daemon. On headless or
    /// WSL boxes it is absent, so probe it and fall back to the kernel
    /// keyutils (user keyring: survives the app, not a reboot; after a
    /// reboot the key is regenerated and the user simply logs in again).
    #[cfg(target_os = "linux")]
    fn linux_fallback(entry: keyring::Entry, service: &str, account: &str) -> keyring::Entry {
        match entry.get_password() {
            Ok(_) | Err(keyring::Error::NoEntry) => entry,
            Err(_) => keyring::keyutils::KeyutilsCredential::new_with_target(
                Some("user"),
                service,
                account,
            )
            .map(|c| keyring::Entry::new_with_credential(Box::new(c)))
            .unwrap_or(entry),
        }
    }
}

impl KeyStore for KeyringStore {
    fn load(&self) -> Result<Option<Zeroizing<Vec<u8>>>> {
        match self.0.get_password() {
            Ok(b64) => {
                let b64 = Zeroizing::new(b64);
                STANDARD
                    .decode(b64.as_bytes())
                    .map(|k| Some(Zeroizing::new(k)))
                    .map_err(|_| Error::CorruptKey)
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(Error::KeyStore(e.to_string())),
        }
    }

    fn store(&self, key: &[u8]) -> Result<()> {
        let b64 = Zeroizing::new(STANDARD.encode(key));
        self.0
            .set_password(&b64)
            .map_err(|e| Error::KeyStore(e.to_string()))
    }

    fn delete(&self) -> Result<()> {
        match self.0.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(Error::KeyStore(e.to_string())),
        }
    }
}
