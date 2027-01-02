# Damsel

An open source PACS (picture archiving and communication system) in Rust, meant
to run on Kubernetes.

Damsel is at the very beginning: there are no DICOM features yet.

> [!NOTE]
> AI is used heavily in this project, for code, docs and planning.

## Layout

| Path               | Contents                                                              |
| ------------------ | --------------------------------------------------------------------- |
| `crates/dimse`     | The DIMSE network protocol                                            |
| `crates/codec`     | Image compression formats                                             |
| `crates/storage`   | Library for storing and reading images                                |
| `crates/directory` | Who may connect, by AE title, and the C-MOVE address book             |
| `apps/gateway`     | Holds the connections from scanners and other DICOM systems           |
| `apps/store`       | The storage server, a wrapper around `crates/storage`                 |
| `apps/converter`   | Converts images between formats                                       |
| `apps/proxy`       | Optional: adds what scanners and workstations lack, such as TLS, auth |
| `tests/e2e`        | Test harness that checks a running PACS from the outside              |
| `tla`              | Specifications that a checker tries out, written in Quint             |
| `kubernetes`       | Kubernetes files (empty for now)                                      |
| `docs/dev`         | How we build Damsel, for the people and agents working on it          |

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.

Don't bring in GPL code: see the [GPL rules](docs/dev/license.md#gpl).
