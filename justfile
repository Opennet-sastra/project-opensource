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

# Static checks for every crate, including the phone app (swi-testbed)
check-all: check

# Build the swi-testbed APK (arm64 phones)
testbed-apk:
    cd crates/swi-testbed; dx build --android --target aarch64-linux-android

# Phone live check: build, install and launch (no separate APK build needed) swi-testbed on a connected device (adb)
verify-phone:
    adb devices
    dx serve --android --package swi-testbed
