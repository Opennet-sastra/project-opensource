# 01 · Public-site TLS

**Owner:** _assigned_ · **Area:** `crates/scraper/src/public/mod.rs`, root `Cargo.toml`

## Problem

Every public-site request (updates, curriculum, faculty, calendar) fails with:

```
hyper_util::client::legacy::Error(Connect, … "tls handshake eof")
```

The workspace uses `reqwest` with `rustls-tls-webpki-roots`. rustls supports
TLS 1.2 only with ECDHE key exchange and AEAD ciphers. `www.sastra.edu`
accepts only legacy suites:

| Cipher (TLS 1.2) | www.sastra.edu |
|---|---|
| ECDHE-RSA-AES128/256-GCM, CHACHA20 | ✗ rejected |
| AES128/256-GCM-SHA256/384 (RSA key exchange) | ✓ |
| ECDHE-RSA-AES256-SHA384 (CBC) | ✓ |

The portal (`webstream.sastra.edu`) works with rustls, so login is not affected.
The certificates on all `*.sastra.edu` hosts are valid, and certificate
verification must stay on.

Reproduce:

```bash
openssl s_client -4 -tls1_2 -cipher ECDHE-RSA-AES128-GCM-SHA256 \
  -connect www.sastra.edu:443 -servername www.sastra.edu   # fails
openssl s_client -4 -tls1_2 -cipher AES128-GCM-SHA256 \
  -connect www.sastra.edu:443 -servername www.sastra.edu   # works
```

## Proposed fix

1. Enable both TLS backends in reqwest: keep `rustls-tls-webpki-roots` and add
   `native-tls-vendored`. "Vendored" builds OpenSSL from source on
   Linux/Android, so users need no system OpenSSL. Windows and macOS/iOS use the
   OS TLS stack.
2. Call `.use_native_tls()` in `public_client()` only. Keep the portal clients
   in `portal/student.rs` on rustls by calling `.use_rustls_tls()` explicitly,
   because they carry credentials.
3. Do **not** add `danger_accept_invalid_certs`.

## Done when

- [x] `SastraPublicSource::fetch_public_data()` returns real data on Linux (verified live
      2026-12-01; Windows not tested — SChannel supports the offered suites)
- [ ] The portal clients still use rustls; leave a comment explaining the split
      (the public client documents the split; **`swi-portal`'s `ReqwestClient` must
      call `.use_rustls_tls()`**: with `native-tls` compiled into the same build,
      reqwest's default backend becomes native-tls)
- [ ] Builds for `aarch64-linux-android` (see task 07) — not checked: target/NDK
      not installed on the dev machine. On Android OpenSSL finds no system CA
      directory, so the client also trusts the bundled DigiCert Global Root G2
      (`crates/scraper/certs/`), the root of the `*.sastra.edu` chain.
- [x] Measure and note the release binary size increase in the PR: the
      stripped release `examples/public` binary on x86_64 Linux grows from
      4.55 MiB (rustls only) to 10.07 MiB with vendored OpenSSL (+5.5 MiB)
