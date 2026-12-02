//! Data key wrapped by a non-exportable `AndroidKeyStore` AES-256-GCM key.
//!
//! The keystore key never leaves the secure hardware/TEE; we only ask it to
//! encrypt/decrypt the 32-byte data key. The wrapped key is stored as
//! `iv(12) || ciphertext+tag` in `<data_dir>/<alias>.key`.
//!
//! The only `unsafe` is turning the `JavaVM` pointer from `ndk-context` into
//! a `jni::JavaVM`. Untested on a device: it has only been written against
//! the documented Java APIs.

use std::fs;
use std::path::{Path, PathBuf};

use jni::objects::{JByteArray, JObject, JValue};
use jni::{JNIEnv, JavaVM};
use zeroize::Zeroizing;

use crate::{Error, KeyStore, Result};

const PROVIDER: &str = "AndroidKeyStore";
const IV_LEN: usize = 12;
/// `KeyProperties.PURPOSE_ENCRYPT | PURPOSE_DECRYPT`.
const PURPOSES: i32 = 1 | 2;
const ENCRYPT_MODE: i32 = 1;
const DECRYPT_MODE: i32 = 2;

pub struct KeystoreStore {
    alias: String,
    path: PathBuf,
}

impl KeystoreStore {
    pub fn new(alias: &str, data_dir: &Path) -> Self {
        let file: String = alias
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        Self {
            alias: alias.to_owned(),
            path: data_dir.join(format!("{file}.key")),
        }
    }

    /// Run `f` on a JNI env attached to the current thread. Any pending Java
    /// exception is cleared on failure so the thread stays usable.
    fn with_env<T>(f: impl FnOnce(&mut JNIEnv<'_>) -> jni::errors::Result<T>) -> Result<T> {
        let ctx = ndk_context::android_context();
        // SAFETY: `ndk-context` is initialised by the Android glue (Dioxus/tao)
        // with the process-wide `JavaVM*`, which is valid for the whole process
        // lifetime; we only use it to attach the current thread.
        let vm = unsafe { JavaVM::from_raw(ctx.vm().cast()) }.map_err(ks_err)?;
        let mut env = vm.attach_current_thread().map_err(ks_err)?;
        let out = f(&mut env);
        if out.is_err() {
            let _ = env.exception_clear();
        }
        out.map_err(ks_err)
    }
}

fn ks_err(e: jni::errors::Error) -> Error {
    // The JNI error text never contains key material.
    Error::KeyStore(format!("android keystore: {e}"))
}

/// `KeyStore.getInstance("AndroidKeyStore")`, loaded.
fn keystore<'l>(env: &mut JNIEnv<'l>) -> jni::errors::Result<JObject<'l>> {
    let name = env.new_string(PROVIDER)?;
    let ks = env
        .call_static_method(
            "java/security/KeyStore",
            "getInstance",
            "(Ljava/lang/String;)Ljava/security/KeyStore;",
            &[JValue::Object(&name)],
        )?
        .l()?;
    env.call_method(
        &ks,
        "load",
        "(Ljava/security/KeyStore$LoadStoreParameter;)V",
        &[JValue::Object(&JObject::null())],
    )?;
    Ok(ks)
}

/// Create the AES-256-GCM keystore key if missing, and return it.
fn keystore_key<'l>(env: &mut JNIEnv<'l>, alias: &str) -> jni::errors::Result<JObject<'l>> {
    let ks = keystore(env)?;
    let jalias = env.new_string(alias)?;
    let exists = env
        .call_method(
            &ks,
            "containsAlias",
            "(Ljava/lang/String;)Z",
            &[JValue::Object(&jalias)],
        )?
        .z()?;
    if !exists {
        let builder_cls = "android/security/keystore/KeyGenParameterSpec$Builder";
        let builder = env.new_object(
            builder_cls,
            "(Ljava/lang/String;I)V",
            &[JValue::Object(&jalias), JValue::Int(PURPOSES)],
        )?;
        let string_cls = env.find_class("java/lang/String")?;
        let gcm = env.new_string("GCM")?;
        let modes = env.new_object_array(1, &string_cls, &gcm)?;
        let builder = env
            .call_method(
                &builder,
                "setBlockModes",
                "([Ljava/lang/String;)Landroid/security/keystore/KeyGenParameterSpec$Builder;",
                &[JValue::Object(&modes)],
            )?
            .l()?;
        let none = env.new_string("NoPadding")?;
        let pads = env.new_object_array(1, &string_cls, &none)?;
        let builder = env
            .call_method(
                &builder,
                "setEncryptionPaddings",
                "([Ljava/lang/String;)Landroid/security/keystore/KeyGenParameterSpec$Builder;",
                &[JValue::Object(&pads)],
            )?
            .l()?;
        let builder = env
            .call_method(
                &builder,
                "setKeySize",
                "(I)Landroid/security/keystore/KeyGenParameterSpec$Builder;",
                &[JValue::Int(256)],
            )?
            .l()?;
        let spec = env
            .call_method(
                &builder,
                "build",
                "()Landroid/security/keystore/KeyGenParameterSpec;",
                &[],
            )?
            .l()?;
        let aes = env.new_string("AES")?;
        let provider = env.new_string(PROVIDER)?;
        let kg = env
            .call_static_method(
                "javax/crypto/KeyGenerator",
                "getInstance",
                "(Ljava/lang/String;Ljava/lang/String;)Ljavax/crypto/KeyGenerator;",
                &[JValue::Object(&aes), JValue::Object(&provider)],
            )?
            .l()?;
        env.call_method(
            &kg,
            "init",
            "(Ljava/security/spec/AlgorithmParameterSpec;)V",
            &[JValue::Object(&spec)],
        )?;
        env.call_method(&kg, "generateKey", "()Ljavax/crypto/SecretKey;", &[])?;
    }
    env.call_method(
        &ks,
        "getKey",
        "(Ljava/lang/String;[C)Ljava/security/Key;",
        &[JValue::Object(&jalias), JValue::Object(&JObject::null())],
    )?
    .l()
}

fn new_cipher<'l>(env: &mut JNIEnv<'l>) -> jni::errors::Result<JObject<'l>> {
    let t = env.new_string("AES/GCM/NoPadding")?;
    env.call_static_method(
        "javax/crypto/Cipher",
        "getInstance",
        "(Ljava/lang/String;)Ljavax/crypto/Cipher;",
        &[JValue::Object(&t)],
    )?
    .l()
}

/// Keystore-encrypt `data`; returns `iv || ciphertext`.
fn wrap(alias: &str, data: &[u8]) -> Result<Vec<u8>> {
    KeystoreStore::with_env(|env| {
        let key = keystore_key(env, alias)?;
        let cipher = new_cipher(env)?;
        env.call_method(
            &cipher,
            "init",
            "(ILjava/security/Key;)V",
            &[JValue::Int(ENCRYPT_MODE), JValue::Object(&key)],
        )?;
        let input = env.byte_array_from_slice(data)?;
        let ct = JByteArray::from(
            env.call_method(&cipher, "doFinal", "([B)[B", &[JValue::Object(&input)])?
                .l()?,
        );
        let iv = JByteArray::from(env.call_method(&cipher, "getIV", "()[B", &[])?.l()?);
        let mut out = env.convert_byte_array(&iv)?;
        out.extend(env.convert_byte_array(&ct)?);
        Ok(out)
    })
}

/// Inverse of [`wrap`].
fn unwrap_key(alias: &str, blob: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    if blob.len() <= IV_LEN {
        return Err(Error::CorruptKey);
    }
    let (iv, ct) = blob.split_at(IV_LEN);
    KeystoreStore::with_env(|env| {
        let key = keystore_key(env, alias)?;
        let cipher = new_cipher(env)?;
        let iv = env.byte_array_from_slice(iv)?;
        let spec = env.new_object(
            "javax/crypto/spec/GCMParameterSpec",
            "(I[B)V",
            &[JValue::Int(128), JValue::Object(&iv)],
        )?;
        env.call_method(
            &cipher,
            "init",
            "(ILjava/security/Key;Ljava/security/spec/AlgorithmParameterSpec;)V",
            &[
                JValue::Int(DECRYPT_MODE),
                JValue::Object(&key),
                JValue::Object(&spec),
            ],
        )?;
        let input = env.byte_array_from_slice(ct)?;
        let pt = JByteArray::from(
            env.call_method(&cipher, "doFinal", "([B)[B", &[JValue::Object(&input)])?
                .l()?,
        );
        Ok(Zeroizing::new(env.convert_byte_array(&pt)?))
    })
}

impl KeyStore for KeystoreStore {
    fn load(&self) -> Result<Option<Zeroizing<Vec<u8>>>> {
        match fs::read(&self.path) {
            Ok(blob) => unwrap_key(&self.alias, &blob).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(Error::KeyStore(e.to_string())),
        }
    }

    fn store(&self, key: &[u8]) -> Result<()> {
        let blob = wrap(&self.alias, key)?;
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir).map_err(|e| Error::KeyStore(e.to_string()))?;
        }
        // Write-then-rename so a crash never leaves a half-written key file.
        let tmp = self.path.with_extension("tmp");
        fs::write(&tmp, blob)
            .and_then(|()| fs::rename(&tmp, &self.path))
            .map_err(|e| Error::KeyStore(e.to_string()))
    }

    fn delete(&self) -> Result<()> {
        match fs::remove_file(&self.path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(Error::KeyStore(e.to_string())),
        }
        // Also drop the keystore key so a stale wrapper can't linger.
        KeystoreStore::with_env(|env| {
            let ks = keystore(env)?;
            let jalias = env.new_string(&self.alias)?;
            env.call_method(
                &ks,
                "deleteEntry",
                "(Ljava/lang/String;)V",
                &[JValue::Object(&jalias)],
            )?;
            Ok(())
        })
    }
}
