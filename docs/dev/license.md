---
last_updated: 2027-01-02
---

# License

Damsel is MIT OR Apache-2.0. Dependencies must have a license listed in
[deny.toml](../../deny.toml), checked with `cargo deny check`. It doesn't catch C
libraries that crates bundle, so check those by hand.

## GPL

- No GPL or AGPL crate or library linked into our binaries.
- No copying or translating GPL code.
- Don't read GPL source while writing Damsel code. Work from the DICOM standard.
- Running GPL programs as separate processes or containers is fine.
