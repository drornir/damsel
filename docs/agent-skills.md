---
last_updated: 2027-01-02
---

# Agent Skills

Agent skills teach coding agents how to do a job in this repo. Each one is a
folder in `.agents/skills/` with a `SKILL.md`. The agent always sees each skill's
short `description`. It reads the rest only when a task matches.

This page is for people who write, review or prune skills. The rules agents follow
are in the [`skill-gardener` skill](../.agents/skills/skill-gardener/SKILL.md).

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

If none of these fit, a page in `docs/`, or nothing, is better.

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

The agent-side rules, with links to the upstream guidance, are in the
[`skill-gardener` skill](../.agents/skills/skill-gardener/SKILL.md).

## Sources

- [`.agents/skills/skill-gardener/SKILL.md`](../.agents/skills/skill-gardener/SKILL.md)
- <https://next.redhat.com/2026/07/28/building-skills-for-ai-agents-pitfalls-and-best-practices/>
- <https://posthog.com/newsletter/writing-agent-skills>
