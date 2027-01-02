//! How `tests/e2e/other-pacs` sets up each PACS.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::pacs::PacsName;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setup {
    /// The image or package that the PACS comes from, with its tag or version.
    pub version: String,
    /// The settings by the name of their file, without comments, health checks and
    /// passwords.
    pub files: BTreeMap<String, String>,
    /// Whether the harness started the PACS itself, without any data, so that this is what
    /// ran. Otherwise it's only how `tests/e2e/other-pacs` would start it.
    #[serde(default)]
    pub is_certain: bool,
}

/// The files that set the PACS up, by their name in its directory, and how the name of its
/// image or package starts.
pub fn files(pacs: PacsName) -> (&'static str, &'static [(&'static str, &'static str)]) {
    match pacs {
        PacsName::Dcm4chee => (
            "dcm4che/dcm4chee-arc-psql:",
            &[(
                "compose.yaml",
                include_str!("../other-pacs/dcm4chee/compose.yaml"),
            )],
        ),
        PacsName::Orthanc => (
            "orthancteam/orthanc:",
            &[(
                "compose.yaml",
                include_str!("../other-pacs/orthanc/compose.yaml"),
            )],
        ),
        PacsName::Dcmqrscp => (
            "dcmtk=",
            &[
                (
                    "compose.yaml",
                    include_str!("../other-pacs/dcmqrscp/compose.yaml"),
                ),
                (
                    "Dockerfile",
                    include_str!("../other-pacs/dcmqrscp/Dockerfile"),
                ),
                (
                    "dcmqrscp.cfg",
                    include_str!("../other-pacs/dcmqrscp/dcmqrscp.cfg"),
                ),
            ],
        ),
    }
}

impl Setup {
    pub fn of(pacs: PacsName) -> Self {
        let (package, files) = files(pacs);
        let files: BTreeMap<_, _> = files
            .iter()
            .map(|&(name, content)| (name.to_owned(), settings(content)))
            .collect();
        let mut words = files.values().flat_map(|file| file.split_whitespace());
        Self {
            version: words
                .find(|word| word.starts_with(package))
                .unwrap_or("unknown")
                .to_owned(),
            files,
            is_certain: false,
        }
    }
}

/// Only has to understand our own files.
fn settings(file: &str) -> String {
    let mut settings = String::new();
    let mut health_check = None;
    for line in file.lines() {
        let indent = line.len() - line.trim_start().len();
        let line = line.split(" # ").next().unwrap_or_default().trim_end();
        if line.trim_start().starts_with('#') || line.is_empty() {
            continue;
        }
        if health_check.is_some_and(|start| indent > start) {
            continue;
        }
        health_check = (line.trim_start() == "healthcheck:").then_some(indent);
        let lowercase = line.to_lowercase();
        let secrets = ["password", "secret", "token"];
        if health_check.is_none() && !secrets.iter().any(|it| lowercase.contains(it)) {
            settings += line;
            settings += "\n";
        }
    }
    settings
}
