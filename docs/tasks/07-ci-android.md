# 07 · Android build check in CI

**Owner:** _unassigned_ · **Area:** `.github/workflows/ci.yml`

## Problem

CI (`.github/workflows/ci.yml`) runs fmt, clippy and tests on Linux only.
Android is the main target, but nothing checks that the core still builds
for it. C dependencies (`ring` from rustls, and OpenSSL once task 01 lands)
need the Android NDK toolchain.

## Steps

1. Add a job that installs the NDK (e.g. `nttld/setup-ndk`) and
   `cargo-ndk`, then runs:
   ```bash
   rustup target add aarch64-linux-android
   cargo ndk -t arm64-v8a check --workspace
   ```
   `just android` runs the same check locally.
2. Optionally add `cargo check --target x86_64-pc-windows-msvc` on a
   `windows-latest` runner.
3. Add `cargo deny check` (the justfile already has a recipe) to catch
   licence problems and vulnerable dependencies.

## Done when

- [ ] A PR that breaks the Android build fails CI
- [ ] The CI run stays under ~10 minutes with caching
