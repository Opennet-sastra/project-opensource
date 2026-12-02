# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- Layered workspace architecture (`domain`, `scraper`, `captcha`, `storage`, `sync`).
- Portal scraper covering Profile, Attendance, Marks, Grades, Exams, Hostel, Absent Hours and Course History.
- Public website scrapers for academic updates, news and events, curriculum, faculty and the academic calendar.
- On-device captcha solving with an embedded ONNX OCR model.
- CI running fmt, clippy (`-D warnings`) and tests.

### Changed
- Project renamed from opennet to **sastrakit**. Apps depend on the `sastrakit`
  crate; the internal crates are published as `sastrakit-*`.
- `SyncService` methods return `DomainError` instead of `String`.
- Library crates log through the `log` facade instead of printing.

### Security
- TLS certificate verification is always on.
- Passwords and session cookies are redacted from `Debug` output.

### Removed
- The Dioxus demo app (`crates/app`). This repository is now the library only;
  the app moves to its own repository.
