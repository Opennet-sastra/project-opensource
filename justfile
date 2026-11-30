set windows-shell := ["powershell.exe", "-NoLogo", "-Command"]

default: check

# Run formatting check, clippy with warnings denied, and tests across all workspace crates
check:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace

# Check dependencies with cargo-deny
deny:
    cargo deny check

# Build the login test APK (arm64 phones)
login-apk:
    cd crates/login-test && dx build --android --target aarch64-linux-android
