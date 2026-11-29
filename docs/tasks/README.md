# Open tasks

Each file in this folder is one self-contained task that one person can pick
up. Put your name in the task's **Owner** line, open a branch named
`task/<file-name>`, and send a PR to `main`. See [`../ROADMAP.md`](../ROADMAP.md)
for the bigger picture.

Every PR must pass the same gate CI runs:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --exclude app --all-targets -- -D warnings
cargo test --workspace --exclude app
```

Ground rules: everything runs on the device, with no servers or third-party
APIs. TLS verification stays on. Never commit credentials, cookies or real
student data, not even in fixtures. Use small commits with conventional
commit messages.

| # | Task | Area | Priority |
|---|------|------|----------|
| 01 | [Public-site TLS](01-public-site-tls.md) | scraper | **High**: public data is broken |
| 02 | [Report scrape errors instead of empty data](02-portal-error-reporting.md) | scraper, sync, domain | **High** |
| 03 | [Ship ONNX Runtime with the app](03-onnx-runtime.md) | captcha | **High**: captcha fails without it |
| 04 | [Portal parser fixtures and tests](04-portal-fixtures-tests.md) | scraper | Medium |
| 05 | [Persistent on-device storage](05-persistent-storage.md) | storage | Medium |
| 06 | [Public API docs and headless example](06-api-docs-example.md) | all core crates | Medium |
| 07 | [Android build check in CI](07-ci-android.md) | CI | Medium |
| 08 | [Verify the demo app on Windows](08-app-verify-windows.md) | app | Medium |
| 09 | [Split the core into its own repository](09-repo-split.md) | repo | Do last |
