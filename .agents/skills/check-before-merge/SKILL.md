---
name: check-before-merge
description: The checks a Damsel pull request must pass before it is merged. Use when opening a pull request or getting one ready, when asked whether a change is ready to merge or ship, and before merging.
metadata:
  author: me@drornir.dev
  kind: preference
---

# Check before merge

Run this on every pull request, right before merging it. Having read it earlier
doesn't count.

- `mise run check` passes on the code being merged. There is no CI, so nothing else
  runs it.
- Every new or changed test and check was [seen failing](../../../docs/dev/testing.md)
  on a fault it should catch. The description says what they don't cover.
- The change fits our [principles](../../../docs/dev/principles.md).
- The description links a [Linear ticket](../../../docs/dev/linear.md). Create one
  if none fits.
- `skill-gardener` and `docs-dev-gardener` ran over the change and what you
  learned making it. Fixes go in the same pull request.
- The title and description are edited to match what the pull request does now, not
  what it set out to do. Do this last.
