//! How the PACSs differ from `docs/dev/dimse/`. Seen with the versions in
//! `tests/e2e/other-pacs`.
//!
//! Orthanc and dcmqrscp are alike, because both use DCMTK.

use super::{
    Ending::{self, Aborted, Closed, NoContexts, Rejected, Released, Silent, Works},
    Rule,
    inspect::{COPIED, EVEN, RESERVED},
};
use crate::pacs::PacsName;

/// The cases that end in another way, and how.
pub fn endings(name: PacsName) -> &'static [(&'static str, Ending)] {
    match name {
        PacsName::Dcm4chee => &[
            ("an unknown PDU instead of a request", Closed),
            ("a request of 67 bytes", Closed),
            ("a request that claims to have 4 GB", Closed),
            ("a request without an application context", Works),
            ("a request without presentation contexts", NoContexts),
            ("a context without a transfer syntax", Closed),
            (
                "a context without a transfer syntax, next to a good one",
                Closed,
            ),
            ("two different contexts with the same ID", Closed),
            ("the same context twice", Closed),
            ("two different application contexts", Rejected(1, 1, 2)),
            ("two different user informations", Works),
            ("a context with two different abstract syntaxes", Works),
            ("two different maximum lengths", Works),
            ("an item that runs past the end of the request", Closed),
            ("an item that runs past the end of its parent", Closed),
            ("a request that ends in the header of an item", Closed),
            ("a maximum length of 2 bytes", Closed),
            ("a release of 5 bytes", Aborted(2, 6)),
            ("a release of 3 bytes", Aborted(2, 6)),
            ("a P-DATA-TF without PDVs", Silent),
            ("a P-DATA-TF of 3 bytes", Silent),
            ("a maximum length of 7", Works),
            ("a P-DATA-TF over the maximum length", Works),
            (
                "an element twice in a command, with different values",
                Works,
            ),
            ("data in a context that was not accepted", Aborted(0, 0)),
            ("a dataset where a command is due", Aborted(2, 5)),
            ("a dataset in the middle of a command", Aborted(2, 5)),
            ("another context in the middle of a command", Aborted(2, 5)),
            ("sends an image, for a maximum length of 7", Works),
        ],
        PacsName::Orthanc => &[
            ("an unknown PDU instead of a request", Closed),
            ("a request of 67 bytes", Silent),
            ("a request that claims to have 4 GB", Closed),
            (
                "a request without an application context",
                Rejected(1, 1, 2),
            ),
            ("a request without presentation contexts", Silent),
            ("a context without a transfer syntax", Silent),
            (
                "a context without a transfer syntax, next to a good one",
                Silent,
            ),
            ("two different contexts with the same ID", Works),
            ("two different application contexts", Rejected(1, 1, 2)),
            ("two different user informations", Works),
            ("a context with two different abstract syntaxes", Works),
            ("two different maximum lengths", Works),
            ("an item that runs past the end of the request", Silent),
            ("an item that runs past the end of its parent", Silent),
            ("a request that ends in the header of an item", Silent),
            ("an unknown PDU", Aborted(0, 0)),
            ("a P-DATA-TF without PDVs", Aborted(0, 0)),
            ("a P-DATA-TF of 3 bytes", Aborted(0, 0)),
            ("a PDV without a control header", Aborted(0, 0)),
            ("a PDV that runs past the end of its PDU", Aborted(0, 0)),
            ("a P-DATA-TF that claims to have 4 GB", Aborted(0, 0)),
            ("a maximum length of 9", Silent),
            ("a maximum length of 7", Silent),
            ("a P-DATA-TF over the maximum length", Aborted(0, 0)),
            ("pieces of 7 bytes", Aborted(0, 0)),
            ("pieces of 1 byte", Aborted(0, 0)),
            (
                "an element twice in a command, with different values",
                Works,
            ),
            ("data in a context that was not accepted", Aborted(0, 0)),
            ("sends an image, for a maximum length of 7", Released),
            ("gets an answer of 67 bytes", Closed),
            ("gets an unknown PDU as the answer", Closed),
        ],
        PacsName::Dcmqrscp => &[
            ("an unknown PDU instead of a request", Closed),
            ("a request of 67 bytes", Closed),
            ("a request that claims to have 4 GB", Closed),
            (
                "a request without an application context",
                Rejected(2, 1, 2),
            ),
            ("a request without presentation contexts", Closed),
            ("a context without a transfer syntax", Closed),
            (
                "a context without a transfer syntax, next to a good one",
                Closed,
            ),
            ("two different contexts with the same ID", Works),
            ("two different application contexts", Rejected(2, 1, 2)),
            ("two different user informations", Works),
            ("a context with two different abstract syntaxes", Works),
            ("two different maximum lengths", Works),
            ("an item that runs past the end of the request", Closed),
            ("an item that runs past the end of its parent", Closed),
            ("a request that ends in the header of an item", Closed),
            ("an unknown PDU", Aborted(0, 0)),
            ("a P-DATA-TF without PDVs", Aborted(0, 0)),
            ("a P-DATA-TF of 3 bytes", Aborted(0, 0)),
            ("a PDV without a control header", Aborted(0, 0)),
            ("a PDV that runs past the end of its PDU", Aborted(0, 0)),
            ("a P-DATA-TF that claims to have 4 GB", Aborted(0, 0)),
            (
                "an application context that ends with a space",
                Rejected(2, 1, 2),
            ),
            ("a maximum length of 9", Aborted(0, 0)),
            ("a maximum length of 7", Aborted(0, 0)),
            ("a P-DATA-TF over the maximum length", Aborted(0, 0)),
            ("pieces of 7 bytes", Aborted(0, 0)),
            ("pieces of 1 byte", Aborted(0, 0)),
            ("an empty piece in the middle", Aborted(0, 0)),
            (
                "an element twice in a command, with different values",
                Works,
            ),
            ("data in a context that was not accepted", Aborted(0, 0)),
            ("sends an image, for a maximum length of 7", Released),
            ("gets an answer of 67 bytes", Closed),
            ("gets an unknown PDU as the answer", Closed),
        ],
    }
}

/// The rules for what one sends that it breaks.
pub fn broken_rules(name: PacsName) -> &'static [Rule] {
    match name {
        PacsName::Dcm4chee => &[COPIED, EVEN],
        PacsName::Orthanc | PacsName::Dcmqrscp => &[COPIED, RESERVED],
    }
}
