---
last_updated: 2027-01-02
---

# Testing

A test that passes proves nothing until you have seen it fail. Our harness passed three
PACSs while it would have missed swapped pixels, because all its fake images had the
same ones.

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

Say what a pass doesn't cover in the pull request. In the harness, `liar.rs` is the fake
PACS that does all this: a new check there needs a fault that it catches.
