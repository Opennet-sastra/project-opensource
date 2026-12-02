# sastrakit-vault

`OsVault`: an implementation of `sastrakit_storage::Vault` that encrypts with AES-256-GCM and keeps the data key in OS secure storage (keyring on desktop, `AndroidKeyStore` on Android). See the crate docs for the threat model.

```rust,ignore
let vault = OsVault::open(VaultConfig {
    service: "opennet".into(),
    account: "default".into(),
    data_dir: app_files_dir, // Android: app-private dir for the wrapped key
})?;
let kit = Sastrakit::open(config, std::sync::Arc::new(vault)).await?;
// on logout / wipe: vault.forget()?;
```
