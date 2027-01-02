//! Asks the PACS what it has with C-FIND, and works out what it should answer.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use dicom_core::{
    DataDictionary, DataElement, PrimitiveValue, Tag, VR, dictionary::DataDictionaryEntry,
};
use dicom_dictionary_std::{StandardDataDictionary, tags, uids};
use dicom_object::InMemDicomObject;
use serde::{Deserialize, Serialize};

use crate::{
    charset::{IMPLICIT_VR_LITTLE_ENDIAN, text},
    dimse::{Request, associate},
    error::{Error, ProtocolSnafu},
    known_set::Image,
    pacs::Pacs,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Patient,
    Study,
    Series,
    Image,
}

impl Level {
    fn code(self) -> &'static str {
        match self {
            Self::Patient => "PATIENT",
            Self::Study => "STUDY",
            Self::Series => "SERIES",
            Self::Image => "IMAGE",
        }
    }

    /// The attribute that tells the objects of this level apart.
    pub fn unique_key(self) -> Tag {
        match self {
            Self::Patient => tags::PATIENT_ID,
            Self::Study => tags::STUDY_INSTANCE_UID,
            Self::Series => tags::SERIES_INSTANCE_UID,
            Self::Image => tags::SOP_INSTANCE_UID,
        }
    }

    /// The unique keys to find a single object with: its own, and those of the levels
    /// above, as far as the query has them.
    pub fn unique_keys(self) -> &'static [Tag] {
        match self {
            Self::Patient => &[tags::PATIENT_ID],
            Self::Study => &[tags::STUDY_INSTANCE_UID],
            Self::Series => &[tags::STUDY_INSTANCE_UID, tags::SERIES_INSTANCE_UID],
            Self::Image => &[
                tags::STUDY_INSTANCE_UID,
                tags::SERIES_INSTANCE_UID,
                tags::SOP_INSTANCE_UID,
            ],
        }
    }

    /// What every query of this level asks for, and every answer is checked for.
    fn attributes(self) -> &'static [Tag] {
        match self {
            Self::Patient => &[
                tags::QUERY_RETRIEVE_LEVEL,
                tags::PATIENT_NAME,
                tags::PATIENT_ID,
                tags::PATIENT_BIRTH_DATE,
                tags::PATIENT_SEX,
            ],
            Self::Study => &[
                tags::QUERY_RETRIEVE_LEVEL,
                tags::STUDY_INSTANCE_UID,
                tags::STUDY_DATE,
                tags::STUDY_TIME,
                tags::STUDY_ID,
                tags::STUDY_DESCRIPTION,
                tags::ACCESSION_NUMBER,
                tags::PATIENT_NAME,
                tags::PATIENT_ID,
                tags::PATIENT_BIRTH_DATE,
                tags::PATIENT_SEX,
                tags::MODALITIES_IN_STUDY,
                tags::NUMBER_OF_STUDY_RELATED_SERIES,
                tags::NUMBER_OF_STUDY_RELATED_INSTANCES,
            ],
            Self::Series => &[
                tags::QUERY_RETRIEVE_LEVEL,
                tags::STUDY_INSTANCE_UID,
                tags::SERIES_INSTANCE_UID,
                tags::SERIES_NUMBER,
                tags::SERIES_DESCRIPTION,
                tags::MODALITY,
                tags::NUMBER_OF_SERIES_RELATED_INSTANCES,
            ],
            Self::Image => &[
                tags::QUERY_RETRIEVE_LEVEL,
                tags::STUDY_INSTANCE_UID,
                tags::SERIES_INSTANCE_UID,
                tags::SOP_INSTANCE_UID,
                tags::SOP_CLASS_UID,
                tags::INSTANCE_NUMBER,
            ],
        }
    }
}

pub struct Query {
    /// What it looks for, without patient names and IDs.
    pub name: String,
    pub level: Level,
    /// The attributes to match, and the values to match them with.
    pub keys: Vec<(Tag, String)>,
    /// The character set of the keys, if they aren't ASCII.
    pub charset: Option<&'static str>,
}

impl Query {
    /// The dataset to ask with. `attributes` are those that should be in the answers.
    pub fn identifier(&self, attributes: &[Tag]) -> InMemDicomObject {
        let element =
            |tag, value: &str| DataElement::new(tag, vr(tag), PrimitiveValue::from(value));
        // Empty values ask for an attribute without matching it. Of a tag that comes
        // twice, the last one counts.
        InMemDicomObject::from_element_iter(
            attributes
                .iter()
                .map(|&tag| element(tag, ""))
                .chain(self.keys.iter().map(|(tag, value)| element(*tag, value)))
                .chain([element(tags::QUERY_RETRIEVE_LEVEL, self.level.code())])
                .chain(
                    self.charset
                        .map(|charset| element(tags::SPECIFIC_CHARACTER_SET, charset)),
                ),
        )
    }
}

pub struct Answers {
    pub answers: Vec<InMemDicomObject>,
    /// How many of them came with status 0xFF00, which says that the PACS supports every
    /// key of the query. The others came with 0xFF01.
    pub full: usize,
    /// The status that the PACS ended with. Anything but 0 is a failure.
    pub status: u16,
}

pub fn find(pacs: &Pacs, query: &Query) -> Result<Answers, Error> {
    let sop_class = match query.level {
        Level::Patient => uids::PATIENT_ROOT_QUERY_RETRIEVE_INFORMATION_MODEL_FIND,
        _ => uids::STUDY_ROOT_QUERY_RETRIEVE_INFORMATION_MODEL_FIND,
    };
    let doing = format!("finding {}", query.name);
    associate(pacs, sop_class, |association| {
        let identifier = query.identifier(query.level.attributes());
        let request = Request {
            sop_class,
            transfer_syntax: &IMPLICIT_VR_LITTLE_ENDIAN,
            command_field: 0x0020, // C-FIND-RQ
            command: &[],
            dataset: &identifier,
        };
        association.send(&request, &doing)?;
        let (mut answers, mut full) = (Vec::new(), 0);
        loop {
            let reply = association.receive(&doing)?;
            match (reply.status, reply.dataset) {
                // Pending.
                (status @ (0xFF00 | 0xFF01), Some(answer)) => {
                    answers.push(answer);
                    full += usize::from(status == 0xFF00);
                }
                (0xFF00 | 0xFF01, None) => {
                    return ProtocolSnafu {
                        called_ae: &pacs.called_ae,
                        doing,
                        problem: "it promised an answer, but sent none",
                    }
                    .fail();
                }
                (status, _) => {
                    return Ok(Answers {
                        answers,
                        full,
                        status,
                    });
                }
            }
        }
    })
}

/// A patient, study, series or image, with what the PACS should say about it.
#[derive(Debug, Clone)]
pub struct Object {
    pub name: Name,
    pub attributes: BTreeMap<Tag, String>,
}

/// Identifies a patient, study, series or image without saying who the patient is, such as
/// "study 2.25.1".
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Name {
    pub level: Level,
    /// For a patient, that of one of their studies. `None` if we don't know the patient.
    pub uid: Option<String>,
    /// Which real image it is or belongs to, if any.
    pub kind: Option<&'static str>,
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let what = match self.level {
            Level::Patient => "the patient of study",
            Level::Study => "study",
            Level::Series => "series",
            Level::Image => "image",
        };
        match &self.uid {
            Some(uid) => write!(f, "{what} {uid}")?,
            None => write!(f, "a patient that wasn't asked for")?,
        }
        self.kind.map_or(Ok(()), |kind| write!(f, " ({kind})"))
    }
}

/// The objects of a level that the images belong to.
pub fn objects<'a>(level: Level, images: impl IntoIterator<Item = &'a Image>) -> Vec<Object> {
    let value = |image: &Image, tag| text(&image.dataset, tag).unwrap_or_default();
    let mut groups = BTreeMap::<_, Vec<&Image>>::new();
    for image in images {
        let key = value(image, level.unique_key());
        groups.entry(key).or_default().push(image);
    }
    groups
        .into_iter()
        .map(|(unique_key, images)| {
            let distinct =
                |tag| -> BTreeSet<_> { images.iter().map(|image| value(image, tag)).collect() };
            let attribute = |tag| match tag {
                tags::QUERY_RETRIEVE_LEVEL => level.code().to_owned(),
                tags::MODALITIES_IN_STUDY => Vec::from_iter(distinct(tags::MODALITY)).join("\\"),
                tags::NUMBER_OF_STUDY_RELATED_SERIES => {
                    distinct(tags::SERIES_INSTANCE_UID).len().to_string()
                }
                tags::NUMBER_OF_STUDY_RELATED_INSTANCES
                | tags::NUMBER_OF_SERIES_RELATED_INSTANCES => images.len().to_string(),
                // The same in all of them.
                tag => value(images[0], tag),
            };
            Object {
                name: Name {
                    level,
                    uid: Some(match level {
                        Level::Patient => value(images[0], tags::STUDY_INSTANCE_UID),
                        Level::Study | Level::Series | Level::Image => unique_key,
                    }),
                    kind: images[0].kind,
                },
                attributes: level
                    .attributes()
                    .iter()
                    .map(|&tag| (tag, attribute(tag)))
                    .collect(),
            }
        })
        .collect()
}

/// Whether a PACS should return an object for these keys (DICOM PS3.4, C.2.2.2).
/// `unknown_matches` is for an object that has no value to match a key with.
pub fn matches(keys: &[(Tag, String)], object: &Object, unknown_matches: bool) -> bool {
    keys.iter().all(|(tag, key)| {
        let Some(value) = object.attributes.get(tag) else {
            return false;
        };
        if value.is_empty() {
            return unknown_matches;
        }
        match vr(*tag) {
            VR::DA => match key.split_once('-') {
                // Dates sort like text. Both ends are included.
                Some((from, to)) => {
                    from <= value.as_str() && (to.is_empty() || value.as_str() <= to)
                }
                None => key == value,
            },
            _ if *tag == tags::MODALITIES_IN_STUDY => value.split('\\').any(|one| one == key),
            VR::UI => key == value,
            _ => matches_wildcard(key, value),
        }
    })
}

/// `*` stands for any text, even none.
fn matches_wildcard(pattern: &str, value: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == value,
        Some((start, rest)) => value.strip_prefix(start).is_some_and(|value| {
            value
                .char_indices()
                .map(|(at, _)| at)
                .chain([value.len()])
                .any(|at| matches_wildcard(rest, &value[at..]))
        }),
    }
}

pub fn vr(tag: Tag) -> VR {
    StandardDataDictionary
        .by_tag(tag)
        .map_or(VR::UN, |entry| entry.vr().relaxed())
}

/// The name of an attribute, such as "StudyDate".
pub fn attribute_name(tag: Tag) -> String {
    StandardDataDictionary
        .by_tag(tag)
        .map_or_else(|| tag.to_string(), |entry| entry.alias().to_owned())
}

/// Whether an attribute is about the patient, or names any other person. Such values
/// never go in the output. An attribute that isn't in the standard could be about anything.
pub fn is_private(tag: Tag) -> bool {
    // The second one is for clinical trials, where patients have another ID.
    matches!(tag.group(), 0x0010 | 0x0012) || matches!(vr(tag), VR::PN | VR::UN)
}
