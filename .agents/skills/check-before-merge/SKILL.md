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

The PR description links its ticket with a
[magic word](https://linear.app/docs/github), as in `completes LIN-123`:

- Closes the ticket: `completes` or `fixes`.
- Doesn't close: `part of`.
- Only related: `relates to`.
- Keep it from linking: `ignore` or `skip`.

Tickets are under the `Damsel` initiative, team `LIN`. Create one if none fits.

## Gardening

Run `skill-gardener` and `dev-docs-gardener` over the change and what you learned
making it. Fixes go in the same pull request.
