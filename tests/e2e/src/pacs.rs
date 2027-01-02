//! The PACSs we know how to test.

use std::fmt;

use clap::ValueEnum;
use dicom_core::Tag;
use dicom_dictionary_std::tags;
use serde::{Deserialize, Serialize};

use crate::{
    find::Level,
    protocol::{Ending, Rule, accepted},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PacsName {
    Dcm4chee,
    Orthanc,
    Dcmqrscp,
}

impl fmt::Display for PacsName {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::Dcm4chee => "dcm4chee",
            Self::Orthanc => "orthanc",
            Self::Dcmqrscp => "dcmqrscp",
        })
    }
}

#[derive(Debug, Clone)]
pub struct Pacs {
    pub name: PacsName,
    /// As host:port.
    pub addr: String,
    pub called_ae: String,
    pub calling_ae: String,
    /// As host:port, where we take the images that we ask it to send.
    pub listen: String,
    /// Accepted difference: optional C-FIND keys that the PACS ignores when matching,
    /// and leaves out of its answers. DICOM PS3.4, C.2.2.1.3 allows that, for optional
    /// keys only.
    pub unsupported_keys: &'static [(Level, Tag)],
    /// Accepted difference: answers that leave out an unsupported key have status 0xFF00,
    /// though DICOM PS3.4, C.4.1.1.4 wants 0xFF01.
    pub hides_unsupported_keys: bool,
    /// Accepted difference if false: a query for, say, a study ID leaves out studies
    /// that have none. DICOM PS3.4, C.2.2.1.2 says that an unknown value matches
    /// whatever the query asks for.
    pub unknown_matches: bool,
    /// Accepted difference: attributes that the PACS adds to images.
    pub added_attributes: &'static [Tag],
    /// Accepted difference: attributes that the PACS may change, as long as it keeps the
    /// original value in Original Attributes Sequence.
    pub changed_attributes: &'static [Tag],
    /// Accepted difference: the numbers of images in pending replies to C-MOVE may be
    /// wrong. Those in the final reply may not.
    pub miscounts_pending: bool,
    /// Accepted difference: cases of the protocol check that end in another way, and how.
    pub endings: &'static [(&'static str, Ending)],
    /// Accepted difference: rules for the bytes that one sends, which the PACS breaks.
    pub broken_rules: &'static [Rule],
}

/// An accepted difference that came up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Accepted {
    pub kind: AcceptedKind,
    pub level: Option<Level>,
    pub tag: Option<Tag>,
    /// If it isn't about an attribute.
    pub what: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcceptedKind {
    /// See [`Pacs::unsupported_keys`].
    UnsupportedKey,
    /// See [`Pacs::hides_unsupported_keys`].
    HiddenUnsupportedKey,
    /// See [`Pacs::unknown_matches`].
    UnknownLeftOut,
    /// See [`Pacs::added_attributes`].
    AddedAttribute,
    /// See [`Pacs::changed_attributes`].
    ChangedAttribute,
    /// Original Attributes Sequence was added. Comes with [`Pacs::changed_attributes`].
    OriginalsAdded,
    /// See [`Pacs::miscounts_pending`].
    MiscountedPending,
    /// See [`Pacs::endings`].
    OtherEnding,
    /// See [`Pacs::broken_rules`].
    BrokenRule,
}

impl AcceptedKind {
    /// What the PACS does differently, for the reports.
    pub fn what(self) -> &'static str {
        match self {
            Self::UnsupportedKey => "Ignores a key in searches, and leaves it out of the answers",
            Self::HiddenUnsupportedKey => "Doesn't say that it ignores a key in searches",
            Self::UnknownLeftOut => "Leaves out of a search what has no value there",
            Self::AddedAttribute => "Adds an attribute to images",
            Self::ChangedAttribute => "Changes an attribute of images",
            Self::OriginalsAdded => "Adds the original values of what it changed",
            Self::MiscountedPending => "Miscounts images before the final reply to C-MOVE",
            Self::OtherEnding => "Takes unusual or invalid messages in another way",
            Self::BrokenRule => "Breaks a rule for the bytes that it sends",
        }
    }

    /// Why we accept it, for the reports.
    pub fn why(self) -> &'static str {
        match self {
            Self::UnsupportedKey => {
                "DICOM lets a PACS ignore an optional key when it searches, and leave it out of \
                 its answers (PS3.4, C.2.2.1.3)."
            }
            Self::HiddenUnsupportedKey => {
                "DICOM wants such answers to have status 0xFF01 instead of 0xFF00 (PS3.4, \
                 C.4.1.1.4). Damsel will do that, but has to work with PACSs that don't."
            }
            Self::UnknownLeftOut => {
                "DICOM wants a search for a value to also return what has no value there (PS3.4, \
                 C.2.2.1.2). PACSs commonly leave that out, and so will Damsel, because who \
                 searches for a value doesn't want everything without one."
            }
            Self::AddedAttribute => {
                "DICOM lets a PACS add what it needs to tell patients apart (PS3.4, B.4.1.3)."
            }
            Self::ChangedAttribute => {
                "DICOM lets a PACS make an image match the rest of its series (PS3.4, B.4.1.3), \
                 and the image still has the original value."
            }
            Self::OriginalsAdded => {
                "This is where a PACS keeps the original values of what it changed."
            }
            Self::MiscountedPending => {
                "The counts before the final reply only show progress, and those in the final \
                 reply were right."
            }
            Self::OtherEnding => {
                "No image depends on it, as proper messages work. Damsel has to do what its \
                 specification says."
            }
            Self::BrokenRule => {
                "Damsel has to keep this rule, and has to work with PACSs that don't."
            }
        }
    }
}

impl Pacs {
    /// The PACS as it runs from `tests/e2e/other-pacs`.
    pub fn profile(name: PacsName) -> Self {
        // Each sends to another port, so that several can be checked at once.
        let (addr, called_ae, listen) = match name {
            PacsName::Dcm4chee => ("127.0.0.1:11112", "DCM4CHEE", "127.0.0.1:11190"),
            PacsName::Orthanc => ("127.0.0.1:4242", "ORTHANC", "127.0.0.1:11191"),
            PacsName::Dcmqrscp => ("127.0.0.1:11113", "DCMQRSCP", "127.0.0.1:11192"),
        };
        Self {
            name,
            addr: addr.to_owned(),
            called_ae: called_ae.to_owned(),
            calling_ae: "DAMSEL_E2E".to_owned(),
            listen: listen.to_owned(),
            unknown_matches: match name {
                PacsName::Dcm4chee | PacsName::Orthanc | PacsName::Dcmqrscp => false,
            },
            unsupported_keys: match name {
                PacsName::Dcm4chee | PacsName::Orthanc => &[],
                // Seen with DCMTK 3.6.9 and 3.7.0.
                PacsName::Dcmqrscp => &[
                    (Level::Study, tags::MODALITIES_IN_STUDY),
                    (Level::Study, tags::NUMBER_OF_STUDY_RELATED_SERIES),
                    (Level::Study, tags::NUMBER_OF_STUDY_RELATED_INSTANCES),
                    (Level::Series, tags::SERIES_DESCRIPTION),
                    (Level::Series, tags::NUMBER_OF_SERIES_RELATED_INSTANCES),
                    (Level::Image, tags::SOP_CLASS_UID),
                ],
            },
            // Seen with DCMTK 3.6.9 and 3.7.0.
            hides_unsupported_keys: matches!(name, PacsName::Dcmqrscp),
            added_attributes: match name {
                // It needs an issuer to tell apart equal IDs from different hospitals, and
                // makes one up. DICOM PS3.4, B.4.1.3 allows that, though with a warning in
                // the reply to C-STORE, which dcm4chee doesn't give.
                PacsName::Dcm4chee => &[tags::ISSUER_OF_PATIENT_ID],
                PacsName::Orthanc | PacsName::Dcmqrscp => &[],
            },
            changed_attributes: match name {
                // It makes some images match the rest of their series. The standard allows
                // that in the same way as the issuer.
                PacsName::Dcm4chee => &[tags::ACQUISITION_TIME],
                PacsName::Orthanc | PacsName::Dcmqrscp => &[],
            },
            // dcm4chee sometimes counts an image both as completed and as remaining. Seen
            // with 5.36.0, in about one of 45 runs.
            miscounts_pending: matches!(name, PacsName::Dcm4chee),
            endings: accepted::endings(name),
            broken_rules: accepted::broken_rules(name),
        }
    }
}
