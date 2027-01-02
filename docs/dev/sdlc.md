---
last_updated: 2027-01-02
---

# How we build

## Plan in Linear

- **Project**: the big picture.
- **Milestone**: a big capability we want to reach.
- **Issue title**: one step in how the milestone gets implemented.
- **Issue dependencies**: which issues block which. They form a DAG, which gives the
  order of work.
- **Issue description**: the technical details of the concrete implementation.

All of it is temporary: it matters until the work is done, then it is history.

When the plan changes midway, update the issue description so it stays the current
plan, and leave a comment saying what changed and why.

## Build in pull requests

Take an issue that nothing blocks. Changes go through a pull request
[linked to its issue](linear.md), pass the
[`check-before-merge` skill](../../.agents/skills/check-before-merge/SKILL.md), and are
squash merged. Agents open and merge them without asking.

The checks run on your machine, with `mise run check`. There is no CI, because
everything stays on the machine.

An issue is often one pull request, but it can take several, and one pull request can
cover several issues. Do what fits the work.

## Keep what lasts in the repo

What stays relevant after the implementation goes in `docs/`, or in `docs/dev/` if
it's for ourselves, in the pull request that makes it true. Drafts can live in Linear
until then.
