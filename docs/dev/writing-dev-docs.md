---
last_updated: 2027-01-02
---

# Writing dev docs

`docs/dev/` holds what we write for ourselves, the people and agents building
Damsel. Agents do most of the upkeep, as part of normal work.

This page is for anyone, person or agent, who writes, reviews or prunes a page. How
agents tend pages while they work is in the
[`docs-dev-gardener` skill](../../.agents/skills/docs-dev-gardener/SKILL.md).

## Where it belongs

**The repo holds the present, Linear holds the past and the plans.** Everything
there is to know about how Damsel is now is in the repo. Past decisions, what was
turned down, and [what we plan to do](sdlc.md) are in Linear.

- **`docs/dev/`**: what people and agents both need, or more than one skill needs.
- **A skill**: steps an agent follows at a certain moment. It links to the page for
  the details. See [Agent Skills](agent-skills.md).
- **A code comment**: what only matters to someone reading that code.
- **The rest of `docs/`**: anything for the people who run Damsel.

## What makes a page good

- **One topic, one page, one place.** Link to it instead of repeating it.
- **Say why.** The reason is what lets someone judge whether a rule still holds.
- **Start with what the reader came for.** Background goes last, or goes away.
- **Leave out what goes stale by itself**: file lists, versions, anything the code
  or `--help` already answers.
- **Only what is true now.** Plans and drafts stay in Linear until they are. The
  exception is a specification that we build from, such as [DIMSE](dimse/index.md). It says
  what isn't built yet.
- **Cut as you add.** Adding feels safe and removing feels risky, so pages silt up.

## House rules

- Pages are named after their topic. A topic with several pages gets a folder, such as
  [`dimse/`](dimse/index.md), whose homepage is `index.md`.
- Each page starts with `last_updated` in the frontmatter. Update it when you change
  the page, or checked that it still holds.
