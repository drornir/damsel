---
name: quint-models
description: How Damsel runs and changes its Quint models without filling the disk. Use before running, writing or changing a model (.qnt), before any `quint verify` or TLC run, and when checking a design for races, deadlocks or crashes, even if nobody says Quint. Use it together with the general `quint` skill, which teaches the language. Where they differ, this one wins.
metadata:
  author: me@drornir.dev
  kind: preference
---

# Quint models

Read "Models" in [docs/dev/testing.md](../../../docs/dev/testing.md) first: when a model is
worth writing, and the commands.

- **Check models only with `mise run model`.** A model can have more situations than any
  disk can hold: a plain `quint verify` wrote 3 GB a minute, and TLC went on after Quint was
  stopped. The runner limits memory and disk, stops TLC, and deletes what it wrote.
  `quint typecheck`, `quint test` and `quint run` are fine by themselves.
- **"Too many situations" means that the model is too big.** Make it smaller: fewer
  participants, lower counts such as `MAX_DATA`, or leave out what no property looks at. Say
  in the model what it no longer covers. Ask the user before raising the limits.
- **Files go in `tests/tla/<topic>/`**, never in `.quint/`.
- **A new or changed property needs a fault that it catches**, in `<model>_faults.py`. Run
  `mise run model --faults` after changing a model.
- After a run that was killed or crashed, check that no `tlc2.TLC` process is left. The next
  `mise run model` deletes leftover files.
