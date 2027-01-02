---
last_updated: 2027-01-02
---

# Terminal output

What our programs write is read by people, by other programs, and from files. These are the
rules for all of it. The test harness follows them today, in
[color.rs](../../tests/e2e/src/color.rs).

## When to color

`--color auto|always|never` decides, and wins over the environment. With `auto`, the
default, the first of these that fits decides:

1. `NO_COLOR` is set: no color.
2. `CLICOLOR_FORCE` is set: color, also into a file or a pipe.
3. `TERM` is `dumb`, or the stream isn't a terminal: no color.
4. Otherwise: color.

An empty variable counts as not set, and any other value as set, also `0`.

Decide for stdout and stderr separately. One can be a terminal while the other goes to a
file.

`anstream` does this detection. We only correct it where it colors a dumb terminal because
`CI` or `CLICOLOR` is set. It also leaves out the colors if `TERM` isn't set at all or
`CLICOLOR` is `0`, which is fine. Clap asks it too, but doesn't know our `--color`, so we
print clap's help and errors ourselves.

## How to write

- **Color never carries meaning alone.** The word is there too, such as `passed` or
  `FAILED`. Some people don't see the color, and files don't have it.
- **Results go to stdout, progress and errors to stderr**, so that `>` and `|` get only
  results.
- **A line that redraws itself is for terminals.** Elsewhere, write plain lines. Keep it
  shorter than the terminal is wide, and ask for the width each time, because people
  resize. Nothing can clear a line that went on below.
- **Escape what comes from outside, and color it afterwards.** A PACS can send codes that
  clear the screen or write a green "passed". `paint` does both, in that order, so that the
  only codes are ours.
- **Color only on the way to the terminal**, never in text that is saved or compared.

Green is for what is good, red for what is wrong, and yellow for what we don't know, such as a
check that could not run. What matters less is dim. Use only the basic colors: people choose
how their terminal shows them.
