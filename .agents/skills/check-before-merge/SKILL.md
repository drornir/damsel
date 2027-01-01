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
[magic word](https://linear.app/docs/github) in the present tense, whichever
describes the change best, as in `completes LIN-123`:

- Closes the ticket: `completes` by default, such as when it finishes a feature;
  `fixes`, `closes` and the like where they say it better.
- Doesn't: `part of` by default; `refs` and the like where they say it better.
- Only related: `relates to`.
- Keep it from linking: `ignore` or `skip`.

Tickets are under the `Damsel` initiative, team `LIN`. Create one if none fits.
