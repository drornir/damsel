---
last_updated: 2027-01-02
---

# Rust

What runs in a hospital must not crash, whatever other systems send it. So `apps/` and
`crates/` have strict rules. Most are lints in [Cargo.toml](../../Cargo.toml), with their
reasons. This page has the rest. How we make errors is in [Errors](errors.md).

## What the lints can't see

- **Check a length that the sender claims against a limit before reserving memory for
  it.** Otherwise a few bytes can make an app reserve gigabytes.
- **Limit how deep things may nest**, such as DICOM sequences. Each level of recursion
  takes some of the stack. When it is full the whole app ends, and nothing can catch
  that.
- **Give every network read and write a timeout, and every queue a maximum size.**
  Otherwise one stuck system holds its connection forever, or fills the memory.
- **Read the "Panics" section of what you call.** `copy_from_slice`, `Vec::remove`,
  `map[&key]` and `a << n` can panic, and no lint tells. If a function has a safe
  replacement, add it to [clippy.toml](../../clippy.toml).
- **Don't lose an error in a way that no lint sees**, such as `if let Ok(..)`, `.ok()`,
  `unwrap_or_default()` or `drop(result)`.

## When something panics anyway

A mistake, ours or a library's, can still panic. Then only that connection may end:

- Each connection runs in its own thread or task. What started it logs the panic.
- Connections share as little data as possible, because a panic can leave it
  half-changed.

Overflow that the lints miss panics too, also in release builds. Losing a connection is
better than going on with a wrong number.

## Exceptions

Only the maintainer approves one. It is an `#[expect(lint, reason = "...")]` on that one
spot, not on a file or crate. Unlike `#[allow]`, it complains once it is no longer
needed.

While the maintainer is away, agents work around it within the rules, and list the spot
in the pull request.

## New libraries

Each library is more code that can panic or have security holes. Agents may add one that
is widely used, maintained and has an [allowed license](license.md). The pull request
says why it is needed. Ask about anything less known.

Try a library in a debug build too. Rust then stops at some memory errors that a release build
hides, which is how we found that the JPEG 2000 decoder `openjp2`, C code translated to unsafe
Rust, has one. `hayro-jpeg2000` has no unsafe code.

What is only used for tests, fuzzing or verification doesn't run in production, so it
can be less widely used and proven. The license rules stay the same.

## Fuzzing

Fuzzing feeds random broken data to code until it crashes. A pull request that touches
code reading bytes from outside is fuzzed for a few minutes before it merges.

There is no such code yet. The fuzzer comes with the first parser.
