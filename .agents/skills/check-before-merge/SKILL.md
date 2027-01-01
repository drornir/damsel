---
name: check-before-merge
description: The checks a Damsel pull request must pass before it is merged. Use when opening a pull request or getting one ready, when asked whether a change is ready to merge or ship, and before merging.
metadata:
  author: me@drornir.dev
  kind: preference
---

# Check before merge

Go through every check. Fix what fails, then check again.

## Linear ticket

The PR description links its ticket with the
[magic word](https://linear.app/docs/github) that best describes the change:
`Fixes`, `Implements`, `Part of` (doesn't close the ticket) and so on, as in
`Part of LIN-123`.

Tickets are under the `Damsel` initiative, team `LIN`. Create one if none fits.
