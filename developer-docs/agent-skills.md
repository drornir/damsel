---
last_updated: 2027-01-02
---

# Agent Skills

Agent skills teach coding agents how to do a job in this repo. Each one is a
folder in `.agents/skills/` with a `SKILL.md`. The agent always sees each skill's
short `description`. It reads the rest only when a task matches.

This page is for anyone, person or agent, who writes, reviews or prunes skills.
How agents tend skills while they work is in the
[`skill-gardener` skill](../.agents/skills/skill-gardener/SKILL.md).

## Two kinds of skills

The split comes from
[Red Hat](https://next.redhat.com/2026/07/28/building-skills-for-ai-agents-pitfalls-and-best-practices/).
Knowing the kind tells you how to keep a skill alive.

### Capability skills

A capability skill makes up for something the model can't do reliably yet with
someone else's tool: how to call it, or how to work around its quirks.

- **Short-lived.** As models and tools get better, the agent stops needing them.
- **How to keep it alive:** now and then, ask an agent to do the job without the
  skill. If it does fine, retire the skill.

### Preference skills

A preference skill holds how we work: a release checklist, how we debug a failing
end-to-end run, a team process.

- **Long-lived**, but only worth it while it matches what we really do. A stale
  checklist is worse than none.
- **The value is in the whole process**: what to check, in what order, and why.
  The agent can do each step alone. The skill makes the steps a process you can
  repeat.
- **How to keep it alive:** when the process changes, update the skill in the same
  change.

Quirks of our own tools (the e2e harness, our Kubernetes setup, our CI) make a
preference skill too. A better model won't make them go away; fixing the tool
will. When the tool gets fixed, retire the skill.

### Mixed skills

A preference skill may need notes about a third-party tool's quirks. Keep them as
plain files in the skill's `references/` folder. The skill stays; the notes may
get trimmed or deleted when agents no longer need them.

### The `kind` tag

Every skill we own sets `kind: capability` or `kind: preference` under `metadata`,
next to `author`. A skill's kind never changes.

## When a skill is worth it

Each skill has a cost. Its description sits in front of every agent, in every
session. And someone has to keep it up to date.
[PostHog](https://posthog.com/newsletter/writing-agent-skills) suggests writing a
skill for work that:

- **You do again and again.** "Have you done it three times and will you do it
  three more times?"
- **Agents do badly by default.** Ask an agent to do it first. If it does fine,
  you don't need a skill.
- **Needs context the model doesn't have.** For example, where our test data
  lives, or data with odd shapes.
- **Can run on autopilot.** A goal, context, a way to check the result, and a
  schedule. For example, babysitting PRs or hunting flaky tests.

If none of these fit, a page in `developer-docs/`, or nothing, is better.

The same cost applies to splitting a skill: split only when a topic needs its own
trigger, or when later steps tempt the agent to rush the current one.

## The description is the trigger

The agent sees only the `description` of every skill, all the time, and opens a
skill when a task matches it. So the description decides whether a skill gets used
at all.

- Say what the skill does and when to use it, in one or two sentences. Name the
  situations, including ones where the user does not say the keyword ("a pod
  crashes on boot", not only "debug Kubernetes").
- Don't repeat the same situation in different words, and don't list every
  synonym. Every description competes for the agent's attention with all the
  others.
- Say what the skill is not for when a neighbour skill could be confused with it.
- Keep it under the spec's 1024 characters; shorter is better.

Before writing or changing a `description`, fetch
[Optimizing skill descriptions](https://agentskills.io/skill-creation/optimizing-descriptions.md)
and read its first two sections, "How skill triggering works" and "Writing
effective descriptions". Skip the eval sections after them.

## What makes a skill good

Before writing or reshaping a skill, fetch and read the latest
[Agent Skills best practices](https://agentskills.io/skill-creation/best-practices.md).
It changes over time, so read it live rather than relying on memory. The points
below add to it.

- **Point to docs first.** Coding standards and other shared knowledge live in
  `developer-docs/`. A skill links to the right page instead of carrying its
  own copy.
- **Keep the top light.** `SKILL.md` holds what every use needs. Material only
  some uses need goes in `references/` in the skill folder, with a one-line
  pointer that says when to read it. The pointer's wording decides whether the
  agent actually goes there. Keep `references/` for things only this skill needs,
  usually the low-level details agents trip on. Anything a human or another skill
  would also want belongs in `developer-docs/`.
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

## House rules

- Skills live in `.agents/skills/<name>/SKILL.md`. `.claude/skills` is a symlink
  to it.
- Format follows the open [Agent Skills spec](https://agentskills.io/specification):
  `name` matches the folder, `description` says what and when. All triggers go in
  `description`; we don't use Claude Code's separate `when_to_use` field.
- Our skills set `author: me@drornir.dev` and `kind: capability` or `kind: preference`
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
- The [GPL rules](../.agents/skills/gpl-rules/SKILL.md) apply to skills and their
  references too: no code copied or translated from GPL sources.

## Other agent files

- `AGENTS.md` stays nearly empty. What agents need goes in a skill.
- No `CLAUDE.md`: Claude Code reads `AGENTS.md` only without one.
- Hook scripts go in `.agents/hooks`.

## Vendored skills

Vendored skills come from outside Damsel. Leave them as they are; to change one,
update it from its source. Skip them in bulk edits and link fixes.

A skill is vendored if its `metadata.author` is anyone but `me@drornir.dev`. Check before
editing a skill you didn't write. When you copy in a skill, make sure its license
lets us redistribute it and its `metadata.author` names the source.

## Sources

- <https://next.redhat.com/2026/07/28/building-skills-for-ai-agents-pitfalls-and-best-practices/>
- <https://posthog.com/newsletter/writing-agent-skills>
