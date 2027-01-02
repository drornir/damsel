//! What a scanner sends in one go: a series of large images. Only the UIDs are kept, and
//! the images are made again when they are needed, so that a long run fits in memory.

use std::{collections::BTreeSet, fmt, slice};

use dicom_core::VR;
use dicom_dictionary_std::tags;
use dicom_object::InMemDicomObject;
use uuid::Uuid;

use crate::{
    compare::{Action, Difference, Doing, Finding, Problem},
    dimse::associate,
    error::Error,
    find::{Level, Name},
    known_set::{Element, Image, Pixels, SOP_CLASS, is_confirmed, new_uid, text},
    output::Output,
    pacs::Pacs,
    private::Private,
    queries::{presence, presence_of},
    receive::Receiver,
    results::Stage,
    retrieve,
    store::store_one,
};

/// Width and height in pixels, as in most CT images.
pub const SIZE: u16 = if cfg!(test) { 128 } else { 512 };

/// The number of bytes in the pixels of an image with this width and height.
pub fn image_bytes(size: u16) -> usize {
    usize::from(size) * usize::from(size) * 2
}

/// A series in a study of its own, of a patient of its own.
pub struct Scan {
    /// Of the patient, study and series.
    elements: Vec<Element>,
    images: Vec<Sent>,
    /// Width and height of the images in pixels.
    size: u16,
    /// Whether an earlier check found something wrong.
    is_wrong: bool,
}

struct Sent {
    instance_uid: String,
    /// The status that the PACS replied with.
    reply: Option<u16>,
}

impl Scan {
    pub fn new(size: u16) -> Self {
        let run = &Uuid::new_v4().simple().to_string().to_uppercase()[..12];
        Self {
            elements: vec![
                text(tags::PATIENT_NAME, VR::PN, "FAKE^SCAN"),
                text(tags::PATIENT_ID, VR::LO, &format!("FAKE-{run}")),
                text(tags::PATIENT_BIRTH_DATE, VR::DA, "19700101"),
                text(tags::PATIENT_SEX, VR::CS, "O"),
                text(tags::STUDY_INSTANCE_UID, VR::UI, &new_uid()),
                text(tags::STUDY_DATE, VR::DA, "20240229"),
                text(tags::STUDY_TIME, VR::TM, "235959"),
                text(tags::STUDY_ID, VR::SH, "1"),
                text(tags::ACCESSION_NUMBER, VR::SH, run),
                text(tags::REFERRING_PHYSICIAN_NAME, VR::PN, ""),
                text(tags::SERIES_INSTANCE_UID, VR::UI, &new_uid()),
                text(tags::SERIES_NUMBER, VR::IS, "1"),
                text(tags::MODALITY, VR::CS, "CT"),
            ],
            images: Vec::new(),
            size,
            is_wrong: false,
        }
    }

    /// Makes the next image to send.
    pub fn next_image(&mut self) -> Image {
        let sent = Sent {
            instance_uid: new_uid(),
            reply: None,
        };
        let image = self.image(self.images.len() + 1, &sent);
        self.images.push(sent);
        image
    }

    /// Keeps the reply to the last image.
    pub fn replied(&mut self, status: u16) {
        if let Some(last) = self.images.last_mut() {
            last.reply = Some(status);
        }
    }

    /// The last image, if the PACS never replied to it.
    pub fn unconfirmed(&self) -> Option<Image> {
        let last = self.images.last().filter(|sent| sent.reply.is_none())?;
        Some(self.image(self.images.len(), last))
    }

    /// The number of images.
    pub fn len(&self) -> usize {
        self.images.len()
    }

    pub fn replies(&self) -> impl Iterator<Item = u16> {
        self.images.iter().filter_map(|sent| sent.reply)
    }

    /// The number of confirmed images.
    pub fn confirmed(&self) -> usize {
        self.replies()
            .filter(|&status| is_confirmed(status))
            .count()
    }

    pub fn hide_patient(&self, private: &mut Private) {
        let elements = self.elements.iter().cloned();
        private.add_patient(&InMemDicomObject::from_element_iter(elements));
    }

    /// Everything that was sent, confirmed or not.
    fn images(&self) -> Vec<Image> {
        let images = (1..).zip(&self.images);
        images
            .map(|(number, sent)| self.image(number, sent))
            .collect()
    }

    fn image(&self, number: usize, sent: &Sent) -> Image {
        let uid = sent.instance_uid.clone();
        let pixels = Pixels {
            size: self.size,
            bits: 16,
            bytes: noise(&uid, image_bytes(self.size)),
        };
        let mut image = Image::new(uid, number, self.elements.iter().cloned(), pixels);
        image.reply = sent.reply;
        image
    }
}

/// Pixels that are different in every image and in every part of it, so that no block
/// can get lost or end up elsewhere without being noticed.
fn noise(instance_uid: &str, length: usize) -> Vec<u8> {
    let seed = instance_uid.bytes().fold(0_u64, |seed, byte| {
        seed.wrapping_mul(31).wrapping_add(byte.into())
    });
    let mut bytes = Vec::with_capacity(length);
    // SplitMix64. A plain loop, because iterators are slow in a debug build, and that shows
    // in the results of a load.
    let mut state = seed;
    while bytes.len() < length {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut number = state;
        number = (number ^ (number >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        number = (number ^ (number >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        bytes.extend_from_slice(&(number ^ (number >> 31)).to_le_bytes());
    }
    bytes.truncate(length);
    bytes
}

/// What became of the confirmed images.
#[derive(Debug, Default)]
pub struct Found {
    pub confirmed: usize,
    /// Those that the PACS doesn't send back, even when asked for that image alone.
    pub lost: BTreeSet<Name>,
    /// Those that came back different. An image that was never confirmed counts as well.
    pub changed: BTreeSet<Name>,
}

impl fmt::Display for Found {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "{} images confirmed, {} lost, {} changed",
            self.confirmed,
            self.lost.len(),
            self.changed.len()
        )
    }
}

/// Asks the PACS to send the scans back, and says how they are different from what was
/// sent, together with what was `wrong` before. Skips scans in which an earlier check found
/// something wrong.
pub fn check(
    pacs: &Pacs,
    receiver: &Receiver,
    scans: &mut [Scan],
    mut wrong: Vec<Difference>,
    output: &mut Output,
) -> Result<Found, Error> {
    let mut found = Found::default();
    let result = compare(
        pacs,
        receiver,
        scans,
        &mut found,
        &mut |finding| match finding {
            Finding::Wrong(difference) => wrong.push(difference),
            finding => output.found(finding),
        },
    );
    output.wrong(wrong);
    output.total.lost.extend(found.lost.iter().cloned());
    output.total.changed.extend(found.changed.iter().cloned());
    result.map(|()| found)
}

/// The PACS may have an image that it never confirmed, for example because it crashed
/// before it could reply. But if it sends that image, it has to be right: the UID stands
/// for what the scanner made and for nothing else, and nobody can tell that what comes
/// under it is only half of that.
fn compare(
    pacs: &Pacs,
    receiver: &Receiver,
    scans: &mut [Scan],
    found: &mut Found,
    report: &mut impl FnMut(Finding),
) -> Result<(), Error> {
    for scan in scans.iter_mut().filter(|scan| !scan.is_wrong) {
        let images = scan.images();
        found.confirmed += scan.confirmed();
        let mut report = |finding| {
            let Finding::Wrong(difference) = finding else {
                return report(finding);
            };
            scan.is_wrong = true;
            match &difference.problem {
                Problem::Missing { object } => {
                    found.lost.insert(object.clone());
                }
                Problem::Value { object, .. }
                | Problem::Attribute { object, .. }
                | Problem::Unreadable { object, .. } => {
                    found.changed.insert(object.clone());
                }
                _ => {}
            }
            report(Finding::Wrong(difference));
        };

        for query in presence_of(Level::Series, &images) {
            let mut left_out = Vec::new();
            retrieve::check(
                pacs,
                receiver,
                slice::from_ref(&query),
                images.iter(),
                &mut |finding| match finding {
                    Finding::Wrong(Difference {
                        problem: Problem::Missing { object },
                        ..
                    }) => left_out.push(object),
                    finding => report(finding),
                },
            )?;
            // One lost image can make the PACS give up on the whole series, so ask for
            // the others again, one by one.
            let left_out: Vec<_> = images
                .iter()
                .filter(|image| left_out.contains(&image.name()))
                .collect();
            let mut lost = 0;
            retrieve::check(
                pacs,
                receiver,
                &presence(left_out.iter().copied()),
                left_out.iter().copied(),
                &mut |finding| {
                    let is_lost = matches!(
                        finding,
                        Finding::Wrong(Difference {
                            problem: Problem::Missing { .. },
                            ..
                        })
                    );
                    lost += usize::from(is_lost);
                    report(finding);
                },
            )?;
            if left_out.len() > lost {
                report(Finding::Wrong(Difference {
                    doing: Doing {
                        action: Action::Moving,
                        what: query.name,
                    },
                    problem: Problem::LeftOut {
                        images: left_out.len() - lost,
                    },
                }));
            }
        }
    }
    Ok(())
}

/// How many images to send when nothing else is going on.
const FEW: usize = 3;

/// Sends a few images, which the PACS should confirm.
pub fn send_few(pacs: &Pacs, size: u16, output: &mut Output) -> Result<Scan, Error> {
    let mut scan = Scan::new(size);
    let mut wrong = Vec::new();
    let sent = associate(pacs, SOP_CLASS, |association| {
        for _ in 0..FEW {
            let image = scan.next_image();
            let status = store_one(association, &image, &mut |_| {})?;
            scan.replied(status);
            if !is_confirmed(status) {
                wrong.push(Difference::refused(&image, status, false));
            }
        }
        Ok(())
    });
    output.sent_scan(&scan);
    output.wrong(wrong);
    sent.map(|()| scan)
}

/// Checks that the PACS takes a few images and sends them back. Returns `None` if it
/// doesn't, as there is no point in making it harder then.
pub fn rehearse(
    pacs: &Pacs,
    receiver: &Receiver,
    size: u16,
    output: &mut Output,
) -> Result<Option<Scan>, Error> {
    output.stage(Stage::Rehearsal);
    let mut scan = send_few(pacs, size, output)?;
    check(
        pacs,
        receiver,
        slice::from_mut(&mut scan),
        Vec::new(),
        output,
    )?;
    if scan.is_wrong || scan.confirmed() < FEW {
        output.say("stopped here, because even a few images went wrong");
        return Ok(None);
    }
    Ok(Some(scan))
}
