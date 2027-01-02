---
last_updated: 2027-01-02
---

# Testing

A test that passes proves nothing until you have seen it fail. Our harness passed three
PACSs while it would have missed swapped pixels, because all its fake images had the
same ones.

- **Unit tests live next to the code they test.** The top-level `tests/` is for the
  harness, which checks Damsel from the outside, and for [models](#models).
- **Break it and watch.** Break the code that a test guards, one fault at a time, and
  make sure that a test fails for the right reason. If none does, that is a blind spot.
  Put the code back.
- **Make every value different.** If two images, patients or numbers in the test data
  are equal, a mix-up between them goes unnoticed.
- **Check what comes with the data too**, such as labels, counts and statuses, not only
  the data.
- **Work out the expected answer another way** than the code under test does, or both
  make the same mistake.
- **Test the whole path**, up to what the user sees. Parts that work alone can still be
  put together wrong.
- **Start from a case with no fault.** If that one fails, the faulty ones prove nothing.
- **Let the system pick ports** (port 0), and write only to a temporary directory. A test
  on a fixed port once broke a real run of the harness next to it.
- **If timing matters, also run it while every core is busy.** One test passed alone each time, and
  failed in a third of the runs on a busy machine.
- **Run the harness's tests one at a time.** One run takes thousands of ports for half a
  minute, so two or three at once can fail with "Can't assign requested address".

Say what a pass doesn't cover in the pull request. In the harness, `liar.rs` is the fake
PACS that does all this: a new check there needs a fault that it catches.

## Every requirement of the protocol

Each requirement in [dimse/](dimse/index.md) is covered in one of these ways, and a test fails if
one is forgotten:

- **The `protocol` check** sends bytes that the specification allows or forbids, and checks how
  the PACS takes them, and every byte that it sends back. Each case in
  [cases.rs](../../tests/e2e/src/protocol/cases.rs) names its requirements. `protocols.rs` is its
  fake PACS.
- **[requirements.rs](../../tests/e2e/src/tests/requirements.rs)** lists the others, and what
  covers them: another check, a test next to Damsel's code, or nothing yet.

If a real PACS ends a case in another way, `protocol/accepted.rs` has exactly how. If all three
disagree with us, look at the specification again.

These cases must run one after the other. Eight at once made Orthanc look as if it didn't answer
some, because others kept it busy.

## Real PACSs

`cargo run --release -p damsel-e2e -- all` starts each PACS in `tests/e2e/other-pacs`,
runs every check on it, deletes it, and sums up. It needs Docker and about 7 minutes. Run
it after a change to what the checks send, expect or count, as the tests only know fake
PACSs. `--help` has the rest.

When the speeds don't matter, save time by checking several at once, with one command for each:
`--pacs orthanc all`. Each PACS has ports of its own, in `pacs.rs`.

Where a PACS does something else than we expect, `pacs.rs` lists that as an accepted difference,
with the reason. It counts for that PACS only, which is why we test three. Damsel is held to the
standard, except for [what we do differently](dicom-differences.md).

A PACS may send an image back in another format, such as without compression. Then the harness
decodes both and compares the pixels. It can't do that for images that were sent in a lossy format,
as decoders may differ a little there, nor for formats that we have no decoder for, such as JPEG-LS.
It says how many it didn't compare.

Two more are worth it now and then, such as before a release or after a change to sockets or
buffers:

- **Large images:** `all --scanners 1,4 --images 5 --size 4096` sends images of 34 MB. With
  `--size 16384` they have 0.5 GB, which is too much for dcmqrscp: its settings allow 1 GB for
  each study.
- **Linux:** `mise run test-linux` runs all tests in a Linux container. Don't edit files while it
  runs, as it reads them from your checkout. What it builds takes about 1.2 GB, and
  `docker volume rm damsel-linux-cargo damsel-linux-target` deletes that.

## Models

Tests try a few orders of events. A model in [Quint](https://quint.sh) describes a
design, and a checker tries them all. Write one before coding something where several sides
act at once and can fail at any moment, such as a connection or a write that must survive a
crash. It is no help with reading bytes or with speed.

- **The model is the specification.** Don't repeat in a page what it says. Explain it in
  comments, and link to it.
- `mise run model` checks all models, such as the
  [DICOM connection](../../tests/tla/dimse/connection.qnt). It isn't part of
  `mise run check`. Its tools come with the first run.
- A model can easily have more situations than a disk can hold. So a run stops when it has
  used 8 GB, or when less than 5 GB are free, and it deletes what it wrote. Don't use
  `quint verify` directly: it has no limit.
- To ask a model a question: `mise run model dimse --ask 'bothDone'`.
- A passing model needs planted faults as much as a test does: `mise run model --faults`.
  They are in a file next to the model.
- Models are in `tests/tla/`, with a folder for each topic, and not in `.quint/`, where the
  Quint skill puts them. Say in a model what it leaves out.
- It checks the design, not the code. Nothing compares the two yet.
- Why Quint and not TLA+: it has types, reads like code, and is checked by the same checker,
  TLC. In a trial both found the same planted bugs. TLA+ is better at showing that a detailed
  model keeps the promises of a simple one: in Quint, that mapping is written by hand.
