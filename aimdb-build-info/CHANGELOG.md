# Changelog - aimdb-build-info

All notable changes to the `aimdb-build-info` crate will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.1] - 2026-12-22

### Changed

- `sha2` 0.10 → 0.11.

## [0.1.0] - 2026-11-03

### Added

- **First release (#331)**: the build-info section (format 1), its `no_std`
  parser, the build-script helper (feature `build`), `section!()`, and the
  board linker fragment `aimdb_build_info.x`.
