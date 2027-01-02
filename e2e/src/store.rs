//! Sends images with C-STORE, and records what the PACS replied.

use std::collections::{BTreeMap, BTreeSet};

use dicom_core::dictionary::UidDictionary;
use dicom_dictionary_std::{StandardSopClassDictionary, tags, uids};

use crate::{
    dimse::{Association, Request, associate_for},
    error::Error,
    known_set::Image,
    pacs::Pacs,
};

/// Sends the images one after the other, except for those that the PACS turns down. If
/// the association fails halfway, the images keep the replies received until then.
pub fn store(pacs: &Pacs, images: &mut [Image]) -> Result<(), Error> {
    let contexts: BTreeSet<(String, &str)> = images
        .iter()
        .flat_map(|image| {
            // The sender has to offer the default transfer syntax for every SOP class
            // (DICOM PS3.5, 10.1), even if it has nothing to send in it.
            [image.transfer_syntax.uid(), uids::IMPLICIT_VR_LITTLE_ENDIAN]
                .map(|transfer_syntax| (image.sop_class.clone(), transfer_syntax))
        })
        .collect();
    let contexts: Vec<_> = contexts
        .iter()
        .map(|(sop_class, transfer_syntax)| (sop_class.as_str(), *transfer_syntax))
        .collect();
    associate_for(pacs, &contexts, |association| {
        for image in images {
            if !association.accepts(&image.sop_class, image.transfer_syntax.uid()) {
                image.is_turned_down = true;
                continue;
            }
            image.reply = Some(store_one(association, image, &mut |_| {})?);
        }
        Ok(())
    })
}

/// Sends an image, and returns the status that the PACS replied with. Calls `progress`
/// with the percentage of the image that was sent.
pub fn store_one(
    association: &mut Association,
    image: &Image,
    progress: &mut dyn FnMut(usize),
) -> Result<u16, Error> {
    let doing = format!("storing {image}");
    let request = Request {
        sop_class: &image.sop_class,
        transfer_syntax: image.transfer_syntax,
        command_field: 0x0001, // C-STORE-RQ
        command: &[(tags::AFFECTED_SOP_INSTANCE_UID, &image.instance_uid)],
        dataset: &image.dataset,
    };
    association.send_watched(&request, &doing, progress)?;
    Ok(association.receive(&doing)?.status)
}

/// The SOP classes and transfer syntaxes that the PACS turned down, and the number of
/// images in each. That isn't wrong: no PACS has to take every SOP class, and none has
/// to take any transfer syntax but the default one (DICOM PS3.5, 10.1). It's up to the
/// sender to convert the images, which we don't.
pub fn turned_down(images: &[Image]) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for image in images.iter().filter(|image| image.is_turned_down) {
        let sop_class = StandardSopClassDictionary
            .by_uid(&image.sop_class)
            .map_or(image.sop_class.as_str(), |entry| entry.name);
        let what = format!("{sop_class} in {}", image.transfer_syntax.name());
        *counts.entry(what).or_default() += 1;
    }
    counts
}

/// A warning means that the PACS stored the image, but changed it or found fault with
/// it (DICOM PS3.7, annex C).
pub fn is_warning(status: u16) -> bool {
    matches!(status, 0x0001 | 0x0107 | 0x0116 | 0xB000..=0xBFFF)
}
