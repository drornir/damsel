//! Asks the PACS for images with C-MOVE, and compares what arrives with what was sent.

use std::{collections::BTreeSet, time::Instant};

use dicom_core::{DicomValue as Value, Tag, VR, header::Header};
use dicom_dictionary_std::{tags, uids};
use dicom_object::{InMemDicomObject, mem::InMemElement};

use crate::{
    TIMEOUT,
    charset::{IMPLICIT_VR_LITTLE_ENDIAN, text, trimmed},
    compare::{Counts, Difference, Problem},
    dimse::{Command, Request, associate},
    error::{Error, NeverConnectedSnafu, StalledSnafu},
    find::{Level, Query},
    known_set::Image,
    pacs::Pacs,
    receive::{Arrived, Receiver},
};

/// How the PACS ended a move.
struct Outcome {
    status: u16,
    /// From the final reply.
    counts: Counts,
    /// From the replies before that.
    pending: Vec<Counts>,
}

/// Asks the PACS to send the images that the queries match to the receiver, and passes
/// on every difference between what arrives and the images that the PACS should have.
/// Those that it didn't confirm may be missing.
///
/// The queries may only have unique keys, such as those from [`crate::queries::presence`].
///
/// Returns the number of images that were compressed when we sent them, and came back
/// uncompressed. The PACS is free to do that. Of their pixels, only the size is checked.
pub fn check<'a>(
    pacs: &Pacs,
    receiver: &Receiver,
    queries: &[Query],
    images: impl Iterator<Item = &'a Image> + Clone,
    report: &mut impl FnMut(Difference),
) -> Result<usize, Error> {
    let mut decompressed = BTreeSet::new();
    for query in queries {
        let doing = format!("moving {}", query.name);
        let mut report = |problem| {
            report(Difference {
                doing: doing.clone(),
                problem,
            });
        };
        let is_expected = |image: &&Image| {
            let mut keys = query.keys.iter();
            keys.all(|(tag, value)| text(&image.dataset, *tag).as_ref() == Some(value))
        };
        let expected: Vec<_> = images.clone().filter(is_expected).collect();
        let confirmed = expected.iter().filter(|image| image.is_confirmed()).count();

        let outcome = request(pacs, receiver, query, &doing);
        let mut stalled = None;
        let arrivals = receiver.take();
        for error in arrivals.errors {
            report(Problem::Failed { error });
        }
        match outcome {
            Ok(outcome) => {
                // The standard doesn't say how to end a move that matches nothing, and
                // both success and failure are common.
                let may_fail = confirmed == 0 && is_failure(outcome.status);
                if outcome.status != 0 && !may_fail {
                    report(Problem::Status {
                        status: outcome.status,
                    });
                }
                if let Some(problem) = wrong_counts(pacs, &outcome, arrivals.images.len()) {
                    report(problem);
                }
            }
            Err(error @ Error::Stalled { .. }) => stalled = Some(error),
            // It's gone or can't reach us, so the other moves would fail in the same way.
            Err(
                error @ (Error::Connect { .. }
                | Error::Timeout { .. }
                | Error::NeverConnected { .. }),
            ) => return Err(error),
            Err(error) => report(Problem::Failed { error }),
        }
        if confirmed > 0 && receiver.last_active().is_none() {
            report(Problem::NeverConnected {
                receiver: format!("{} at {}", pacs.calling_ae, receiver.addr),
                images: confirmed,
            });
        } else {
            compare(pacs, expected, &arrivals.images, &mut decompressed)
                .into_iter()
                .for_each(&mut report);
        }
        if let Some(error) = stalled {
            return Err(error);
        }
    }
    Ok(decompressed.len())
}

fn request(pacs: &Pacs, receiver: &Receiver, query: &Query, doing: &str) -> Result<Outcome, Error> {
    let sop_class = match query.level {
        Level::Patient => uids::PATIENT_ROOT_QUERY_RETRIEVE_INFORMATION_MODEL_MOVE,
        _ => uids::STUDY_ROOT_QUERY_RETRIEVE_INFORMATION_MODEL_MOVE,
    };
    let started = Instant::now();
    associate(pacs, sop_class, |association| {
        let request = Request {
            sop_class,
            transfer_syntax: &IMPLICIT_VR_LITTLE_ENDIAN,
            command_field: 0x0021, // C-MOVE-RQ
            command: &[(tags::MOVE_DESTINATION, &pacs.calling_ae)],
            dataset: &query.identifier(&[]),
        };
        association.send(&request, doing)?;
        let mut pending = Vec::new();
        loop {
            match association.receive(doing) {
                Ok(reply) if reply.status == 0xFF00 => pending.push(counts(&reply.command)),
                Ok(reply) => {
                    return Ok(Outcome {
                        status: reply.status,
                        counts: counts(&reply.command),
                        pending,
                    });
                }
                // It doesn't have to say anything while it sends the images.
                Err(Error::Timeout { .. }) => {}
                Err(error) => return Err(error),
            }
            let last_active = receiver.last_active();
            if last_active.unwrap_or(started).max(started).elapsed() >= TIMEOUT {
                let called_ae = &pacs.called_ae;
                return match last_active {
                    Some(_) => StalledSnafu { called_ae, doing }.fail(),
                    None => NeverConnectedSnafu {
                        called_ae,
                        calling_ae: &pacs.calling_ae,
                        listening_at: receiver.addr,
                        doing,
                    }
                    .fail(),
                };
            }
        }
    })
}

fn is_failure(status: u16) -> bool {
    matches!(status, 0xA700..=0xA9FF | 0xC000..=0xCFFF)
}

/// The standard wants all of the counts except for the remaining ones, but dcm4chee leaves
/// out those that are 0.
fn counts(command: &Command) -> Counts {
    let count = |tag| command.number(tag).unwrap_or(0);
    Counts {
        remaining: count(tags::NUMBER_OF_REMAINING_SUBOPERATIONS),
        completed: count(tags::NUMBER_OF_COMPLETED_SUBOPERATIONS),
        failed: count(tags::NUMBER_OF_FAILED_SUBOPERATIONS),
        warning: count(tags::NUMBER_OF_WARNING_SUBOPERATIONS),
    }
}

/// Every image that arrived got a success status from us, so that is what the PACS
/// should count.
fn wrong_counts(pacs: &Pacs, outcome: &Outcome, arrived: usize) -> Option<Problem> {
    let problem = |counts, is_final| {
        Some(Problem::Counts {
            counts,
            is_final,
            arrived,
        })
    };
    let last = outcome.counts;
    // That images failed is no surprise if the whole move did.
    let failed = if outcome.status == 0 { last.failed } else { 0 };
    if usize::from(last.completed) != arrived || [last.remaining, last.warning, failed] != [0; 3] {
        return problem(last, true);
    }
    if outcome.status != 0 || pacs.miscounts_pending {
        return None;
    }
    let is_wrong = |counts: &&Counts| {
        let all = [
            counts.remaining,
            counts.completed,
            counts.failed,
            counts.warning,
        ];
        all.map(usize::from).iter().sum::<usize>() != arrived
    };
    problem(*outcome.pending.iter().find(is_wrong)?, false)
}

fn compare(
    pacs: &Pacs,
    mut expected: Vec<&Image>,
    arrived: &[Arrived],
    decompressed: &mut BTreeSet<String>,
) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut found = BTreeSet::new();
    for image in arrived {
        let uid = &image.instance_uid;
        if let Some(index) = expected.iter().position(|it| it.instance_uid == *uid) {
            let sent = expected.remove(index);
            found.insert(uid);
            problems.extend(wrong_labels(sent, image));
            match image.decode(pacs) {
                Ok(got) => {
                    let was_compressed = sent.transfer_syntax.is_encapsulated_pixel_data();
                    let is_decompressed = was_compressed && image.is_uncompressed();
                    if is_decompressed {
                        decompressed.insert(uid.clone());
                    }
                    let object = &sent.to_string();
                    let wrong =
                        wrong_attributes(object, &sent.dataset, &got, pacs.added_attributes);
                    problems.extend(wrong.into_iter().filter(|problem| match problem {
                        Problem::Value { tag, expected, .. } => {
                            !(pacs.changed_attributes.contains(tag)
                                && original_values(&got, *tag).contains(expected))
                        }
                        Problem::Attribute { tag, .. } => match *tag {
                            tags::ORIGINAL_ATTRIBUTES_SEQUENCE => {
                                pacs.changed_attributes.is_empty()
                                    || sent.dataset.get(*tag).is_some()
                            }
                            tags::PIXEL_DATA => !(is_decompressed && has_all_pixels(&got)),
                            _ => true,
                        },
                        _ => true,
                    }));
                }
                Err(error) => problems.push(Problem::Unreadable {
                    object: sent.to_string(),
                    error,
                }),
            }
        } else if found.contains(uid) {
            problems.push(Problem::Repeated {
                object: format!("image {uid}"),
            });
        } else {
            problems.push(Problem::Extra {
                object: format!("image {uid:?}"),
            });
        }
    }
    let missing = expected.iter().filter(|image| image.is_confirmed());
    problems.extend(missing.map(|image| Problem::Missing {
        object: image.to_string(),
    }));
    problems
}

/// Checks what the PACS says about an image outside of its dataset.
fn wrong_labels(sent: &Image, got: &Arrived) -> Vec<Problem> {
    let wrong = |tag, got: &str, expected: &str| Problem::Value {
        object: sent.to_string(),
        tag,
        got: Some(got.to_owned()),
        expected: expected.to_owned(),
    };
    let mut problems = Vec::new();
    if got.sop_class != sent.sop_class {
        let tag = tags::AFFECTED_SOP_CLASS_UID;
        problems.push(wrong(tag, &got.sop_class, &sent.sop_class));
    }
    // Nobody can read pixels that are labelled as another kind of compression.
    let syntax = sent.transfer_syntax;
    if syntax.is_encapsulated_pixel_data()
        && !got.is_uncompressed()
        && got.transfer_syntax != syntax.uid()
    {
        let tag = tags::TRANSFER_SYNTAX_UID;
        problems.push(wrong(tag, &got.transfer_syntax, syntax.uid()));
    }
    problems
}

/// The values that an attribute had before the PACS changed it, as far as it says so.
fn original_values(got: &InMemDicomObject, tag: Tag) -> Vec<String> {
    let items = |dataset: &InMemDicomObject, tag| {
        let sequence = dataset.get(tag).and_then(|element| element.items());
        sequence.unwrap_or_default().to_vec()
    };
    items(got, tags::ORIGINAL_ATTRIBUTES_SEQUENCE)
        .iter()
        .flat_map(|change| items(change, tags::MODIFIED_ATTRIBUTES_SEQUENCE))
        .filter_map(|original| text(&original, tag))
        .collect()
}

/// Whether uncompressed pixels are as large as the other attributes say.
fn has_all_pixels(image: &InMemDicomObject) -> bool {
    let number = |tag| image.get(tag)?.to_int::<usize>().ok();
    let size = || {
        let pixels = number(tags::ROWS)? * number(tags::COLUMNS)?;
        let samples = pixels * number(tags::SAMPLES_PER_PIXEL)?;
        let frames = number(tags::NUMBER_OF_FRAMES).unwrap_or(1);
        Some((samples * frames * number(tags::BITS_ALLOCATED)?).div_ceil(8))
    };
    let pixels = image.get(tags::PIXEL_DATA);
    let got = pixels.and_then(|element| Some(element.value().primitive()?.to_bytes().len()));
    // There may be a byte of padding.
    got.is_some() && got == size().map(|size| size.next_multiple_of(2))
}

/// Compares every attribute. VRs may differ, because an image in Implicit VR has none, so
/// the PACS has to work them out.
pub fn wrong_attributes(
    object: &str,
    sent: &InMemDicomObject,
    got: &InMemDicomObject,
    may_add: &[Tag],
) -> Vec<Problem> {
    let tags: BTreeSet<_> = sent.tags().chain(got.tags()).collect();
    tags.into_iter()
        .filter_map(|tag| {
            let wrong = |wrong: &str| {
                Some(Problem::Attribute {
                    object: object.to_owned(),
                    tag,
                    wrong: wrong.to_owned(),
                })
            };
            match (sent.get(tag), got.get(tag)) {
                (Some(sent), Some(got)) => wrong_value(object, sent, got),
                (Some(_), None) => wrong("is missing"),
                _ if may_add.contains(&tag) => None,
                _ => wrong("was added"),
            }
        })
        .collect()
}

fn wrong_value(object: &str, sent: &InMemElement, got: &InMemElement) -> Option<Problem> {
    let tag = sent.tag();
    let wrong = match (sent.value(), got.value()) {
        (Value::Primitive(sent_value), Value::Primitive(got_value)) => match sent.vr() {
            VR::OB | VR::OD | VR::OF | VR::OL | VR::OV | VR::OW | VR::UN => {
                wrong_bytes(&sent_value.to_bytes(), &got_value.to_bytes())?
            }
            _ => {
                let (expected, got) = (trimmed(sent_value), trimmed(got_value));
                return (expected != got).then(|| Problem::Value {
                    object: object.to_owned(),
                    tag,
                    got: Some(got),
                    expected,
                });
            }
        },
        (Value::Sequence(sent), Value::Sequence(got))
            if sent.items().len() == got.items().len()
                && sent
                    .items()
                    .iter()
                    .zip(got.items())
                    .all(|(sent, got)| wrong_attributes(object, sent, got, &[]).is_empty()) =>
        {
            return None;
        }
        // The offsets before the fragments are optional.
        (Value::PixelSequence(sent), Value::PixelSequence(got))
            if sent.fragments() == got.fragments() =>
        {
            return None;
        }
        _ => "is different".to_owned(),
    };
    Some(Problem::Attribute {
        object: object.to_owned(),
        tag,
        wrong,
    })
}

fn wrong_bytes(sent: &[u8], got: &[u8]) -> Option<String> {
    if sent == got {
        return None;
    }
    let same = sent.iter().zip(got).take_while(|(a, b)| a == b).count();
    let mut wrong = format!("is wrong from byte {} on", same + 1);
    if sent.len() != got.len() {
        wrong += &format!(", and has {} bytes instead of {}", got.len(), sent.len());
    }
    Some(wrong)
}
