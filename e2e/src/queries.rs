//! The queries that are checked.

use dicom_core::Tag;
use dicom_dictionary_std::tags;

use crate::{
    charset::{HEBREW, JAPANESE, UTF_8},
    find::{Level, Object, Query, attribute_name, objects},
    known_set::{Image, KnownSet, new_uid},
};

/// One for every image, by its UID.
pub fn presence<'a>(images: impl IntoIterator<Item = &'a Image>) -> Vec<Query> {
    presence_of(Level::Image, images)
}

/// One for every study, series or image that the images belong to.
pub fn presence_of<'a>(level: Level, images: impl IntoIterator<Item = &'a Image>) -> Vec<Query> {
    objects(level, images).iter().map(one).collect()
}

fn unknown_study() -> Query {
    query(
        "a study with an unknown UID".to_owned(),
        Level::Study,
        vec![(tags::STUDY_INSTANCE_UID, new_uid())],
    )
}

/// Images to move: all of them by study, and some again by series and by image.
pub fn moves<'a>(images: impl Iterator<Item = &'a Image> + Clone) -> Vec<Query> {
    let some = images.clone().step_by(7);
    let mut queries = presence_of(Level::Study, images);
    queries.extend(presence_of(Level::Series, some.clone()));
    queries.extend(presence_of(Level::Image, some));
    queries.push(unknown_study());
    queries
}

/// Names to look for, what they are in the output, and the character set to ask in.
/// The Hebrew and Japanese ones match patients in two character sets.
const NAMES: [(&str, &str, Option<&str>); 7] = [
    ("FAKE^*", "an ASCII name", None),
    ("KAKUU^*", "the Latin part of a Japanese name", None),
    ("בדוי*", "a Hebrew name, asking in UTF-8", Some(UTF_8)),
    ("בדוי*", "a Hebrew name, asking in ISO 8859-8", Some(HEBREW)),
    ("*=架空^*", "a Japanese name, asking in UTF-8", Some(UTF_8)),
    (
        "*=架空^*",
        "a Japanese name, asking in ISO 2022",
        Some(JAPANESE),
    ),
    ("NOBODY^*", "a name that nobody has", None),
];

const STUDY_KEYS: [(Tag, &str); 10] = [
    (tags::STUDY_DATE, "20211130"),
    // Both ends are the dates of studies.
    (tags::STUDY_DATE, "20190314-20211130"),
    (tags::STUDY_DATE, "20211201-"),
    (tags::STUDY_DATE, "-20211129"),
    (tags::STUDY_DATE, "20220101-20221231"), // none
    (tags::STUDY_ID, "2"),
    (tags::MODALITIES_IN_STUDY, "CT"),
    (tags::MODALITIES_IN_STUDY, "PT"),
    (tags::MODALITIES_IN_STUDY, "US"), // only real images
    (tags::MODALITIES_IN_STUDY, "XA"), // none
];

/// Queries about the confirmed images of the set.
pub fn all(set: &KnownSet) -> Vec<Query> {
    let objects = |level| {
        let confirmed = set.images.iter().filter(|image| image.is_confirmed());
        objects(level, confirmed)
    };
    let patients = objects(Level::Patient);
    let studies = objects(Level::Study);
    let series = objects(Level::Series);
    let images = objects(Level::Image);

    // Queries that aren't about a given patient, study or series also ask for this, to
    // leave out whatever else the PACS holds.
    let ours = (tags::PATIENT_ID, set.patient_ids.clone());
    let mut queries = vec![query(
        "all patients of this run".to_owned(),
        Level::Patient,
        vec![ours.clone()],
    )];
    for (name, description, charset) in NAMES {
        for (level, what) in [(Level::Patient, "patients"), (Level::Study, "studies")] {
            let keys = vec![ours.clone(), (tags::PATIENT_NAME, name.to_owned())];
            queries.push(Query {
                charset,
                ..query(format!("{what} by {description}"), level, keys)
            });
        }
    }
    for (tag, value) in STUDY_KEYS {
        queries.push(query(
            format!("studies with {} {value}", attribute_name(tag)),
            Level::Study,
            vec![ours.clone(), (tag, value.to_owned())],
        ));
    }

    for patient in &patients {
        queries.push(within(patient, "all studies", Level::Study, None));
    }
    for study in &studies {
        queries.push(within(study, "all series", Level::Series, None));
        for modality in ["CT", "US"] {
            queries.push(within(
                study,
                &format!("{modality} series"),
                Level::Series,
                Some((tags::MODALITY, modality.to_owned())),
            ));
        }
    }
    for series in &series {
        queries.push(within(series, "all images", Level::Image, None));
        queries.push(within(
            series,
            "image number 2",
            Level::Image,
            Some((tags::INSTANCE_NUMBER, "2".to_owned())),
        ));
    }
    queries.extend(
        [&patients, &studies, &series, &images]
            .into_iter()
            .flatten()
            .map(one),
    );

    queries.push(unknown_study());
    for (parents, what, level) in [
        (&studies, "a series with an unknown UID", Level::Series),
        (&series, "an image with an unknown UID", Level::Image),
    ] {
        if let Some(parent) = parents.first() {
            let unknown = (level.unique_key(), new_uid());
            queries.push(within(parent, what, level, Some(unknown)));
        }
    }
    queries
}

/// Finds a single object by the unique keys of its level and those above.
fn one(object: &Object) -> Query {
    query(
        object.name.to_string(),
        object.name.level,
        unique_keys(object),
    )
}

/// Finds what is in a patient, study or series.
fn within(parent: &Object, what: &str, level: Level, key: Option<(Tag, String)>) -> Query {
    let mut keys = unique_keys(parent);
    keys.extend(key);
    query(format!("{what} of {}", parent.name), level, keys)
}

fn unique_keys(object: &Object) -> Vec<(Tag, String)> {
    let keys = object.name.level.unique_keys().iter();
    keys.map(|&tag| (tag, object.attributes[&tag].clone()))
        .collect()
}

fn query(name: String, level: Level, keys: Vec<(Tag, String)>) -> Query {
    Query {
        name,
        level,
        keys,
        charset: None,
    }
}
