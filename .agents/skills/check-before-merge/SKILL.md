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

The pull request links to the Linear ticket it works on, in its description:
`Fixes LIN-123` if merging finishes the ticket, `Part of LIN-123` if not.

Look for an existing ticket first. Damsel's work is tracked under the Linear
initiative `Damsel`, in team `LIN`. If no ticket covers the change, create one
there, in the project that fits, and link that. A ticket that is only nearby is
not a match.
