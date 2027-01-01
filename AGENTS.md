# Damsel

An open source PACS in Rust, meant to run on Kubernetes. The layout is in
[README.md](README.md).

## GPL rules

Damsel is licensed MIT OR Apache-2.0.

- No GPL or AGPL crate or library is linked into our binaries.
- Don't copy or translate GPL code.
- Don't read GPL source while writing Damsel code. Work from the DICOM standard.
- Running GPL programs as separate processes or containers, as the test harness
  may, is fine.

`cargo deny check` enforces the first rule for Rust crates, using `deny.toml`.
It does not see the licenses of C or C++ libraries that a crate links or bundles,
so check those by hand before adding such a dependency.

## Checks

Run these before committing:

```sh
cargo build --workspace
cargo test --workspace
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo deny check
```

## Docs

`developer-docs/` is for what we write for ourselves. `docs/` is reserved for
user-facing docs, which don't exist yet.

## Agent files

Instructions go in this file. Don't add a `CLAUDE.md`: Claude Code reads
`AGENTS.md` only when there is none.

Skills go in `.agents/skills`. `.claude/skills` is a symlink to it. See
[developer-docs/agent-skills.md](developer-docs/agent-skills.md).

Hook scripts go in `.agents/hooks`. Claude Code runs them from
`.claude/settings.json`.
