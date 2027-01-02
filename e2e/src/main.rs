//! Test harness that checks a running PACS from the outside.
//!
//! It sends one known image with C-STORE, then asks the PACS over DICOMweb
//! whether it has it.

#![expect(
    clippy::result_large_err,
    reason = "dicom-rs errors are large, but the first error ends the run"
)]

mod dicomweb;
mod image;
mod store;
#[cfg(test)]
mod tests;

use std::{io, time::Duration};

use clap::Parser;
use dicom_ul::{association, pdu::AbortRQSource};
use snafu::{Snafu, ensure};

use image::Image;

/// How long to wait for the PACS at each step: to connect, to take more data, to
/// send more data, and to answer a DICOMweb query.
const TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });

/// Send one synthetic image to a PACS, and check that the PACS has it.
///
/// The defaults are for the dcm4chee in e2e/pacs/dcm4chee.
#[derive(Debug, Parser)]
struct Pacs {
    /// Where the PACS takes DICOM connections, as host:port
    #[arg(long, default_value = "127.0.0.1:11112")]
    addr: String,

    /// AE title of the PACS
    #[arg(long, default_value = "DCM4CHEE")]
    called_ae: String,

    /// AE title we introduce ourselves with
    #[arg(long, default_value = "DAMSEL_E2E")]
    calling_ae: String,

    /// Base URL of the PACS's DICOMweb services
    #[arg(
        long,
        default_value = "http://127.0.0.1:8080/dcm4chee-arc/aets/DCM4CHEE/rs"
    )]
    dicomweb_url: String,
}

#[derive(Debug, Snafu)]
enum Error {
    #[snafu(display("could not encode image {instance_uid}"))]
    Encode {
        instance_uid: String,
        source: dicom_object::WriteError,
    },

    #[snafu(display("could not connect to {called_ae} at {addr}"))]
    Connect {
        called_ae: String,
        addr: String,
        source: association::Error,
    },

    #[snafu(display(
        "{called_ae} at {addr} rejected an association from {calling_ae} to store images"
    ))]
    Rejected {
        called_ae: String,
        addr: String,
        calling_ae: String,
        source: association::Error,
    },

    #[snafu(display("{called_ae} at {addr} aborted the association while {step}: {reason:?}"))]
    Aborted {
        called_ae: String,
        addr: String,
        step: &'static str,
        reason: AbortRQSource,
    },

    /// Has no `source`, because the operating system describes our own timeout as
    /// "resource temporarily unavailable".
    #[snafu(display("{called_ae} at {addr} did not respond within {TIMEOUT:?} while {step}"))]
    Timeout {
        called_ae: String,
        addr: String,
        step: &'static str,
    },

    #[snafu(display("the association with {called_ae} at {addr} failed while {step}"))]
    Association {
        called_ae: String,
        addr: String,
        step: &'static str,
        source: association::Error,
    },

    #[snafu(display("could not send image {instance_uid} to {called_ae} at {addr}"))]
    Send {
        instance_uid: String,
        called_ae: String,
        addr: String,
        source: io::Error,
    },

    #[snafu(display("could not read the reply of {called_ae} to storing image {instance_uid}"))]
    ReadReply {
        instance_uid: String,
        called_ae: String,
        source: dicom_object::ReadError,
    },

    #[snafu(display("{called_ae} replied to storing image {instance_uid} without a status"))]
    NoStatus {
        instance_uid: String,
        called_ae: String,
    },

    /// Any status but success. That includes warnings, which mean that the PACS
    /// stored the image but changed it or found fault with it.
    #[snafu(display(
        "{called_ae} replied to storing image {instance_uid} with status 0x{status:04X} instead of success"
    ))]
    Refused {
        instance_uid: String,
        called_ae: String,
        status: u16,
    },

    #[snafu(display("the DICOMweb query {url} failed"))]
    Query { url: String, source: minreq::Error },

    #[snafu(display("the DICOMweb query {url} failed: HTTP status {status}"))]
    QueryStatus { url: String, status: u16 },

    #[snafu(display("the DICOMweb query {url} failed: the answer is not a list of instances"))]
    QueryAnswer {
        url: String,
        source: serde_json::Error,
    },

    #[snafu(display(
        "{called_ae} replied that it stored image {instance_uid}, but the DICOMweb query {url} does not find it"
    ))]
    Missing {
        instance_uid: String,
        called_ae: String,
        url: String,
    },
}

#[snafu::report]
fn main() -> Result<(), Error> {
    let pacs = Pacs::parse();
    let image = Image::new();
    check_store(&pacs, &image)?;
    println!("{} stored image {}", pacs.called_ae, image.instance_uid);
    Ok(())
}

fn check_store(pacs: &Pacs, image: &Image) -> Result<(), Error> {
    store::store(pacs, image)?;
    let url = dicomweb::instance_url(pacs, &image.instance_uid);
    ensure!(
        dicomweb::has_instance(&url, &image.instance_uid)?,
        MissingSnafu {
            instance_uid: &image.instance_uid,
            called_ae: &pacs.called_ae,
            url,
        }
    );
    Ok(())
}
