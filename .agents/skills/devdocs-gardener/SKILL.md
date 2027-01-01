---
name: devdocs-gardener
description: How Damsel keeps `devdocs/`, the docs we write for ourselves, true and worth reading, by noticing when a page is missing, wrong, stale or bloated and fixing it as part of normal work. Use whenever a change makes a page wrong, a page misled you, a decision was made or a question answered that the code doesn't explain, at the end of a task, or when adding, changing, merging or removing a page.
metadata:
  author: me@drornir.dev
  kind: preference
---

# Devdocs gardener

A wrong page is worse than no page: people and agents act on it. Every agent tends
`devdocs/` as it works, not only when asked.

Everything here is a default, not a law. Suggest it when it fits, then go with the
user's call.

## Tending pages while you work

- Your change made a page wrong, or a page misled you? Fix it in the same pull
  request.
- **Decisions are the easiest thing to lose.** When the user picks one way over
  another, write down what was chosen, why, and what was turned down. The code
  only shows what won.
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

## Where it belongs

- **`devdocs/`**: what people and agents both need, or more than one skill needs.
- **A skill**: steps an agent follows at a certain moment. It links to the page for
  the details. See `skill-gardener`.
- **A code comment**: what only matters to someone reading that code.
- **`docs/`**: anything for the people who run Damsel.

## What makes a page good

- **One topic, one page, one place.** Link to it instead of repeating it.
- **Say why.** The reason is what lets someone judge whether a rule still holds.
- **Start with what the reader came for.** Background goes last, or goes away.
- **Leave out what goes stale by itself**: file lists, versions, anything the code
  or `--help` already answers.
- **Mark what isn't true yet.** A plan that reads like a fact misleads.
- **Cut as you add.** Adding feels safe and removing feels risky, so pages silt up.
- Update `last_updated` when you change a page, or checked that it still holds.
