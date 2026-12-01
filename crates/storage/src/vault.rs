//! Credentials: ciphertext only. Encryption is delegated to an app-supplied
//! [`Vault`] (Android Keystore, OS keyring); the key never touches this DB.

use rusqlite::{params, OptionalExtension};
use zeroize::Zeroizing;

use crate::error::{Error, Result};
use crate::store::{ensure_student, Store};
use crate::views::StudentId;

/// Error type a [`Vault`] returns. It must not contain the secret.
pub type VaultError = Box<dyn std::error::Error + Send + Sync>;

/// Output of [`Vault::encrypt`].
#[derive(Clone, PartialEq, Eq)]
pub struct Sealed {
    pub ciphertext: Vec<u8>,
    pub nonce: Vec<u8>,
    /// Which keystore key sealed it (lets the app rotate keys).
    pub key_alias: String,
}

impl std::fmt::Debug for Sealed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sealed")
            .field(
                "ciphertext",
                &format_args!("<{} bytes>", self.ciphertext.len()),
            )
            .field("nonce", &format_args!("<{} bytes>", self.nonce.len()))
            .field("key_alias", &self.key_alias)
            .finish()
    }
}

/// Authenticated encryption supplied by the app.
pub trait Vault: Send + Sync {
    fn encrypt(&self, plaintext: &[u8]) -> std::result::Result<Sealed, VaultError>;
    fn decrypt(&self, sealed: &Sealed) -> std::result::Result<Vec<u8>, VaultError>;
}

/// Which secret a credential row holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CredentialKind {
    /// Student portal (SWI) password.
    StudentPassword,
    /// Parent-portal fallback: date of birth as `DDMMYYYY`.
    ParentDob,
    /// Serialized student-portal session (cookies), so a restart need not log in again.
    StudentSession,
    /// Serialized parent-portal session.
    ParentSession,
}

impl CredentialKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            CredentialKind::StudentPassword => "student_password",
            CredentialKind::ParentDob => "parent_dob",
            CredentialKind::StudentSession => "student_session",
            CredentialKind::ParentSession => "parent_session",
        }
    }
}

impl Store {
    /// Encrypt `secret` with `vault` and store the ciphertext (replacing any
    /// previous one of the same kind). The plaintext is never written or logged.
    pub fn store_credential(
        &self,
        student: StudentId,
        kind: CredentialKind,
        secret: &[u8],
        vault: &dyn Vault,
    ) -> Result<()> {
        let sealed = vault
            .encrypt(secret)
            .map_err(|e| Error::Vault(e.to_string()))?;
        let conn = self.conn();
        ensure_student(&conn, student)?;
        conn.execute(
            "INSERT INTO credentials (student_id, kind, ciphertext, nonce, key_alias) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (student_id, kind) DO UPDATE SET
                 ciphertext = excluded.ciphertext, nonce = excluded.nonce,
                 key_alias = excluded.key_alias, created_at = unixepoch()",
            params![student.0, kind.as_str(), sealed.ciphertext, sealed.nonce, sealed.key_alias],
        )?;
        Ok(())
    }

    /// Load and decrypt a credential. The plaintext buffer is zeroed on drop.
    pub fn load_credential(
        &self,
        student: StudentId,
        kind: CredentialKind,
        vault: &dyn Vault,
    ) -> Result<Option<Zeroizing<Vec<u8>>>> {
        let sealed = self
            .conn()
            .query_row(
                "SELECT ciphertext, nonce, key_alias FROM credentials WHERE student_id = ?1 AND kind = ?2",
                params![student.0, kind.as_str()],
                |r| {
                    Ok(Sealed {
                        ciphertext: r.get(0)?,
                        nonce: r.get(1)?,
                        key_alias: r.get(2)?,
                    })
                },
            )
            .optional()?;
        let Some(sealed) = sealed else {
            return Ok(None);
        };
        let plain = vault
            .decrypt(&sealed)
            .map_err(|e| Error::Vault(e.to_string()))?;
        Ok(Some(Zeroizing::new(plain)))
    }

    /// Remove one stored credential (e.g. after "password changed").
    pub fn delete_credential(&self, student: StudentId, kind: CredentialKind) -> Result<bool> {
        Ok(self.conn().execute(
            "DELETE FROM credentials WHERE student_id = ?1 AND kind = ?2",
            params![student.0, kind.as_str()],
        )? > 0)
    }
}
