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
