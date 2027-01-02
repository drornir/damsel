---
name: docs-dev-gardener
description: How Damsel keeps `docs/dev/`, the docs we write for ourselves, true and worth reading, by noticing when a page is missing, wrong, stale or bloated and fixing it as part of normal work. Use whenever a change makes a page wrong, a page misled you, a decision was made or a question answered that the code doesn't explain, at the end of a task, or when adding, changing, merging or removing a page.
metadata:
  author: me@drornir.dev
  kind: preference
---

# Docs dev gardener

A wrong page is worse than no page: people and agents act on it. Every agent tends
`docs/dev/` as it works, not only when asked.

Everything here and in
[docs/dev/writing-dev-docs.md](../../../docs/dev/writing-dev-docs.md) is a default, not
a law. Suggest it when it fits, then go with the user's call.

## Tending pages while you work

- Your change made a page wrong, or a page misled you? Fix it in the same pull
  request.
- **Decisions are the easiest thing to lose.** When the user picks one way over
  another, the page says how it is now and why. What it was before and what was
  turned down go in the Linear ticket.
- You had to dig, or ask the user, for something the next person will need? Add
  the answer to the page that owns the topic.
- **A wrong detail is a small fix.** Fix it now.
- **A wrong core idea is not.** If a page describes a design or process we moved
  away from, don't patch it with one more line. Suggest a rewrite or deletion.
- **Many small fixes add up.** If a page keeps getting patched (check its git log),
  suggest a rewrite.
- Bigger reshapes (new page, rewrite, split, merge, delete): propose them to the
  user first.
- Before you change a page, read [user-feedback.md](references/user-feedback.md).
  When a user corrects a page, add the lesson there.

## Writing or reshaping a page

Read [docs/dev/writing-dev-docs.md](../../../docs/dev/writing-dev-docs.md) first. It
covers what belongs in `docs/dev/`, what makes a page good, and the house rules.
