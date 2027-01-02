//! The other way around: the PACS opens the association, to send us an image that we asked
//! for, and we answer in all kinds of ways.

use std::{io, thread, time::Duration};

use dicom_core::Tag;
use dicom_dictionary_std::{tags, uids};
use dicom_object::InMemDicomObject;

use super::{
    Tried,
    bytes::{
        ABORT, ABSTRACT_SYNTAX, ACCEPT, ANSWERED, APPLICATION_CONTEXT, CLASS_UID, COMMAND, DATA,
        HEADER, ITEMS, LAST, MAXIMUM_LENGTH, OFFERED, REJECT, RELEASE, RELEASED, REQUEST,
        TRANSFER_SYNTAX, USER_INFORMATION, command, item, item_with, items, number, pdu, pdu_with,
        pdv, value,
    },
    cases::{Ending, OUR_CLASS_UID},
    connection::Connection,
    ending,
    inspect::{CLOSES, Message, RETRIES},
};
use crate::{
    TIMEOUT,
    charset::IMPLICIT_VR_LITTLE_ENDIAN,
    dimse::{Request, associate},
    error::Error,
    pacs::Pacs,
    receive::Receiver,
};

/// For a PACS that heard no maximum from us, as 16,384 is small enough for anyone.
const SAFE_MAXIMUM: u32 = 16_384;

#[derive(Clone, Copy)]
enum How {
    /// As it should be.
    Right,
    /// 0xFF in all reserved bytes, also in those that are a copy of the request.
    Reserved,
    /// Unknown items, and the sub-items in another order.
    Unknown,
    /// Too short for its fields.
    Short,
    NoUser,
    /// A PDU of this type, with these contents, instead of an answer.
    Instead(u8, &'static [u8]),
    Twice,
    /// An abort, as soon as it sends something.
    Aborts,
    /// We ask for the release at the same time as it does.
    AsksToo,
    /// A piece of a message after it asked for the release.
    LatePiece,
    /// Another application context.
    OtherApplication,
    /// Without an answer to any context.
    NoResults,
    /// With a transfer syntax that nobody offered.
    OtherSyntax,
    RefusesAll,
    /// The answers to the contexts in another order.
    Backwards,
    NoClassUid,
    /// A confirmation without the SOP class and instance UID, which are optional.
    NoCopies,
    /// A confirmation for a Message ID that nobody used.
    OtherMessage,
    /// A failure while it still sends the image.
    FailsEarly,
}

pub struct Case {
    pub name: &'static str,
    pub requirements: &'static [&'static str],
    how: How,
    /// That we announce, if we do.
    maximum: Option<u32>,
    /// The length of the pieces in which we confirm the image.
    pieces: usize,
    pub expected: Ending,
}

pub fn cases() -> Vec<Case> {
    let case = |name, requirements, expected| Case {
        name,
        requirements,
        how: How::Right,
        maximum: Some(4097),
        pieces: usize::MAX,
        expected,
    };
    vec![
        case(
            "sends an image, for a maximum length of 4,097",
            &[
                "DIMSE-PDU-016",
                "DIMSE-PDU-023",
                "DIMSE-PDU-025",
                "DIMSE-PDU-028",
                "DIMSE-CON-023",
            ],
            Ending::Works,
        ),
        Case {
            maximum: Some(0),
            ..case(
                "sends an image, for a maximum length of 0",
                &["DIMSE-PDU-017"],
                Ending::Works,
            )
        },
        Case {
            maximum: None,
            ..case(
                "sends an image, without a maximum length",
                &["DIMSE-PDU-020"],
                Ending::Works,
            )
        },
        Case {
            maximum: Some(7),
            ..case(
                "sends an image, for a maximum length of 7",
                &["DIMSE-PDU-021"],
                Ending::Aborted(0, 0),
            )
        },
        Case {
            how: How::Reserved,
            ..case(
                "gets 0xFF in the reserved bytes of an answer",
                &["DIMSE-PDU-004"],
                Ending::Works,
            )
        },
        Case {
            how: How::Unknown,
            ..case(
                "gets unknown items, and others in another order",
                &["DIMSE-PDU-005", "DIMSE-PDU-007"],
                Ending::Works,
            )
        },
        Case {
            how: How::Short,
            ..case(
                "gets an answer of 67 bytes",
                &["DIMSE-PDU-010"],
                Ending::Aborted(2, 6),
            )
        },
        Case {
            how: How::NoUser,
            maximum: None,
            ..case(
                "gets an answer without user information",
                &["DIMSE-PDU-039"],
                Ending::Works,
            )
        },
        Case {
            how: How::Instead(8, &[0; 4]),
            ..case(
                "gets an unknown PDU as the answer",
                &["DIMSE-PDU-009"],
                Ending::Aborted(2, 1),
            )
        },
        Case {
            how: How::Instead(REJECT, &[0, 1, 1, 1]),
            ..case("gets a rejection", &["DIMSE-CON-001"], Ending::Closed)
        },
        Case {
            how: How::Instead(REJECT, &[0, 2, 3, 2]),
            ..case(
                "gets a rejection for now",
                &["DIMSE-NEG-003"],
                Ending::Closed,
            )
        },
        Case {
            how: How::OtherApplication,
            ..case(
                "gets another application context",
                &["DIMSE-NEG-004"],
                Ending::Aborted(0, 0),
            )
        },
        Case {
            how: How::Backwards,
            ..case(
                "gets the answers to its contexts in another order",
                &["DIMSE-NEG-023"],
                Ending::Works,
            )
        },
        Case {
            how: How::NoResults,
            ..case(
                "gets no answer to its contexts",
                &["DIMSE-NEG-024", "DIMSE-NEG-027"],
                Ending::Released,
            )
        },
        Case {
            how: How::OtherSyntax,
            ..case(
                "gets a transfer syntax that it didn't offer",
                &["DIMSE-NEG-025", "DIMSE-NEG-027"],
                Ending::Released,
            )
        },
        Case {
            how: How::RefusesAll,
            ..case(
                "gets all its contexts refused",
                &["DIMSE-NEG-027"],
                Ending::Released,
            )
        },
        Case {
            how: How::NoClassUid,
            ..case(
                "gets an answer without an implementation class UID",
                &["DIMSE-NEG-036"],
                Ending::Works,
            )
        },
        Case {
            how: How::NoCopies,
            ..case(
                "gets a confirmation that doesn't name the image",
                &["DIMSE-MSG-016"],
                Ending::Works,
            )
        },
        Case {
            how: How::OtherMessage,
            ..case(
                "gets a confirmation for another Message ID",
                &["DIMSE-MSG-026"],
                Ending::Aborted(0, 0),
            )
        },
        Case {
            how: How::FailsEarly,
            ..case(
                "gets a failure while it sends an image",
                &["DIMSE-MSG-023"],
                Ending::Released,
            )
        },
        Case {
            how: How::Instead(ABORT, &[0; 4]),
            ..case(
                "gets an abort as the answer",
                &["DIMSE-CON-001"],
                Ending::Closed,
            )
        },
        Case {
            how: How::Instead(RELEASE, &[0; 4]),
            ..case(
                "gets a release as the answer",
                &["DIMSE-CON-001"],
                Ending::Aborted(2, 2),
            )
        },
        Case {
            // A piece of a command: its length, the context, and the control header.
            how: How::Instead(DATA, &[0, 0, 0, 6, 1, COMMAND, 0, 0, 0, 0]),
            ..case(
                "gets a P-DATA-TF as the answer",
                &["DIMSE-CON-001"],
                Ending::Aborted(2, 2),
            )
        },
        Case {
            how: How::Twice,
            ..case(
                "gets the answer twice",
                &["DIMSE-CON-001"],
                Ending::Aborted(2, 2),
            )
        },
        Case {
            how: How::Aborts,
            ..case(
                "gets an abort while it sends an image",
                &["DIMSE-CON-001"],
                Ending::Closed,
            )
        },
        Case {
            how: How::AsksToo,
            ..case(
                "asks for the release at the same time as we do",
                &["DIMSE-CON-001", "DIMSE-CON-015"],
                Ending::Works,
            )
        },
        Case {
            how: How::LatePiece,
            ..case(
                "gets a piece of a message after it asked for the release",
                &["DIMSE-CON-013"],
                Ending::Works,
            )
        },
        Case {
            pieces: 2,
            ..case(
                "gets a confirmation in pieces of 2 bytes",
                &["DIMSE-PDU-035"],
                Ending::Works,
            )
        },
        Case {
            pieces: 7,
            ..case(
                "gets a confirmation in pieces of 7 bytes",
                &["DIMSE-PDU-029"],
                Ending::Works,
            )
        },
    ]
}

/// Asks the PACS for the image with this identifier. It has to end with `pixels`.
pub fn try_one(
    pacs: &Pacs,
    receiver: &Receiver,
    identifier: &InMemDicomObject,
    pixels: &[u8],
    case: &Case,
) -> io::Result<Tried> {
    let raw = receiver.raw();
    thread::scope(|scope| {
        let moving = scope.spawn(|| ask(pacs, identifier));
        let Some(stream) = raw.next(TIMEOUT) else {
            let ending = Ending::NeverConnected;
            return Ok(Tried {
                ending,
                broken: Vec::new(),
            });
        };
        let mut connection = Connection::new(stream, case.maximum.unwrap_or(SAFE_MAXIMUM))?;
        let ending = talk(&mut connection, pixels, case).unwrap_or_else(|ending| ending);
        let mut broken = std::mem::take(&mut connection.inspector.broken);
        drop(connection);
        // It may try again, and must not wait for us then.
        while !moving.is_finished() {
            let again = raw.next(Duration::from_millis(10));
            if again.is_some() && matches!(case.how, How::Instead(REJECT, _)) {
                broken.insert(RETRIES);
            }
        }
        let broken = broken.into_iter().collect();
        Ok(Tried { ending, broken })
    })
}

/// How this ends doesn't matter here, as many of our answers make it fail.
fn ask(pacs: &Pacs, identifier: &InMemDicomObject) {
    let sop_class = uids::STUDY_ROOT_QUERY_RETRIEVE_INFORMATION_MODEL_MOVE;
    let doing = "asking for an image";
    let _: Result<(), Error> = associate(pacs, sop_class, |association| {
        let destination: (Tag, &str) = (tags::MOVE_DESTINATION, &pacs.calling_ae);
        let request = Request {
            sop_class,
            transfer_syntax: &IMPLICIT_VR_LITTLE_ENDIAN,
            command_field: 0x0021, // C-MOVE-RQ
            command: &[destination],
            dataset: identifier,
        };
        association.send(&request, doing)?;
        while association.receive(doing)?.status == 0xFF00 {}
        Ok(())
    });
}

fn talk(connection: &mut Connection, pixels: &[u8], case: &Case) -> Result<Ending, Ending> {
    let request = connection.read()?;
    if request[0] != REQUEST {
        return Err(Ending::Nonsense);
    }
    let answer = answer(&request, case).ok_or(Ending::Nonsense)?;
    let times = if matches!(case.how, How::Twice) { 2 } else { 1 };
    connection.send(&answer.repeat(times));
    connection.inspector.accepted = accepted_ids(&answer);
    let needs_release = matches!(case.how, How::AsksToo | How::LatePiece);
    let mut is_stored = false;
    let mut has_failed = false;
    let mut context = 1;
    loop {
        let received = match connection.read() {
            Ok(received) => received,
            // It may keep the association for the next time.
            Err(Ending::Silent)
                if is_stored && !needs_release && !connection.inspector.is_halfway() =>
            {
                connection.send(&pdu(ABORT, &[0; 4]));
                return Ok(Ending::Works);
            }
            Err(Ending::Silent) if has_failed && !connection.inspector.is_halfway() => {
                connection.send(&pdu(ABORT, &[0; 4]));
                return Err(Ending::Released);
            }
            Err(ending) => return Err(ending),
        };
        match received[0] {
            DATA if matches!(case.how, How::Aborts) => {
                connection.send(&pdu(ABORT, &[0; 4]));
                // What was on its way can still come.
                while connection.read()?[0] == DATA {}
                return Err(Ending::Nonsense);
            }
            DATA => {
                let messages = connection.inspector.data(&received);
                let begun = connection.inspector.begun();
                if let Some(message) = begun
                    && matches!(case.how, How::FailsEarly)
                    && !has_failed
                {
                    // Out of resources.
                    let failure = confirm(message, case, 0xA700).ok_or(Ending::Nonsense)?;
                    connection.send(&failure);
                    has_failed = true;
                }
                for message in messages {
                    if has_failed {
                        continue;
                    }
                    if !message.dataset.ends_with(pixels) {
                        return Err(Ending::WrongImage);
                    }
                    connection.send(&confirm(&message, case, 0).ok_or(Ending::Nonsense)?);
                    is_stored = true;
                    context = message.context;
                }
            }
            RELEASE if has_failed && connection.inspector.is_halfway() => {
                return Err(Ending::Nonsense);
            }
            RELEASE => {
                release(connection, context, case)?;
                return match is_stored {
                    true => Ok(Ending::Works),
                    false => Err(Ending::Released),
                };
            }
            _ => return Err(ending(&received)),
        }
    }
}

/// Answers the PACS's A-RELEASE-RQ. Then it has to close the connection.
fn release(connection: &mut Connection, context: u8, case: &Case) -> Result<(), Ending> {
    match case.how {
        How::AsksToo => {
            connection.send(&pdu(RELEASE, &[0; 4]));
            // The requester of the association answers first.
            let answer = connection.read()?;
            if answer[0] != RELEASED {
                return Err(ending(&answer));
            }
        }
        How::LatePiece => {
            connection.send(&pdu(DATA, &pdv(context, COMMAND, &[0; 4])));
            connection.stays_open()?;
        }
        _ => {}
    }
    connection.send(&pdu(RELEASED, &[0; 4]));
    match connection.read() {
        Ok(pdu) => return Err(ending(&pdu)),
        Err(Ending::Silent) => drop(connection.inspector.broken.insert(CLOSES)),
        Err(_) => {}
    }
    Ok(())
}

/// Our A-ASSOCIATE-AC. It takes every context that offers Implicit VR Little Endian.
fn answer(request: &[u8], case: &Case) -> Option<Vec<u8>> {
    let reserved = match case.how {
        How::Reserved => 0xFF,
        _ => 0,
    };
    let part = |kind, contents: &[u8]| {
        let length = u16::try_from(contents.len()).expect("items are short");
        item_with(kind, reserved, length, contents)
    };
    let all = items(request.get(ITEMS..)?)?;
    let application = all.iter().find(|it| it.kind == APPLICATION_CONTEXT)?;
    let application = match case.how {
        How::OtherApplication => uids::VERIFICATION.as_bytes(),
        _ => application.contents,
    };
    let mut answers = Vec::new();
    for offer in all.iter().filter(|it| it.kind == OFFERED) {
        let (fields, syntaxes) = offer.contents.split_first_chunk::<4>()?;
        let implicit = uids::IMPLICIT_VR_LITTLE_ENDIAN.as_bytes();
        let syntaxes = items(syntaxes)?;
        let is_offered = syntaxes
            .iter()
            .any(|it| it.kind == TRANSFER_SYNTAX && it.contents.trim_ascii_end() == implicit);
        let has_class = syntaxes.iter().any(|it| it.kind == ABSTRACT_SYNTAX);
        let is_accepted = is_offered && has_class && !matches!(case.how, How::RefusesAll);
        let result = if is_accepted { 0 } else { 4 };
        let fields = [fields[0], reserved, result, reserved];
        let syntax = match case.how {
            How::OtherSyntax => b"2.25.99999",
            _ => implicit,
        };
        let syntax = part(TRANSFER_SYNTAX, syntax);
        answers.push(part(ANSWERED, &[&fields[..], &syntax].concat()));
    }
    match case.how {
        How::Backwards => answers.reverse(),
        How::NoResults => answers.clear(),
        _ => {}
    }
    let mut parts = vec![part(APPLICATION_CONTEXT, application), answers.concat()];
    let mut user = vec![part(CLASS_UID, OUR_CLASS_UID.as_bytes())];
    if let Some(maximum) = case.maximum {
        user.insert(0, part(MAXIMUM_LENGTH, &maximum.to_be_bytes()));
    }
    match case.how {
        How::Unknown => {
            user.reverse();
            user.insert(0, item(0x5F, b"abcd"));
            parts.push(item(0x60, b"abcd"));
        }
        How::NoUser => user.clear(),
        How::NoClassUid => drop(user.pop()),
        How::Instead(kind, contents) => return Some(pdu(kind, contents)),
        _ => {}
    }
    if !user.is_empty() {
        parts.push(part(USER_INFORMATION, &user.concat()));
    }
    let copied = match case.how {
        How::Reserved => vec![0xFF; ITEMS - 10],
        _ => request[10..ITEMS].to_vec(),
    };
    let fields = [&[0, 1, reserved, reserved][..], &copied].concat();
    let contents = match case.how {
        How::Short => fields[..ITEMS - HEADER - 1].to_vec(),
        _ => [fields, parts.concat()].concat(),
    };
    let length = u32::try_from(contents.len()).expect("the answer is short");
    Some(pdu_with(ACCEPT, reserved, length, &contents))
}

/// The IDs of the contexts that our A-ASSOCIATE-AC accepts. None if it is something else.
fn accepted_ids(answer: &[u8]) -> Option<Vec<u8>> {
    let all = items(answer.get(ITEMS..)?)?;
    let answers = all.iter().filter(|it| it.kind == ANSWERED);
    let accepted = answers.filter(|it| it.contents.get(2) == Some(&0));
    Some(
        accepted
            .filter_map(|it| it.contents.first().copied())
            .collect(),
    )
}

/// Our answer to a C-STORE.
fn confirm(message: &Message, case: &Case, status: u16) -> Option<Vec<u8>> {
    if number(&message.command, 0x0100) != Some(0x0001) {
        return None;
    }
    let mut id = number(&message.command, 0x0110)?;
    if matches!(case.how, How::OtherMessage) {
        id = id.wrapping_add(1);
    }
    let (id, status) = (id.to_le_bytes(), status.to_le_bytes());
    let mut elements = vec![
        (0x0002, value(&message.command, 0x0002)?),
        (0x0100, &[0x01, 0x80]),
        (0x0120, &id),
        (0x0800, &[0x01, 0x01]),
        (0x0900, &status),
        (0x1000, value(&message.command, 0x1000)?),
    ];
    if matches!(case.how, How::NoCopies) {
        elements.retain(|(number, _)| ![0x0002, 0x1000].contains(number));
    }
    Some(in_pieces(message.context, &command(&elements), case.pieces))
}

/// A command in pieces of this length, each in its own PDU.
pub fn in_pieces(context: u8, command: &[u8], length: usize) -> Vec<u8> {
    let count = command.len().div_ceil(length);
    let pieces = (1..).zip(command.chunks(length)).map(|(number, piece)| {
        let last = if number == count { LAST } else { 0 };
        pdu(DATA, &pdv(context, COMMAND | last, piece))
    });
    Vec::from_iter(pieces).concat()
}
