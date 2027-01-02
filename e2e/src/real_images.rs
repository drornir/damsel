//! Real images from public collections, as listed in `real-images.txt`.
//!
//! They are sent as they are, in their own transfer syntax, except for the UIDs and
//! patient IDs, which are fresh in every run like those of the fake images.

use std::collections::BTreeMap;

use dicom_core::{
    DataDictionary, DataElement, PrimitiveValue, VR,
    dictionary::VirtualVr,
    header::Header,
    value::{DicomValueType, ValueType},
};
use dicom_dictionary_std::{StandardDataDictionary, tags};
use dicom_encoding::{TransferSyntax, TransferSyntaxIndex};
use dicom_object::{FileMetaTable, InMemDicomObject};
use dicom_transfer_syntax_registry::TransferSyntaxRegistry;
use snafu::{OptionExt, ResultExt, ensure};

use crate::{
    charset::{self, text},
    download,
    error::{Error, NotLosslessSnafu, ReadFileSnafu, ReadMetaSnafu, TransferSyntaxSnafu},
    known_set::{Image, new_uid},
};

pub struct RealImage {
    pub kind: &'static str,
    pub transfer_syntax: &'static TransferSyntax,
    pub dataset: InMemDicomObject,
}

/// Reads them from the cache, or downloads them.
pub fn load() -> Result<Vec<RealImage>, Error> {
    let files = download::parse(download::LIST)?;
    let contents = download::fetch(&files, &download::cache_dir()?)?;
    files
        .iter()
        .zip(contents)
        .map(|(file, content)| decode(file.kind, &file.name(), &content))
        .collect()
}

/// Decodes a DICOM file, and makes sure that encoding it again gives the same bytes.
pub fn decode(kind: &'static str, name: &str, file: &[u8]) -> Result<RealImage, Error> {
    // The file starts with a preamble that means nothing.
    let mut rest = file.get(128..).unwrap_or_default();
    let meta = FileMetaTable::from_reader(&mut rest).context(ReadMetaSnafu { name })?;
    let uid = meta.transfer_syntax();
    let transfer_syntax = TransferSyntaxRegistry
        .get(uid)
        .context(TransferSyntaxSnafu { name, uid })?;
    let mut dataset = InMemDicomObject::read_dataset_with_ts(rest, transfer_syntax)
        .context(ReadFileSnafu { name })?;

    let is_same = |dataset: &InMemDicomObject| {
        let doing = format!("checking {name}");
        Ok(charset::encode(dataset, transfer_syntax, &doing)? == rest)
    };
    if !is_same(&dataset)? {
        restore_unsigned(&mut dataset);
        ensure!(is_same(&dataset)?, NotLosslessSnafu { name });
    }
    Ok(RealImage {
        kind,
        transfer_syntax,
        dataset,
    })
}

/// Some attributes are signed if the pixels are. Many files call them unsigned even
/// then, and dicom-rs quietly corrects that. This undoes it.
fn restore_unsigned(dataset: &mut InMemDicomObject) {
    let signed: Vec<_> = dataset
        .iter()
        .filter(|element| element.vr() == VR::SS)
        .map(Header::tag)
        .filter(|&tag| {
            let entry = StandardDataDictionary.by_tag(tag);
            entry.is_some_and(|entry| entry.vr == VirtualVr::Xs)
        })
        .collect();
    for tag in signed {
        if let Some(element) = dataset.take(tag) {
            dataset.put(DataElement::new(tag, VR::US, element.into_value()));
        }
    }
}

/// Turns the originals into the images to send, with fresh UIDs, and with patient IDs
/// that start with `patient_ids`.
pub fn freshen(originals: Vec<RealImage>, patient_ids: &str) -> Vec<Image> {
    let mut uids = BTreeMap::new();
    let mut patients = BTreeMap::new();
    for RealImage { dataset, .. } in &originals {
        for tag in [
            tags::STUDY_INSTANCE_UID,
            tags::SERIES_INSTANCE_UID,
            tags::SOP_INSTANCE_UID,
            tags::FRAME_OF_REFERENCE_UID,
        ] {
            if let Some(uid) = text(dataset, tag) {
                uids.entry(uid).or_insert_with(new_uid);
            }
        }
        let number = patients.len() + 1;
        patients
            .entry(text(dataset, tags::PATIENT_ID))
            .or_insert_with(|| format!("{patient_ids}R{number}"));
    }
    originals
        .into_iter()
        .map(|mut original| {
            let dataset = &mut original.dataset;
            let patient_id = patients[&text(dataset, tags::PATIENT_ID)].as_str();
            dataset.put(DataElement::new(
                tags::PATIENT_ID,
                VR::LO,
                PrimitiveValue::from(patient_id),
            ));
            replace_uids(dataset, &uids);
            Image::from(original)
        })
        .collect()
}

/// Replaces UIDs wherever they are, so that references within the set still hold.
fn replace_uids(dataset: &mut InMemDicomObject, new: &BTreeMap<String, String>) {
    let elements: Vec<_> = dataset
        .iter()
        .filter(|element| match element.value().value_type() {
            ValueType::DataSetSequence => true,
            _ => {
                element.vr() == VR::UI
                    && text(dataset, element.tag())
                        .is_some_and(|uids| uids.split('\\').any(|uid| new.contains_key(uid)))
            }
        })
        .map(Header::tag)
        .collect();
    for tag in elements {
        let uids = text(dataset, tag).unwrap_or_default();
        let uids: Vec<_> = uids
            .split('\\')
            .map(|uid| new.get(uid).map_or(uid, String::as_str))
            .collect();
        dataset.update_value(tag, |value| match value.items_mut() {
            Some(items) => items.iter_mut().for_each(|item| replace_uids(item, new)),
            None => *value = PrimitiveValue::from(uids.join("\\")).into(),
        });
    }
}
