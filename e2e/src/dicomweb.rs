//! Asks the PACS over DICOMweb which images it has.

use serde_json::Value;
use snafu::ResultExt;

use crate::{Error, Pacs, QueryAnswerSnafu, QuerySnafu, QueryStatusSnafu, TIMEOUT};

pub fn instance_url(pacs: &Pacs, instance_uid: &str) -> String {
    let base = pacs.dicomweb_url.trim_end_matches('/');
    format!("{base}/instances?SOPInstanceUID={instance_uid}")
}

pub fn has_instance(url: &str, instance_uid: &str) -> Result<bool, Error> {
    let response = minreq::get(url)
        .with_header("Accept", "application/dicom+json")
        .with_timeout(TIMEOUT.as_secs())
        .send()
        .context(QuerySnafu { url })?;
    match response.status_code {
        200 => {
            let instances: Vec<Value> =
                serde_json::from_slice(response.as_bytes()).context(QueryAnswerSnafu { url })?;
            // Don't trust the PACS to have applied our filter.
            Ok(instances
                .iter()
                .any(|instance| instance["00080018"]["Value"][0] == instance_uid))
        }
        // No matches, and no body to parse.
        204 => Ok(false),
        status => QueryStatusSnafu { url, status }.fail(),
    }
}
