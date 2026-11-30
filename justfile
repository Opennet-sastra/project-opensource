default: check

# The same gate CI runs: formatting, clippy with warnings denied, and tests
check:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings
    cargo test --workspace

# Build the API docs and open them in a browser
doc:
    cargo doc --workspace --no-deps --open

# Check that the library still builds for Android phones (needs cargo-ndk and the NDK)
android:
    cargo ndk -t arm64-v8a check --workspace

# Check dependencies with cargo-deny
deny:
    cargo deny check
