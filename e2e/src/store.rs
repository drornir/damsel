//! Sends images with C-STORE, and records what the PACS replied.

use dicom_dictionary_std::tags;

use crate::{
    dimse::associate,
    error::Error,
    known_set::{Image, SOP_CLASS},
    pacs::Pacs,
};

/// Sends the images one after the other. If the association fails halfway, the images
/// keep the replies received until then.
pub fn store(pacs: &Pacs, images: &mut [Image]) -> Result<(), Error> {
    associate(pacs, SOP_CLASS, |association| {
        for image in images {
            let doing = format!("storing image {}", image.instance_uid);
            association.send(
                0x0001, // C-STORE-RQ
                &[(tags::AFFECTED_SOP_INSTANCE_UID, &image.instance_uid)],
                &image.dataset,
                &doing,
            )?;
            image.reply = Some(association.receive(&doing)?.status);
        }
        Ok(())
    })
}

/// A warning means that the PACS stored the image, but changed it or found fault with
/// it (DICOM PS3.7, annex C).
pub fn is_warning(status: u16) -> bool {
    matches!(status, 0x0001 | 0x0107 | 0x0116 | 0xB000..=0xBFFF)
}
