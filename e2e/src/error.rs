use std::io;

use dicom_encoding::text::EncodeTextError;
use dicom_ul::{association, pdu::AbortRQSource};
use snafu::Snafu;

use crate::{TIMEOUT, pacs::PacsName};

/// `doing` is what the harness was doing at the time, such as "storing image 2.25.1".
#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    #[snafu(display("could not encode the dataset for {doing}"))]
    Encode {
        doing: String,
        source: dicom_object::WriteError,
    },

    #[snafu(display("could not encode text for {doing}"))]
    EncodeText {
        doing: String,
        source: EncodeTextError,
    },

    #[snafu(display("could not connect to {called_ae} at {addr}"))]
    Connect {
        called_ae: String,
        addr: String,
        source: association::Error,
    },

    #[snafu(display(
        "{called_ae} at {addr} rejected an association from {calling_ae} for {sop_class}"
    ))]
    Rejected {
        called_ae: String,
        addr: String,
        calling_ae: String,
        sop_class: String,
        source: association::Error,
    },

    #[snafu(display("{called_ae} at {addr} aborted the association while {doing}: {reason:?}"))]
    Aborted {
        called_ae: String,
        addr: String,
        doing: String,
        reason: AbortRQSource,
    },

    /// Has no `source`, because the operating system describes our own timeout as
    /// "resource temporarily unavailable".
    #[snafu(display("{called_ae} at {addr} did not respond within {TIMEOUT:?} while {doing}"))]
    Timeout {
        called_ae: String,
        addr: String,
        doing: String,
    },

    #[snafu(display("the association with {called_ae} at {addr} failed while {doing}"))]
    Association {
        called_ae: String,
        addr: String,
        doing: String,
        source: association::Error,
    },

    #[snafu(display("could not send data to {called_ae} at {addr} while {doing}"))]
    Send {
        called_ae: String,
        addr: String,
        doing: String,
        source: io::Error,
    },

    #[snafu(display("could not read what {called_ae} replied while {doing}"))]
    ReadReply {
        called_ae: String,
        doing: String,
        source: dicom_object::ReadError,
    },

    #[snafu(display("{called_ae} broke the protocol while {doing}: {problem}"))]
    Protocol {
        called_ae: String,
        doing: String,
        problem: &'static str,
    },

    /// Our limitation, not necessarily the PACS's fault.
    #[snafu(display("the harness can't convert character set {charset:?} for {doing}"))]
    Charset { doing: String, charset: String },

    #[snafu(display("{pacs} got {count} things wrong"))]
    Differences { pacs: PacsName, count: usize },
}
