//! The images we send: a few fake patients with several studies and series each, and
//! real images. They are the same every time, except for their UIDs and patient IDs,
//! and the accession numbers of the fake ones.

use std::fmt;

use dicom_core::{DataElement, PrimitiveValue, VR};
use dicom_dictionary_std::{tags, uids};
use dicom_encoding::TransferSyntax;
use dicom_object::InMemDicomObject;
use uuid::Uuid;

use crate::{
    charset::{self, text as text_of},
    find::{Level, Name},
    real_images::{RealImage, freshen},
    store::is_warning,
};

/// Of the fake images.
pub const SOP_CLASS: &str = uids::SECONDARY_CAPTURE_IMAGE_STORAGE;

/// Width and height in pixels.
const SIZE: u8 = 64;

pub struct KnownSet {
    /// A wildcard that matches the patients of this run and no others, so that a PACS
    /// may hold other data.
    pub patient_ids: String,
    pub images: Vec<Image>,
}

#[derive(Clone)]
pub struct Image {
    pub instance_uid: String,
    pub sop_class: String,
    pub dataset: InMemDicomObject,
    /// The one to send it in.
    pub transfer_syntax: &'static TransferSyntax,
    /// What kind of real image it is, if it is one.
    pub kind: Option<&'static str>,
    /// Whether the PACS turned down the SOP class or the transfer syntax when we wanted
    /// to store the image, so that it wasn't sent.
    pub is_turned_down: bool,
    /// The status that the PACS replied with when we stored the image.
    pub reply: Option<u16>,
}

impl Image {
    pub fn name(&self) -> Name {
        Name {
            level: Level::Image,
            uid: Some(self.instance_uid.clone()),
            kind: self.kind,
        }
    }

    /// Whether the PACS said that it stored the image, possibly with a warning.
    pub fn is_confirmed(&self) -> bool {
        self.reply.is_some_and(is_confirmed)
    }
}

/// Whether a reply means that the PACS stored the image, possibly with a warning.
pub fn is_confirmed(status: u16) -> bool {
    status == 0 || is_warning(status)
}

impl fmt::Display for Image {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.name().fmt(f)
    }
}

struct Patient {
    /// Says "fake" in the patient's own language.
    name: &'static str,
    birth_date: &'static str,
    sex: &'static str,
    charset: Option<&'static str>,
    chest: &'static str,
}

const PATIENTS: [Patient; 5] = [
    Patient {
        name: "FAKE^ALICE",
        birth_date: "19700101",
        sex: "F",
        charset: None,
        chest: "CHEST",
    },
    Patient {
        name: "בדוי^אברהם",
        birth_date: "19480514",
        sex: "M",
        charset: Some(charset::HEBREW),
        chest: "חזה",
    },
    Patient {
        name: "בדויה^שרה",
        birth_date: "20000229",
        sex: "F",
        charset: Some(charset::UTF_8),
        chest: "חזה",
    },
    Patient {
        name: "KAKUU^TAROU=架空^太郎=かくう^たろう",
        birth_date: "19640810",
        sex: "M",
        charset: Some(charset::JAPANESE),
        chest: "胸部",
    },
    Patient {
        name: "KAKUU^HANAKO=架空^花子=かくう^はなこ",
        birth_date: "19991231",
        sex: "F",
        charset: Some(charset::UTF_8),
        chest: "胸部",
    },
];

struct Study {
    date: &'static str,
    time: &'static str,
    description: &'static str,
    /// The modality and the number of images of each series.
    series: &'static [(&'static str, usize)],
}

/// Every patient has all of these.
const STUDIES: [Study; 3] = [
    Study {
        date: "20190314",
        time: "093000",
        description: "CT",
        series: &[("CT", 3), ("CT", 2)],
    },
    Study {
        date: "20211130",
        time: "000000",
        description: "MR",
        series: &[("MR", 2), ("MR", 1), ("MR", 3)],
    },
    Study {
        date: "20240229",
        time: "235959",
        description: "PET/CT",
        series: &[("CT", 2), ("PT", 2)],
    },
];

impl KnownSet {
    /// Every run needs fresh UIDs: a PACS may reply success to an image it has already
    /// seen, and ignore the new one. It may also refuse a patient ID that it knows
    /// under another name, so those are fresh too.
    pub fn new() -> Self {
        let run = &Uuid::new_v4().simple().to_string().to_uppercase()[..8];
        let mut images = Vec::new();
        let mut studies = 0;
        let mut first_pixel = 0;
        for (patient_number, patient) in (1..).zip(&PATIENTS) {
            for (study_id, study) in (1..).zip(&STUDIES) {
                studies += 1;
                let mut study_elements = vec![
                    text(tags::PATIENT_NAME, VR::PN, patient.name),
                    text(
                        tags::PATIENT_ID,
                        VR::LO,
                        &format!("FAKE-{run}-{patient_number}"),
                    ),
                    text(tags::PATIENT_BIRTH_DATE, VR::DA, patient.birth_date),
                    text(tags::PATIENT_SEX, VR::CS, patient.sex),
                    text(tags::STUDY_INSTANCE_UID, VR::UI, &new_uid()),
                    text(tags::STUDY_DATE, VR::DA, study.date),
                    text(tags::STUDY_TIME, VR::TM, study.time),
                    text(tags::STUDY_ID, VR::SH, &study_id.to_string()),
                    text(
                        tags::STUDY_DESCRIPTION,
                        VR::LO,
                        &format!("{} {}", study.description, patient.chest),
                    ),
                    text(tags::ACCESSION_NUMBER, VR::SH, &format!("{run}-{studies}")),
                    text(tags::REFERRING_PHYSICIAN_NAME, VR::PN, ""),
                ];
                if let Some(charset) = patient.charset {
                    study_elements.push(text(tags::SPECIFIC_CHARACTER_SET, VR::CS, charset));
                }
                for (series_number, &(modality, size)) in (1..).zip(study.series) {
                    let series_elements = [
                        text(tags::SERIES_INSTANCE_UID, VR::UI, &new_uid()),
                        text(tags::SERIES_NUMBER, VR::IS, &series_number.to_string()),
                        text(
                            tags::SERIES_DESCRIPTION,
                            VR::LO,
                            &format!("{modality} {} {series_number}", patient.chest),
                        ),
                        text(tags::MODALITY, VR::CS, modality),
                    ];
                    images.extend((1..=size).map(|instance_number| {
                        first_pixel += 1;
                        Image::new(
                            new_uid(),
                            instance_number,
                            study_elements.iter().chain(&series_elements).cloned(),
                            gradient(first_pixel),
                        )
                    }));
                }
            }
        }
        Self {
            patient_ids: format!("FAKE-{run}-*"),
            images,
        }
    }

    pub fn add_real(&mut self, originals: Vec<RealImage>) {
        let prefix = self.patient_ids.trim_end_matches('*');
        self.images.extend(freshen(originals, prefix));
    }
}

impl From<RealImage> for Image {
    fn from(image: RealImage) -> Self {
        let uid = |tag| text_of(&image.dataset, tag).unwrap_or_default();
        Self {
            instance_uid: uid(tags::SOP_INSTANCE_UID),
            sop_class: uid(tags::SOP_CLASS_UID),
            transfer_syntax: image.transfer_syntax,
            kind: Some(image.kind),
            is_turned_down: false,
            reply: None,
            dataset: image.dataset,
        }
    }
}

pub type Element = DataElement<InMemDicomObject>;

/// Of a square grayscale image.
pub struct Pixels {
    /// Width and height in pixels.
    pub size: u16,
    /// Of one pixel.
    pub bits: u16,
    pub bytes: Vec<u8>,
}

impl Image {
    pub fn new(
        instance_uid: String,
        instance_number: usize,
        study_and_series: impl Iterator<Item = Element>,
        pixels: Pixels,
    ) -> Self {
        let number = |tag, value: u16| DataElement::new(tag, VR::US, PrimitiveValue::from(value));
        let dataset = InMemDicomObject::from_element_iter(study_and_series.chain([
            text(tags::CONVERSION_TYPE, VR::CS, "SYN"),
            text(tags::SOP_CLASS_UID, VR::UI, SOP_CLASS),
            text(tags::SOP_INSTANCE_UID, VR::UI, &instance_uid),
            text(tags::INSTANCE_NUMBER, VR::IS, &instance_number.to_string()),
            text(tags::PATIENT_ORIENTATION, VR::CS, ""),
            number(tags::SAMPLES_PER_PIXEL, 1),
            text(tags::PHOTOMETRIC_INTERPRETATION, VR::CS, "MONOCHROME2"),
            number(tags::ROWS, pixels.size),
            number(tags::COLUMNS, pixels.size),
            number(tags::BITS_ALLOCATED, pixels.bits),
            number(tags::BITS_STORED, pixels.bits),
            number(tags::HIGH_BIT, pixels.bits - 1),
            number(tags::PIXEL_REPRESENTATION, 0),
            DataElement::new(
                tags::PIXEL_DATA,
                VR::OW,
                PrimitiveValue::U8(pixels.bytes.into()),
            ),
        ]));
        Self {
            instance_uid,
            sop_class: SOP_CLASS.to_owned(),
            dataset,
            transfer_syntax: &charset::IMPLICIT_VR_LITTLE_ENDIAN,
            kind: None,
            is_turned_down: false,
            reply: None,
        }
    }
}

/// A gradient that is steeper downwards than sideways, so that a flipped, rotated
/// or shifted image looks different. Every image starts at another value, so that a PACS
/// can't mix up their pixels unnoticed.
fn gradient(first: u8) -> Pixels {
    let rows = 0..SIZE;
    Pixels {
        size: SIZE.into(),
        bits: 8,
        bytes: rows
            .flat_map(|row| (0..SIZE).map(move |column| row * 3 + column))
            .map(|pixel| pixel.wrapping_add(first))
            .collect(),
    }
}

pub fn text(tag: dicom_core::Tag, vr: VR, value: &str) -> Element {
    DataElement::new(tag, vr, PrimitiveValue::from(value))
}

/// A new UID, made from a random UUID as in DICOM PS3.5, B.2.
pub fn new_uid() -> String {
    format!("2.25.{}", Uuid::new_v4().as_u128())
}
