---
last_updated: 2027-01-02
---

# Principles

How to decide what nobody has written down.

1. **Accept as much as possible, and send only what is strict.** We can't fix the systems that
   connect to us. What we send keeps to the standard and is easy to parse.
2. **Security always wins over that.** Who may connect, and the limits on size, time and nesting,
   stay strict. So does input that can be read in two ways: another system may read it the other
   way, and that can get around a check.
3. **Simple and modern inside, the old protocols at the edge.** Damsel is a full solution by
   itself. It speaks the old protocols so that other systems can work with it, but they don't
   decide how it is built.
4. **Everything reasonable can be configured, and nothing has to be.** The defaults must do for the
   average user.

## Style

- **Boring names** that say what a part does. Our storage server is the "store".
- **The exact role.** Say "requester" or "destination", not "viewer" for both.
- **Few words, and nothing obvious.**
- **No invented requirements or use cases.** If a choice about the product is open, give the
  maintainer options.
