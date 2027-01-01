---
name: skill-gardener
description: How Damsel keeps its agent skills alive and useful, by noticing when a skill is missing, wrong, stale or bloated and fixing it as part of normal work. Use whenever a task taught you something a future agent would need, a skill misled you or was out of date, you rediscovered something the hard way, at the end of a task, or when creating, changing, merging or pruning a skill.
metadata:
  author: me@drornir.dev
  kind: preference
---

# Skill management

Skills are living docs. Every agent tends them as it works, not only when asked.

Everything here and in [developer-docs/agent-skills.md](../../../developer-docs/agent-skills.md) is a
default, not a law. Suggest the default when it fits, then go with the user's
call.

## Tending skills while you work

- A skill misled you, or the code no longer matches it? Fix the skill in the same
  change: when the task already has an open PR, add it there as a commit, not as a
  separate skill PR.
- You had to dig for something a future agent will need again? That is a lesson.
  Add it to the skill that owns the topic, or to `developer-docs/` if
  people need it too (`docs/` is reserved for users).
- After using a skill, ask yourself: based on this run, how could it be better?
- **A small fix is a wrong detail**: a tip, link, command or trick that is false.
  Fix it now. Don't wait for a rewrite that may never happen.
- **A wrong core idea is not a small fix.** If the skill rests on an assumption
  that no longer holds, like a tool or process we replaced, or a scope that now
  misses half the job, don't patch it with one more line. Suggest a rewrite.
- **Many small fixes add up.** If a skill keeps getting patched (check its git
  log), suggest a rewrite.
- Bigger reshapes (new skill, rewrite, split, merge, delete): propose them to the
  user first.
- Before you change a skill, read
  [user-feedback.md](references/user-feedback.md), the lessons users gave on past
  skill edits. When a user corrects a skill edit, in conversation or on a PR, add
  the lesson there.
- You don't have to solve every problem. If one has no clear fix, or a skill is
  very complex, say so and suggest taking it offline: a focused session with a
  developer and the strongest model.

## Creating or reshaping a skill

Read [developer-docs/agent-skills.md](../../../developer-docs/agent-skills.md) first. It covers
whether a skill is worth having, its kind, how to write it, the house rules and
vendored skills (which you leave as they are).
