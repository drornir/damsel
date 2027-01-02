use std::{io, net::SocketAddr, path::PathBuf, process::ExitStatus, time::Duration};

use dicom_encoding::text::EncodeTextError;
use dicom_ul::{
    association,
    pdu::{AbortRQSource, AssociationRJResult},
};
use snafu::Snafu;

use crate::{TIMEOUT, pacs::PacsName, pixels::Undecodable};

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

    /// Without dicom-rs.
    #[snafu(display("could not open a connection with {called_ae} at {addr}"))]
    RawConnection {
        called_ae: String,
        addr: String,
        source: io::Error,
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

    #[snafu(display("the pixels can't be decoded"))]
    DecodePixels { source: Undecodable },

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

    #[snafu(display("could not run the command {command:?}"))]
    RunCommand { command: String, source: io::Error },

    /// The reason is in what the command printed.
    #[snafu(display("the command {command:?} failed: {status}"))]
    CommandFailed { command: String, status: ExitStatus },

    #[snafu(display("could not run docker to {doing}"))]
    RunDocker { doing: String, source: io::Error },

    /// The reason is what docker says.
    #[snafu(display("docker could not {doing}: {reason}"))]
    Docker { doing: String, reason: String },

    #[snafu(display("could not read {}, which sets up the PACS", path.display()))]
    ReadSetup { path: PathBuf, source: io::Error },

    #[snafu(display(
        "{} is not what this harness was built with, so build the harness again",
        path.display()
    ))]
    OldBuild { path: PathBuf },

    #[snafu(display(
        "already there, running or not: {pacs}. Someone may still need that, so nothing was \
         started or deleted. Run `docker compose down -v` in its directory in tests/e2e/other-pacs to \
         delete it with all of its images, or add --delete-data"
    ))]
    AlreadyThere { pacs: String },

    #[snafu(display("something of {pacs} is still there after it was deleted"))]
    StillThere { pacs: PacsName },

    #[snafu(display(
        "could not delete {pacs}, so it may still be running. Delete it with `docker compose \
         down -v` in tests/e2e/other-pacs/{pacs}"
    ))]
    LeftBehind {
        pacs: PacsName,
        #[snafu(source(from(Error, Box::new)))]
        source: Box<Error>,
    },

    #[snafu(display("could not get ready for Ctrl-C"))]
    Signals { source: io::Error },

    /// Most likely a mistake in the harness or in dicom-rs.
    #[snafu(display("the harness panicked: {message}"))]
    Panicked { message: String },

    #[snafu(display("{count} of {total} checks did not pass"))]
    NotAllPassed { count: usize, total: usize },

    #[snafu(display("{called_ae} at {addr} kept taking images after the kill command was done"))]
    StillRunning { called_ae: String, addr: String },

    #[snafu(display(
        "{called_ae} at {addr} did not accept associations within {waited:?} after it was \
         killed and started again"
    ))]
    NotBack {
        called_ae: String,
        addr: String,
        waited: Duration,
        #[snafu(source(from(Error, Box::new)))]
        source: Box<Error>,
    },

    #[snafu(display("could not save the results in {}", path.display()))]
    SaveResults { path: PathBuf, source: io::Error },

    #[snafu(display("could not read the results in {}", path.display()))]
    ReadResults { path: PathBuf, source: io::Error },

    #[snafu(display(
        "the results in {} have format {format}, and this harness only knows format {known}",
        path.display()
    ))]
    UnknownFormat {
        path: PathBuf,
        format: u32,
        known: u32,
    },

    #[snafu(display("could not save the report in {}", path.display()))]
    SaveReport { path: PathBuf, source: io::Error },

    #[snafu(display("{pacs} got {count} things wrong"))]
    Differences { pacs: PacsName, count: usize },
}

impl Error {
    /// Whether the PACS rejected an association, but says that it may accept one later.
    pub fn is_temporary_rejection(&self) -> bool {
        matches!(
            self,
            Self::Rejected {
                source: association::Error::Rejected { association_rj, .. },
                ..
            } if association_rj.result == AssociationRJResult::Transient
        )
    }
}
