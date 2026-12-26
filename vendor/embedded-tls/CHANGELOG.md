# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## Unreleased

### Security

- Update P-256 and P-384 to 0.14 and RSA to 0.10. Require crypto-bigint 0.7.6 or newer (RUSTSEC-2026-0387, RUSTSEC-2023-0071).
- Providers now use signature 3. Wrap immutable signing keys in `StatelessSigner` to implement `SignerMut`. Board RNGs still use rand_core 0.6.

## aimdb-embedded-tls 0.19.1

A fork of embedded-tls 0.19.0 for AimDB. Use embedded-tls once it releases these fixes.

- The client requires a verified `Certificate` and `CertificateVerify`, or a pre-shared key it offered, before it accepts the server's `Finished`. Backport of upstream 999157a (#215).
- An encrypted record without a content type fails with `TlsError::InvalidRecord` rather than panicking.
- A handshake message after the handshake fails with `TlsError::InvalidHandshake` rather than panicking. Backport of upstream d23c2c4.
- `CertificateRef`, `CertificateEntryRef` and `CertificateVerifyRef` are public, so that a `TlsVerifier` can be written outside the crate.

## 0.19.0

- Added post-quantum hybrid named groups.
- Add missing implementation to support Client Certificate Authorization (#135)
- Changed edition from 2021 to 2024.
- Add ALPN extension support.
- Move certificate resolution from TlsConfig into CryptoProvider
- Upgrade defmt, embedded-io
- Support RSA signatures
- Add brainpool and ml-dsa signature algorithms
- Add CompressCertificate extension
- Add server chain validation with rust native pki using RustCrypto (rustpki feature)
- Added EcdsaSecp384r1Sha384 and ability to exdend signature schemes
- Introduce a configurable FlushPolicy to control when the TLS layer flushes its underlying transport.

## 0.17.0 - 2024-01-06

- Update to stable rust

## 0.16.3 - 2023-11-04

- Don't block when reading into an empty buffer

## 0.16.2 - 2023-11-02

- Re-add `impl_trait_projections` to support older nightly rustc versions

## 0.16.1 - 2023-10-30

- Corrected recommended read buffer size (16640 bytes instead of 16384)
- Use unwrap macro where possible
- Update to embedded-io 0.6
- Update dependencies

## 0.15.0 - 2023-08-26

- Updated p256 dependency from 0.11 to 0.13.2 (#124)
- Fix reading buffered data in multiple steps (#121, #122)
- Fix error in NewSessionTicket message handling (#120)

## 0.14.1 - 2023-04-29

- Correctly handle transcript of coalesced records, attempt 2.

## 0.14.0 - 2023-04-29

- Refactoring and improving API.
- Support splitting read and write of a connection.
- Properly flush write buffer after handshake.
- Implement BufRead traits for connections.
- Better handling of protocol violations and unsupported features.
- Correctly handle transcript of coalesced records.
