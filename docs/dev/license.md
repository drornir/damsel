---
last_updated: 2027-01-02
---

# License

Damsel is MIT OR Apache-2.0. Dependencies must have a license listed in
[deny.toml](../../deny.toml), checked by `mise run check`. It doesn't catch C
libraries that crates bundle, so check those by hand.

Ask before allowing another license. One that is fine only for certain crates goes
under `exceptions`, such as CC0, which grants no patent rights.

## GPL

- No GPL or AGPL crate or library linked into our binaries.
- No copying or translating GPL code.
- Don't read GPL source while writing Damsel code. The DICOM standard and code under MIT or
  Apache-2.0 are fine. Code copied from there keeps its copyright notice.
- Running GPL programs as separate processes or containers is fine.

## The DICOM standard

It is free to read, but copyrighted by NEMA. Use its facts, such as numbers, UIDs and
rules, and write them in our own words. Don't copy its text, figures or tables.

## Test images

Real images must be public, de-identified by their publisher, and under a license that
allows any use, such as CC BY. They stay out of the repository: the harness downloads
them. Each needs its credit in [real-images.txt](../../tests/e2e/real-images.txt).
