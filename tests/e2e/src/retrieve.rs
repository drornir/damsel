//! Asks the PACS for images with C-MOVE, and compares what arrives with what was sent.

use std::{collections::BTreeSet, time::Instant};

use dicom_core::{DicomValue as Value, Tag, VR, header::Header};
use dicom_dictionary_std::{tags, uids};
use dicom_object::{InMemDicomObject, mem::InMemElement};

use crate::{
    TIMEOUT,
    charset::{IMPLICIT_VR_LITTLE_ENDIAN, text, trimmed},
    compare::{Action, Counts, Difference, Doing, Finding, Problem, Wrong},
    dimse::{Command, Request, associate},
    error::{Error, NeverConnectedSnafu, StalledSnafu},
    find::{Level, Name, Query},
    known_set::Image,
    pacs::{Accepted, AcceptedKind, Pacs},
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

/// Asks the PACS to send the images that the queries match to the receiver, and reports
/// every difference between what arrives and the images that the PACS should have. Those
/// that it didn't confirm may be missing.
///
/// The queries may only have unique keys, such as those from [`crate::queries::presence`].
pub fn check<'a>(
    pacs: &Pacs,
    receiver: &Receiver,
    queries: &[Query],
    images: impl Iterator<Item = &'a Image> + Clone,
    report: &mut impl FnMut(Finding),
) -> Result<(), Error> {
    for query in queries {
        let doing = Doing {
            action: Action::Moving,
            what: query.name.clone(),
        };
        let wrong = |problem| {
            let doing = doing.clone();
            Finding::Wrong(Difference { doing, problem })
        };
        let is_expected = |image: &&Image| {
            let mut keys = query.keys.iter();
            keys.all(|(tag, value)| text(&image.dataset, *tag).as_ref() == Some(value))
        };
        let expected: Vec<_> = images.clone().filter(is_expected).collect();
        let confirmed = expected.iter().filter(|image| image.is_confirmed()).count();

        report(Finding::Asked);
        let outcome = request(pacs, receiver, query, &doing.to_string());
        let mut stalled = None;
        let arrivals = receiver.take();
        for error in arrivals.errors {
            report(wrong(Problem::Failed { error }));
        }
        match outcome {
            Ok(outcome) => {
                report(Finding::Answered);
                // The standard doesn't say how to end a move that matches nothing, and
                // both success and failure are common.
                let may_fail = confirmed == 0 && is_failure(outcome.status);
                if outcome.status != 0 && !may_fail {
                    report(wrong(Problem::Status {
                        status: outcome.status,
                    }));
                }
                match wrong_counts(&outcome, arrivals.images.len()) {
                    Some(Problem::Counts {
                        is_final: false, ..
                    }) if pacs.miscounts_pending => report(Finding::Accepted(Accepted {
                        kind: AcceptedKind::MiscountedPending,
                        level: None,
                        tag: None,
                        what: None,
                    })),
                    Some(problem) => report(wrong(problem)),
                    None => {}
                }
            }
            Err(error @ Error::Stalled { .. }) => stalled = Some(error),
            // It's gone or can't reach us, so the other moves would fail in the same way.
            Err(
                error @ (Error::Connect { .. }
                | Error::Timeout { .. }
                | Error::NeverConnected { .. }),
            ) => return Err(error),
            Err(error) => report(wrong(Problem::Failed { error })),
        }
        if confirmed > 0 && receiver.last_active().is_none() {
            report(wrong(Problem::NeverConnected {
                receiver: format!("{} at {}", pacs.calling_ae, receiver.addr),
                images: confirmed,
            }));
        } else {
            compare(pacs, expected, &arrivals.images, report)
                .into_iter()
                .for_each(|problem| report(wrong(problem)));
        }
        if let Some(error) = stalled {
            return Err(error);
        }
    }
    Ok(())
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
fn wrong_counts(outcome: &Outcome, arrived: usize) -> Option<Problem> {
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
    if outcome.status != 0 {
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
    report: &mut impl FnMut(Finding),
) -> Vec<Problem> {
    let name = |uid: &str| Name {
        level: Level::Image,
        uid: Some(uid.to_owned()),
        kind: None,
    };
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
                        report(Finding::Decompressed(sent.name()));
                    }
                    for problem in wrong_attributes(&sent.name(), &sent.dataset, &got) {
                        let is_pixels = matches!(
                            problem,
                            Problem::Attribute {
                                tag: tags::PIXEL_DATA,
                                ..
                            }
                        );
                        if let Some(accepted) = accepted(pacs, &got, &problem) {
                            report(Finding::Accepted(accepted));
                        } else if !(is_pixels && is_decompressed && has_all_pixels(&got)) {
                            problems.push(problem);
                        }
                    }
                }
                Err(error) => problems.push(Problem::Unreadable {
                    object: sent.name(),
                    error,
                }),
            }
        } else if found.contains(uid) {
            problems.push(Problem::Repeated { object: name(uid) });
        } else {
            problems.push(Problem::Extra { object: name(uid) });
        }
    }
    let missing = expected.iter().filter(|image| image.is_confirmed());
    problems.extend(missing.map(|image| Problem::Missing {
        object: image.name(),
    }));
    problems
}

/// What we accept the problem as, if we do.
fn accepted(pacs: &Pacs, got: &InMemDicomObject, problem: &Problem) -> Option<Accepted> {
    let (kind, tag) = match problem {
        Problem::Attribute {
            tag,
            wrong: Wrong::Added,
            ..
        } => match *tag {
            tag if pacs.added_attributes.contains(&tag) => (AcceptedKind::AddedAttribute, tag),
            tag @ tags::ORIGINAL_ATTRIBUTES_SEQUENCE if !pacs.changed_attributes.is_empty() => {
                (AcceptedKind::OriginalsAdded, tag)
            }
            _ => return None,
        },
        Problem::Value { tag, expected, .. }
            if pacs.changed_attributes.contains(tag)
                && original_values(got, *tag).contains(expected) =>
        {
            (AcceptedKind::ChangedAttribute, *tag)
        }
        _ => return None,
    };
    Some(Accepted {
        kind,
        level: Some(Level::Image),
        tag: Some(tag),
        what: None,
    })
}

/// Checks what the PACS says about an image outside of its dataset.
fn wrong_labels(sent: &Image, got: &Arrived) -> Vec<Problem> {
    let wrong = |tag, got: &str, expected: &str| Problem::Value {
        object: sent.name(),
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
    object: &Name,
    sent: &InMemDicomObject,
    got: &InMemDicomObject,
) -> Vec<Problem> {
    let tags: BTreeSet<_> = sent.tags().chain(got.tags()).collect();
    tags.into_iter()
        .filter_map(|tag| {
            let wrong = |wrong| {
                Some(Problem::Attribute {
                    object: object.clone(),
                    tag,
                    wrong,
                })
            };
            match (sent.get(tag), got.get(tag)) {
                (Some(sent), Some(got)) => wrong_value(object, sent, got),
                (Some(_), None) => wrong(Wrong::Missing),
                _ => wrong(Wrong::Added),
            }
        })
        .collect()
}

fn wrong_value(object: &Name, sent: &InMemElement, got: &InMemElement) -> Option<Problem> {
    let tag = sent.tag();
    let wrong = match (sent.value(), got.value()) {
        (Value::Primitive(sent_value), Value::Primitive(got_value)) => match sent.vr() {
            VR::OB | VR::OD | VR::OF | VR::OL | VR::OV | VR::OW | VR::UN => {
                wrong_bytes(&sent_value.to_bytes(), &got_value.to_bytes())?
            }
            _ => {
                let (expected, got) = (trimmed(sent_value), trimmed(got_value));
                return (expected != got).then(|| Problem::Value {
                    object: object.clone(),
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
                    .all(|(sent, got)| wrong_attributes(object, sent, got).is_empty()) =>
        {
            return None;
        }
        // The offsets before the fragments are optional.
        (Value::PixelSequence(sent), Value::PixelSequence(got))
            if sent.fragments() == got.fragments() =>
        {
            return None;
        }
        _ => Wrong::Different,
    };
    Some(Problem::Attribute {
        object: object.clone(),
        tag,
        wrong,
    })
}

fn wrong_bytes(sent: &[u8], got: &[u8]) -> Option<Wrong> {
    if sent == got {
        return None;
    }
    let same = sent.iter().zip(got).take_while(|(a, b)| a == b).count();
    Some(Wrong::Bytes {
        from: same + 1,
        expected_length: sent.len(),
        length: got.len(),
    })
}
