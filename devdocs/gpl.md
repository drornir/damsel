---
last_updated: 2027-01-02
---

# GPL rules

- No GPL or AGPL crate or library linked into our binaries. `cargo deny check`
  catches crates, but not C libraries they bundle.
- No copying or translating GPL code.
- Don't read GPL source while writing Damsel code. Work from the DICOM standard.
- Running GPL programs as separate processes or containers is fine.
