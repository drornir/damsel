---
name: skill-gardener
description: How Damsel keeps its agent skills alive and useful, by noticing when a skill is missing, wrong, stale or bloated and fixing it as part of normal work. Use whenever a task taught you something a future agent would need, a skill misled you or was out of date, you rediscovered something the hard way, at the end of a task, or when creating, changing, merging or pruning a skill.
metadata:
  author: damsel
  kind: preference
---

# Skill management

Skills are living docs. Every agent tends them as it works, not only when asked.

Everything here is a default, not a law. Every rule has exceptions. Suggest the
default when it fits, then go with the user's call. For existing exceptions, the
same holds: you may suggest a change, but don't push it.

## Tending skills while you work

- A skill misled you, or the code no longer matches it? Fix the skill in the same
  change: when the task already has an open PR, add it there as a commit, not as a
  separate skill PR.
- You had to dig for something a future agent will need again? That is a lesson.
  Add it to the skill that owns the topic, or to `docs/` if people need it too.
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

## What makes a skill good

Before writing or reshaping a skill, fetch and read the latest
[Agent Skills best practices](https://agentskills.io/skill-creation/best-practices.md).
It changes over time, so read it live rather than relying on memory. Our points
below add to it.

- **The description is the trigger.** Before writing or changing a
  `description`, fetch
  [Optimizing skill descriptions](https://agentskills.io/skill-creation/optimizing-descriptions.md)
  and read its first two sections, "How skill triggering works" and "Writing
  effective descriptions". Skip the eval sections after them. On top of that:
  every description sits in front of the agent all the time and competes for its
  attention. Name the general situations, including ones where the user doesn't
  say the keyword, but don't repeat the same situation in different words.
- **Point to docs first.** Coding standards and other shared knowledge live in
  `docs/` and `AGENTS.md`. A skill links to the right page instead of carrying its
  own copy.
- **Keep the top light.** `SKILL.md` holds what every use needs. Material only
  some uses need goes in `references/` in the skill folder, with a one-line
  pointer that says when to read it. The pointer's wording decides whether the
  agent actually goes there. Keep `references/` for things only this skill needs,
  usually the low-level details agents trip on. Anything a human or another skill
  would also want belongs in `docs/`.
- **Firm on the goal, loose on the steps.** Say what "done" looks like and how to
  check it. Be exact about limits and about context the agent can't find. Leave
  the steps, the error handling and runtime details (line numbers, file lists,
  versions) to the agent.
- **Keep related things together.** A concept's rule, reason and caveats under
  one heading, not scattered.
- **One meaning, one place.** If two skills say the same thing, one of them should
  point to the other.
- **Say what to do.** Describe the target behaviour. A "don't" names the thing you
  want avoided; keep it only for hard guardrails, paired with what to do instead.
- **Cut what changes nothing.** If the agent would do it anyway, the line is
  noise. Same for what `ls`, `--help` or a quick file read already answers.
- **Prune old layers.** Adding feels safe and removing feels risky, so skills silt
  up. Remove what is stale.

## Not everything needs a skill

Each skill adds a description that every agent pays for. Before writing one, try
the job without it: if an agent does fine, skip the skill. To weigh a new skill
with the user, use
[When a skill is worth it](../../../docs/agent-skills.md#when-a-skill-is-worth-it).

The same cost applies to splitting a skill: split only when a topic needs its own
trigger, or when later steps tempt the agent to rush the current one.

## Two kinds of skills

Every skill we own has a kind. It never changes.

- **Capability**: makes up for something the model can't do well yet with someone
  else's tool, like quirks of a third-party tool or API. Retire it when an agent
  does fine without it.
- **Preference**: how we work, like a release checklist or how we debug. Keep it
  in sync with what we really do. Quirks of our own tools (the e2e harness, our
  Kubernetes setup, our CI) count as preference: a better model won't remove them;
  fixing the tool will.

A preference skill may keep capability notes, meaning third-party tool quirks it
needs, as plain files in its `references/` folder. The skill stays for good. Trim
or delete a note when an agent no longer needs it.

More on both kinds, written for people too:
[docs/agent-skills.md](../../../docs/agent-skills.md).

## House rules

- Skills live in `.agents/skills/<name>/SKILL.md`. `.claude/skills` is a symlink
  to it.
- Format follows the open [Agent Skills spec](https://agentskills.io/specification):
  `name` matches the folder, `description` says what and when. All triggers go in
  `description`; we don't use Claude Code's separate `when_to_use` field.
- Our skills set `author: damsel` and `kind: capability` or `kind: preference`
  under `metadata` in the frontmatter.
- Description length: the spec's limit (1024 characters) is the one to respect.
- Scripts live in the repo, not inside the skill folder. This is unlike the
  [spec's scripts advice](https://agentskills.io/skill-creation/using-scripts):
  our skills only run inside this repo, and scripts should be easy to find, review
  and run without an agent. Put a script with the code it serves, or in
  `scripts/`. The skill says when and how to run it.
- Optional `paths:` globs auto-load a skill on matching files. Not in the open
  spec, but [Claude Code](https://code.claude.com/docs/en/skills#frontmatter-reference)
  supports it.
- The [GPL rules](../../../AGENTS.md#gpl-rules) apply to skills and their
  references too: no code copied or translated from GPL sources.

## Vendored skills

Vendored skills come from outside Damsel. Leave them as they are; to change one,
update it from its source. Skip them in bulk edits and link fixes.

A skill is vendored if its `metadata.author` is anyone but `damsel`. Check before
editing a skill you didn't write. When you copy in a skill, make sure its license
lets us redistribute it and its `metadata.author` names the source.
