---
last_updated: 2027-01-02
---

# Errors

Every crate and app, the test harness included, has its own error enum, made with
[snafu](https://docs.rs/snafu). No `anyhow`, `eyre` or `Box<dyn Error>`: code and
tests must be able to tell failures apart.

```rust
#[derive(Debug, Snafu)]
enum Error {
    #[snafu(display("could not connect to {called_ae} at {addr}"))]
    Connect {
        called_ae: String,
        addr: SocketAddr,
        source: io::Error,
    },
}

fn connect(called_ae: &str, addr: SocketAddr) -> Result<TcpStream, Error> {
    TcpStream::connect(addr).context(ConnectSnafu { called_ae, addr })
}
```

- **Say what was being attempted, and on what**: AE title, SOP Instance UID, peer
  address, file path. Make them fields, not just text, so code and logs can use them.
- **Add what you know before passing an error up.** The caller can't get it back later.
- **Describe only your own step.** The cause goes in `source`. Whoever reports the
  error prints the whole chain, for example with `snafu::Report`.
- **Log an error once, where it's handled.** If you return it, don't log it.
- **No patient data**, such as names and patient IDs, in errors, logs or traces. Use
  UIDs and AE titles.
