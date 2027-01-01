---
name: gpl-rules
description: Damsel stays free of GPL and AGPL code, which must not be linked, copied, translated or even read while writing Damsel code. Use before adding a dependency, before looking at how another PACS or DICOM project does something, and when running GPL tools.
metadata:
  author: me@drornir.dev
  kind: preference
---

# GPL rules

- No GPL or AGPL crate or library linked into our binaries. `cargo deny check`
  catches crates, but not C libraries they bundle.
- No copying or translating GPL code.
- Don't read GPL source while writing Damsel code. Work from the DICOM standard.
- Running GPL programs as separate processes or containers is fine.
