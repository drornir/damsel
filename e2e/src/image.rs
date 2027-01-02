//! The image we send: synthetic, and the same every time except for its UIDs.

use dicom_core::{DataElement, PrimitiveValue, VR};
use dicom_dictionary_std::{tags, uids};
use dicom_object::InMemDicomObject;
use uuid::Uuid;

pub const SOP_CLASS: &str = uids::SECONDARY_CAPTURE_IMAGE_STORAGE;

/// Width and height in pixels.
const SIZE: u8 = 64;

pub struct Image {
    pub instance_uid: String,
    pub dataset: InMemDicomObject,
}

impl Image {
    /// Every image needs fresh UIDs: a PACS may reply success to one it has already
    /// seen, and ignore the new image.
    pub fn new() -> Self {
        let instance_uid = new_uid();
        let text = |tag, vr, value: &str| DataElement::new(tag, vr, PrimitiveValue::from(value));
        let number = |tag, value: u16| DataElement::new(tag, VR::US, PrimitiveValue::from(value));

        let dataset = InMemDicomObject::from_element_iter([
            // A PACS may refuse a patient ID it knows under another name, so the
            // patient never changes.
            text(tags::PATIENT_NAME, VR::PN, "FAKE^DAMSEL TEST"),
            text(tags::PATIENT_ID, VR::LO, "DAMSEL-E2E-FAKE"),
            text(tags::PATIENT_BIRTH_DATE, VR::DA, ""),
            text(tags::PATIENT_SEX, VR::CS, ""),
            text(tags::STUDY_INSTANCE_UID, VR::UI, &new_uid()),
            text(tags::STUDY_DATE, VR::DA, ""),
            text(tags::STUDY_TIME, VR::TM, ""),
            text(tags::STUDY_ID, VR::SH, ""),
            text(tags::ACCESSION_NUMBER, VR::SH, ""),
            text(tags::REFERRING_PHYSICIAN_NAME, VR::PN, ""),
            text(tags::SERIES_INSTANCE_UID, VR::UI, &new_uid()),
            text(tags::SERIES_NUMBER, VR::IS, "1"),
            text(tags::MODALITY, VR::CS, "OT"),
            text(tags::CONVERSION_TYPE, VR::CS, "SYN"),
            text(tags::SOP_CLASS_UID, VR::UI, SOP_CLASS),
            text(tags::SOP_INSTANCE_UID, VR::UI, &instance_uid),
            text(tags::INSTANCE_NUMBER, VR::IS, "1"),
            text(tags::PATIENT_ORIENTATION, VR::CS, ""),
            number(tags::SAMPLES_PER_PIXEL, 1),
            text(tags::PHOTOMETRIC_INTERPRETATION, VR::CS, "MONOCHROME2"),
            number(tags::ROWS, SIZE.into()),
            number(tags::COLUMNS, SIZE.into()),
            number(tags::BITS_ALLOCATED, 8),
            number(tags::BITS_STORED, 8),
            number(tags::HIGH_BIT, 7),
            number(tags::PIXEL_REPRESENTATION, 0),
            DataElement::new(
                tags::PIXEL_DATA,
                VR::OW,
                PrimitiveValue::U8(pixels().collect()),
            ),
        ]);

        Self {
            instance_uid,
            dataset,
        }
    }
}

/// A gradient that is steeper downwards than sideways, so that a flipped, rotated
/// or shifted image looks different.
fn pixels() -> impl Iterator<Item = u8> {
    (0..SIZE).flat_map(|row| (0..SIZE).map(move |column| row * 3 + column))
}

/// A new UID, made from a random UUID as in DICOM PS3.5, B.2.
fn new_uid() -> String {
    format!("2.25.{}", Uuid::new_v4().as_u128())
}
