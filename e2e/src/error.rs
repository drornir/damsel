use std::{io, net::SocketAddr, path::PathBuf};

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

    #[snafu(display("could not read what {called_ae} sent while {doing}"))]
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

    #[snafu(display("could not listen on {addr}, where the PACS sends the images we ask for"))]
    Listen { addr: String, source: io::Error },

    #[snafu(display(
        "{called_ae} never connected to {calling_ae} at {listening_at}, where we waited \
         {TIMEOUT:?} for it while {doing}"
    ))]
    NeverConnected {
        called_ae: String,
        calling_ae: String,
        listening_at: SocketAddr,
        doing: String,
    },

    #[snafu(display(
        "{called_ae} sent neither an image nor a final reply for {TIMEOUT:?} while {doing}"
    ))]
    Stalled { called_ae: String, doing: String },

    /// Our limitation, not necessarily the PACS's fault.
    #[snafu(display("the harness can't convert character set {charset:?} for {doing}"))]
    Charset { doing: String, charset: String },

    /// Without what the line says, because it is in the repository.
    #[snafu(display("line {number} of real-images.txt makes no sense"))]
    List { number: usize },

    #[snafu(display("could not find the home directory, to keep the real images in"))]
    NoCacheDir,

    #[snafu(display("could not read or write {} in the cache of real images", path.display()))]
    Cache { path: PathBuf, source: io::Error },

    #[snafu(display("could not run curl to download {url}"))]
    RunCurl { url: String, source: io::Error },

    /// The reason is what curl says.
    #[snafu(display("could not download {name}, listed in real-images.txt, from {url}: {reason}"))]
    Download {
        name: String,
        url: String,
        reason: String,
    },

    #[snafu(display("{url} is not the file {name} that real-images.txt lists: it has {problem}"))]
    WrongFile {
        name: String,
        url: String,
        problem: String,
    },

    #[snafu(display("could not read the header of {name}"))]
    ReadMeta {
        name: String,
        source: dicom_object::meta::Error,
    },

    #[snafu(display("the harness can't read transfer syntax {uid} of {name}"))]
    TransferSyntax { name: String, uid: String },

    #[snafu(display("could not read {name}"))]
    ReadFile {
        name: String,
        source: dicom_object::ReadError,
    },

    #[snafu(display("dicom-rs can't write {name} exactly as it was"))]
    NotLossless { name: String },

    #[snafu(display("{pacs} got {count} things wrong"))]
    Differences { pacs: PacsName, count: usize },
}
