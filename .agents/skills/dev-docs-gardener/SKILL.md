---
name: dev-docs-gardener
description: Keeps `devdocs/`, the docs we write for ourselves, true and short. Use when a change makes a page wrong, when you learned or decided something the next person working on Damsel needs to know, before merging, and when adding, changing or removing a page.
metadata:
  author: me@drornir.dev
  kind: preference
---

# Dev docs gardener

- A page no longer true? Fix it in the same pull request.
- Learned or decided something the code doesn't show? Add it to the page that owns
  the topic. If only agents need it, it goes in a skill.
- Cut what is stale, repeated, or quick to find in the code.
- Update `last_updated` on pages you change.
- Propose new pages, rewrites and deletions to the user first.

`docs/` is reserved for user-facing docs.
