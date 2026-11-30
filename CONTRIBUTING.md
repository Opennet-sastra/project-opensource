# Contributing to sastrakit

## Workflow

1. Fork the repository and create your feature branch from `main`.
2. Keep pull requests focused on a single change.
3. Pull requests are squash-merged into `main`.

## Commit Messages

Use conventional commit style:
- `feat: scrape internal marks breakdown`
- `fix: handle empty captcha response`
- `docs: update build guide`
- `refactor: simplify attendance parsing`

## Layer Dependency Rules

Never break these architectural rules:
- `scraper` and `storage` depend on `domain` only, never on each other.
- Apps (in their own repositories) depend on `sastrakit` (the `sync` crate) only.
- `domain` contains no I/O and no heavy external dependencies.
- `sync` is the only crate that wires concrete portal sources into `storage`.

## Scope

This repository is the library only. UI code, screens and app packaging
belong in an app repository. If an app needs data or behaviour the library
doesn't offer, open an issue here describing what's missing.

## Finding Something to Work On

Open work is written up as self-contained tasks in
[`docs/tasks/`](docs/tasks/README.md). Put your name on one, then branch as
`task/<task-file-name>`.

## Ground Rules

- Everything runs on the device: no backend servers or third-party APIs.
- Never disable TLS certificate verification.
- Never commit credentials, session cookies or real student data. Sanitise
  every HTML fixture before committing it.
- Library crates log through the `log` crate and never use `println!`.

## Pre-commit Verification

Run the same gate CI runs before opening a PR:
```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```
or simply `just check`.
