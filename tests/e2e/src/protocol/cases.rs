//! What we send to the PACS, and how `docs/dev/dimse/` says that has to end.

use std::fmt;

use super::{
    answers::in_pieces,
    bytes::{
        ABSTRACT_SYNTAX, APPLICATION_CONTEXT, CLASS_UID, COMMAND, DATA, HEADER, ITEMS, LAST,
        MAXIMUM_LENGTH, OFFERED, RELEASE, REQUEST, TRANSFER_SYNTAX, USER_INFORMATION, VERSION_NAME,
        command, item, item_with, pdu, pdu_with, pdv,
    },
    messages, offers, order,
};
use crate::pacs::Pacs;

const CONTEXT_NAME: &str = "1.2.840.10008.3.1.1.1";
pub const VERIFICATION: &str = "1.2.840.10008.1.1";
/// The SOP class for storing them.
pub const CT_IMAGES: &str = "1.2.840.10008.5.1.4.1.1.2";
pub const IMPLICIT: &str = "1.2.840.10008.1.2";
pub const EXPLICIT: &str = "1.2.840.10008.1.2.1";

/// Of the harness, made from a random UUID.
pub const OUR_CLASS_UID: &str = "2.25.268306433404532466680389137192363283435";

/// That we announce, unless the case is about that.
pub const OUR_MAXIMUM: u32 = 16_384;

/// How a connection ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    /// The PACS did what we asked for, and then released the association.
    /// If we sent more after that, it waited for us to close the connection.
    Works,
    /// Result, source and reason.
    Rejected(u8, u8, u8),
    /// Source and reason.
    Aborted(u8, u8),
    /// It accepted the association, but refused all contexts, the first with this result.
    Refused(u8),
    /// It accepted all contexts, which is all that we wanted to know.
    TakesAll,
    /// It accepted the context with this transfer syntax.
    Takes(&'static str),
    /// It accepted the association without any context.
    NoContexts,
    /// The connection, without a word.
    Closed,
    Silent,
    /// It agreed to release the association without an answer to our request.
    Released,
    /// The answer to our request has this status.
    Failed(u16),
    /// We found the image there, or a part of it.
    Stored,
    /// The image isn't there.
    Missing,
    /// It sent an image whose pixels aren't those that it got.
    WrongImage,
    /// It never connected to us to send the image that we asked for.
    NeverConnected,
    /// It sent something that makes no sense there, or can't be read.
    Nonsense,
}

impl fmt::Display for Ending {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Works => write!(f, "works"),
            Self::Rejected(result, source, reason) => {
                write!(f, "rejected with {result}, {source}, {reason}")
            }
            Self::Aborted(source, reason) => write!(f, "aborted with {source}, {reason}"),
            Self::Refused(result) => write!(f, "context refused with {result}"),
            Self::TakesAll => write!(f, "accepted all contexts"),
            Self::Takes(syntax) => write!(f, "accepted with {syntax}"),
            Self::NoContexts => write!(f, "accepted without contexts"),
            Self::Closed => write!(f, "closed without a word"),
            Self::Silent => write!(f, "no answer"),
            Self::Released => write!(f, "released without an answer"),
            Self::Failed(status) => write!(f, "failed with status 0x{status:04X}"),
            Self::Stored => write!(f, "stored the image"),
            Self::Missing => write!(f, "has nothing of the image"),
            Self::WrongImage => write!(f, "sent a wrong image"),
            Self::NeverConnected => write!(f, "never connected to us"),
            Self::Nonsense => write!(f, "answered with something else"),
        }
    }
}

use Ending::{Aborted, Refused, Rejected, Works};

/// What to send once the association is open.
#[derive(Debug, Clone)]
pub enum Then {
    /// In one write.
    Send(Vec<u8>),
    /// A C-ECHO in a P-DATA-TF that is 2 bytes longer than the PACS allows.
    TooLong,
    /// The first ones like `Send`, and the others once the PACS has answered our release.
    Afterwards(Vec<u8>, Vec<u8>),
    /// Only a release. We look at which contexts it accepted, and with which of these transfer
    /// syntaxes if there are some.
    Look(&'static [&'static str]),
    /// The second ones only if the PACS says nothing to the first ones.
    Halves(Vec<u8>, Vec<u8>),
    /// Like `Send`, but if the answer is a failure, nothing of this study may be there.
    Refused(Vec<u8>, String),
    /// Closes the connection right after that. Then we look if anything of this study is there.
    Breaks(Vec<u8>, String),
}

pub struct Case {
    pub name: &'static str,
    /// Of `docs/dev/dimse/`.
    pub requirements: &'static [&'static str],
    pub opening: Vec<u8>,
    pub then: Then,
    /// Whether to send every byte by itself.
    pub is_slow: bool,
    /// Our maximum length in `opening`.
    pub maximum: u32,
    pub expected: Ending,
}

/// The items of an A-ASSOCIATE-RQ.
pub struct Items {
    pub application: Vec<u8>,
    pub contexts: Vec<u8>,
    pub user: Vec<u8>,
}

pub fn names(abstract_syntax: &[u8], transfer_syntaxes: &[&[u8]]) -> Vec<u8> {
    let syntaxes = transfer_syntaxes.iter().map(|it| item(TRANSFER_SYNTAX, it));
    [
        item(ABSTRACT_SYNTAX, abstract_syntax),
        Vec::from_iter(syntaxes).concat(),
    ]
    .concat()
}

pub fn context(id: u8, parts: &[u8]) -> Vec<u8> {
    item(OFFERED, &[&[id, 0, 0, 0], parts].concat())
}

fn verification() -> Vec<u8> {
    names(VERIFICATION.as_bytes(), &[IMPLICIT.as_bytes()])
}

pub fn maximum(length: u32) -> Vec<u8> {
    item(MAXIMUM_LENGTH, &length.to_be_bytes())
}

pub fn class_uid() -> Vec<u8> {
    item(CLASS_UID, OUR_CLASS_UID.as_bytes())
}

pub fn version_name() -> Vec<u8> {
    item(VERSION_NAME, b"DAMSEL_E2E")
}

pub fn user(parts: &[Vec<u8>]) -> Vec<u8> {
    item(USER_INFORMATION, &parts.concat())
}

pub fn usual() -> Items {
    Items {
        application: item(APPLICATION_CONTEXT, CONTEXT_NAME.as_bytes()),
        contexts: context(1, &verification()),
        user: user(&[maximum(OUR_MAXIMUM), class_uid(), version_name()]),
    }
}

/// The bytes of an A-ASSOCIATE-RQ before its items.
fn fields(pacs: &Pacs, version: u16, reserved: u8) -> Vec<u8> {
    [
        &version.to_be_bytes()[..],
        &[reserved; 2],
        format!("{:16}{:16}", pacs.called_ae, pacs.calling_ae).as_bytes(),
        &[reserved; 32],
    ]
    .concat()
}

/// An A-ASSOCIATE-RQ with these items.
pub fn request(pacs: &Pacs, items: &[Vec<u8>]) -> Vec<u8> {
    let contents = [fields(pacs, 1, 0), items.concat()].concat();
    pdu(REQUEST, &contents)
}

/// A C-ECHO.
fn echo() -> Vec<u8> {
    echo_with(&[1])
}

/// With these Message IDs. There should be one.
fn echo_with(ids: &[u16]) -> Vec<u8> {
    let class = super::bytes::uid(VERIFICATION);
    let ids = Vec::from_iter(ids.iter().map(|id| id.to_le_bytes()));
    let mut elements = vec![(0x0002, &class[..]), (0x0100, &[0x30, 0])];
    elements.extend(ids.iter().map(|id| (0x0110, &id[..])));
    elements.push((0x0800, &[1, 1]));
    command(&elements)
}

/// A C-ECHO in a P-DATA-TF whose length field says `length`. An element that no PACS knows
/// fills it up.
pub fn long_echo(length: u32) -> Vec<u8> {
    let empty = echo().len() + 8 + 6;
    let length = usize::try_from(length).expect("usize should have 4 bytes");
    let filling = vec![b' '; length.saturating_sub(empty)];
    let echo = command(&[
        (0x0002, &super::bytes::uid(VERIFICATION)),
        (0x0100, &0x0030_u16.to_le_bytes()),
        (0x0110, &1_u16.to_le_bytes()),
        (0x0800, &0x0101_u16.to_le_bytes()),
        // Error Comment, which has no place in a request.
        (0x0902, &filling),
    ]);
    pdu(DATA, &pdv(1, COMMAND | LAST, &echo))
}

/// The C-ECHO in pieces of this length, each in its own PDU.
fn pieces(length: usize) -> Vec<u8> {
    in_pieces(1, &echo(), length)
}

pub fn cases(pacs: &Pacs) -> Vec<Case> {
    let request = |items: &[Vec<u8>]| request(pacs, items);
    let normal = || {
        let it = usual();
        request(&[it.application, it.contexts, it.user])
    };
    let echo_pdu = || pdu(DATA, &pdv(1, COMMAND | LAST, &echo()));
    let case = |name, requirements, expected| Case {
        name,
        requirements,
        opening: normal(),
        then: Then::Send(echo_pdu()),
        is_slow: false,
        maximum: OUR_MAXIMUM,
        expected,
    };
    // Something odd about the request.
    let opens = |name, requirements, items: &[Vec<u8>], expected| Case {
        opening: request(items),
        ..case(name, requirements, expected)
    };
    let with_application = |name, requirements, application: Vec<u8>, expected| {
        let it = usual();
        opens(
            name,
            requirements,
            &[application, it.contexts, it.user],
            expected,
        )
    };
    let with_contexts = |name, requirements, contexts: Vec<u8>, expected| {
        let it = usual();
        opens(
            name,
            requirements,
            &[it.application, contexts, it.user],
            expected,
        )
    };
    let with_user = |name, requirements, user: Vec<u8>, expected| {
        let it = usual();
        opens(
            name,
            requirements,
            &[it.application, it.contexts, user],
            expected,
        )
    };
    let with_maximum = |name, requirements, length, expected| Case {
        maximum: length,
        ..with_user(
            name,
            requirements,
            user(&[maximum(length), class_uid()]),
            expected,
        )
    };
    // Something odd after the request.
    let sends = |name, requirements, bytes: Vec<u8>, expected| Case {
        then: Then::Send(bytes),
        ..case(name, requirements, expected)
    };
    let data = |name, requirements, pdvs: &[Vec<u8>], expected| {
        sends(name, requirements, pdu(DATA, &pdvs.concat()), expected)
    };

    let it = usual();
    let (application, offered, information) = (&it.application, &it.contexts, &it.user);
    let echo = echo();
    let (start, end) = echo.split_at(20);
    // Before the association, every invalid PDU ends with AA-1, and afterwards with AA-8.
    let invalid = Aborted(0, 0);
    let wrong_length = Aborted(2, 6);
    let mut cases = vec![
        case("a C-ECHO", &["DIMSE-PDU-001", "DIMSE-MSG-031"], Works),
        // Reserved bytes, unknown things and order.
        Case {
            opening: {
                let odd = |kind, contents: &[u8]| {
                    let length = u16::try_from(contents.len()).expect("items are short");
                    item_with(kind, 0xFF, length, contents)
                };
                let names = [
                    odd(ABSTRACT_SYNTAX, VERIFICATION.as_bytes()),
                    odd(TRANSFER_SYNTAX, IMPLICIT.as_bytes()),
                ];
                let user = [
                    odd(MAXIMUM_LENGTH, &OUR_MAXIMUM.to_be_bytes()),
                    odd(CLASS_UID, OUR_CLASS_UID.as_bytes()),
                    odd(VERSION_NAME, b"DAMSEL_E2E"),
                ];
                let contents = [
                    fields(pacs, 1, 0xFF),
                    odd(APPLICATION_CONTEXT, CONTEXT_NAME.as_bytes()),
                    odd(
                        OFFERED,
                        &[&[1, 0xFF, 0xFF, 0xFF], &names.concat()[..]].concat(),
                    ),
                    odd(USER_INFORMATION, &user.concat()),
                ]
                .concat();
                let length = u32::try_from(contents.len()).expect("the request is short");
                pdu_with(REQUEST, 0xFF, length, &contents)
            },
            ..case(
                "0xFF in the reserved bytes of a request",
                &["DIMSE-PDU-004", "DIMSE-PDU-015"],
                Works,
            )
        },
        sends(
            "0xFF in the reserved byte of a P-DATA-TF",
            &["DIMSE-PDU-004"],
            {
                let contents = pdv(1, COMMAND | LAST, &echo);
                let length = u32::try_from(contents.len()).expect("the echo is short");
                pdu_with(DATA, 0xFF, length, &contents)
            },
            Works,
        ),
        sends(
            "0xFF in the reserved bytes of a release",
            &["DIMSE-PDU-004"],
            [echo_pdu(), pdu_with(RELEASE, 0xFF, 4, &[0xFF; 4])].concat(),
            Works,
        ),
        opens(
            "an unknown item",
            &["DIMSE-PDU-005"],
            &[
                application.clone(),
                offered.clone(),
                item(0x60, b"abcd"),
                information.clone(),
            ],
            Works,
        ),
        with_contexts(
            "an unknown item in a presentation context",
            &["DIMSE-PDU-005"],
            context(1, &[verification(), item(0x60, b"abcd")].concat()),
            Works,
        ),
        with_user(
            "an unknown item in the user information",
            &["DIMSE-PDU-005"],
            user(&[maximum(OUR_MAXIMUM), class_uid(), item(0x5F, b"abcd")]),
            Works,
        ),
        with_user(
            "user information in another order",
            &["DIMSE-PDU-007"],
            user(&[version_name(), class_uid(), maximum(OUR_MAXIMUM)]),
            Works,
        ),
        opens(
            "items in another order",
            &["DIMSE-PDU-008"],
            &[information.clone(), offered.clone(), application.clone()],
            Works,
        ),
        with_contexts(
            "the transfer syntax before the abstract syntax",
            &["DIMSE-PDU-008"],
            context(
                1,
                &[
                    item(TRANSFER_SYNTAX, IMPLICIT.as_bytes()),
                    item(ABSTRACT_SYNTAX, VERIFICATION.as_bytes()),
                ]
                .concat(),
            ),
            Works,
        ),
        // Invalid PDUs before the association.
        Case {
            opening: pdu(8, &[0; 4]),
            ..case(
                "an unknown PDU instead of a request",
                &["DIMSE-PDU-009"],
                invalid,
            )
        },
        Case {
            opening: pdu(REQUEST, &normal()[HEADER..ITEMS - 1]),
            ..case("a request of 67 bytes", &["DIMSE-PDU-010"], invalid)
        },
        Case {
            opening: pdu_with(REQUEST, 0, u32::MAX, &normal()[HEADER..]),
            ..case(
                "a request that claims to have 4 GB",
                &["DIMSE-PDU-011"],
                invalid,
            )
        },
        opens(
            "a request without an application context",
            &["DIMSE-PDU-010"],
            &[offered.clone(), information.clone()],
            invalid,
        ),
        opens(
            "a request with two application contexts",
            &["DIMSE-PDU-038"],
            &[
                application.clone(),
                application.clone(),
                offered.clone(),
                information.clone(),
            ],
            Works,
        ),
        opens(
            "a request without presentation contexts",
            &["DIMSE-PDU-010"],
            &[application.clone(), information.clone()],
            invalid,
        ),
        opens(
            "a request without user information",
            &["DIMSE-PDU-039"],
            &[application.clone(), offered.clone()],
            Works,
        ),
        opens(
            "a request with the user information twice",
            &["DIMSE-PDU-038"],
            &[
                application.clone(),
                offered.clone(),
                information.clone(),
                information.clone(),
            ],
            Works,
        ),
        with_contexts(
            "a context without an abstract syntax",
            &["DIMSE-PDU-041"],
            context(1, &item(TRANSFER_SYNTAX, IMPLICIT.as_bytes())),
            Refused(3),
        ),
        Case {
            then: Then::Send(pdu(DATA, &pdv(3, COMMAND | LAST, &echo))),
            ..with_contexts(
                "a context without an abstract syntax, next to a good one",
                &["DIMSE-PDU-041"],
                [
                    context(1, &item(TRANSFER_SYNTAX, IMPLICIT.as_bytes())),
                    context(3, &verification()),
                ]
                .concat(),
                Works,
            )
        },
        with_contexts(
            "a context with two abstract syntaxes",
            &["DIMSE-PDU-038"],
            context(
                1,
                &[
                    item(ABSTRACT_SYNTAX, VERIFICATION.as_bytes()),
                    verification(),
                ]
                .concat(),
            ),
            Works,
        ),
        with_contexts(
            "a context without a transfer syntax",
            &["DIMSE-PDU-042"],
            context(1, &names(VERIFICATION.as_bytes(), &[])),
            Refused(4),
        ),
        Case {
            then: Then::Send(pdu(DATA, &pdv(3, COMMAND | LAST, &echo))),
            ..with_contexts(
                "a context without a transfer syntax, next to a good one",
                &["DIMSE-PDU-042"],
                [
                    context(1, &names(VERIFICATION.as_bytes(), &[])),
                    context(3, &verification()),
                ]
                .concat(),
                Works,
            )
        },
        with_contexts(
            "two different contexts with the same ID",
            &["DIMSE-PDU-040"],
            [
                context(1, &verification()),
                context(1, &names(VERIFICATION.as_bytes(), &[EXPLICIT.as_bytes()])),
            ]
            .concat(),
            invalid,
        ),
        with_contexts(
            "the same context twice",
            &["DIMSE-PDU-038"],
            context(1, &verification()).repeat(2),
            Works,
        ),
        opens(
            "two different application contexts",
            &["DIMSE-PDU-040"],
            &[
                application.clone(),
                item(APPLICATION_CONTEXT, VERIFICATION.as_bytes()),
                offered.clone(),
                information.clone(),
            ],
            invalid,
        ),
        opens(
            "two different user informations",
            &["DIMSE-PDU-040"],
            &[
                application.clone(),
                offered.clone(),
                information.clone(),
                user(&[maximum(OUR_MAXIMUM / 2), class_uid()]),
            ],
            invalid,
        ),
        with_contexts(
            "a context with two different abstract syntaxes",
            &["DIMSE-PDU-040"],
            context(
                1,
                &[verification(), item(ABSTRACT_SYNTAX, CT_IMAGES.as_bytes())].concat(),
            ),
            invalid,
        ),
        with_user(
            "two different maximum lengths",
            &["DIMSE-PDU-040"],
            user(&[maximum(OUR_MAXIMUM), maximum(OUR_MAXIMUM / 2), class_uid()]),
            invalid,
        ),
        with_user(
            "an item that runs past the end of the request",
            &["DIMSE-PDU-010"],
            item_with(
                USER_INFORMATION,
                0,
                500,
                &[maximum(OUR_MAXIMUM), class_uid()].concat(),
            ),
            invalid,
        ),
        with_user(
            "an item that runs past the end of its parent",
            &["DIMSE-PDU-010"],
            user(&[
                maximum(OUR_MAXIMUM),
                item_with(CLASS_UID, 0, 500, OUR_CLASS_UID.as_bytes()),
            ]),
            invalid,
        ),
        opens(
            "a request that ends in the header of an item",
            &["DIMSE-PDU-010"],
            &[
                application.clone(),
                offered.clone(),
                information.clone(),
                vec![0x60, 0],
            ],
            invalid,
        ),
        with_user(
            "a maximum length of 2 bytes",
            &["DIMSE-PDU-020"],
            user(&[item(MAXIMUM_LENGTH, &[0x40, 0]), class_uid()]),
            Works,
        ),
        with_user(
            "the maximum length twice",
            &["DIMSE-PDU-038"],
            user(&[maximum(OUR_MAXIMUM), maximum(OUR_MAXIMUM), class_uid()]),
            Works,
        ),
        // Invalid PDUs in the association.
        sends(
            "an unknown PDU",
            &["DIMSE-PDU-009"],
            pdu(8, &[0; 4]),
            Aborted(2, 1),
        ),
        sends(
            "a release of 5 bytes",
            &["DIMSE-PDU-010"],
            [echo_pdu(), pdu(RELEASE, &[0; 5])].concat(),
            Works,
        ),
        sends(
            "a release of 3 bytes",
            &["DIMSE-PDU-010"],
            [echo_pdu(), pdu(RELEASE, &[0; 3])].concat(),
            Works,
        ),
        sends(
            "a P-DATA-TF without PDVs",
            &["DIMSE-PDU-010"],
            pdu(DATA, &[]),
            wrong_length,
        ),
        sends(
            "a P-DATA-TF of 3 bytes",
            &["DIMSE-PDU-010"],
            pdu(DATA, &[0; 3]),
            wrong_length,
        ),
        sends(
            "a PDV without a control header",
            &["DIMSE-PDU-010"],
            pdu(DATA, &[0, 0, 0, 1, 1]),
            wrong_length,
        ),
        sends(
            "a PDV that runs past the end of its PDU",
            &["DIMSE-PDU-010", "DIMSE-PDU-027"],
            pdu(
                DATA,
                &[&500_u32.to_be_bytes()[..], &[1, COMMAND | LAST], &echo].concat(),
            ),
            wrong_length,
        ),
        sends(
            "a P-DATA-TF that claims to have 4 GB",
            &["DIMSE-PDU-011"],
            pdu_with(DATA, 0, u32::MAX, &pdv(1, COMMAND | LAST, &echo)),
            wrong_length,
        ),
        // How it is cut up on the way.
        Case {
            is_slow: true,
            ..case("one byte at a time", &["DIMSE-PDU-012"], Works)
        },
        sends(
            "two PDUs at once",
            &["DIMSE-PDU-012"],
            [echo_pdu(), pdu(RELEASE, &[0; 4])].concat(),
            Works,
        ),
        opens(
            "UIDs that end with a NUL",
            &["DIMSE-PDU-014"],
            &[
                item(APPLICATION_CONTEXT, format!("{CONTEXT_NAME}\0").as_bytes()),
                context(
                    1,
                    &names(
                        format!("{VERIFICATION}\0").as_bytes(),
                        &[format!("{IMPLICIT}\0").as_bytes()],
                    ),
                ),
                information.clone(),
            ],
            Works,
        ),
        with_application(
            "an application context that ends with a space",
            &["DIMSE-PDU-014"],
            item(APPLICATION_CONTEXT, format!("{CONTEXT_NAME} ").as_bytes()),
            Rejected(1, 1, 2),
        ),
        with_contexts(
            "an abstract syntax that ends with a space",
            &["DIMSE-PDU-014"],
            context(
                1,
                &names(
                    format!("{VERIFICATION} ").as_bytes(),
                    &[IMPLICIT.as_bytes()],
                ),
            ),
            Refused(3),
        ),
        with_contexts(
            "a transfer syntax that ends with a space",
            &["DIMSE-PDU-014"],
            context(
                1,
                &names(
                    VERIFICATION.as_bytes(),
                    &[format!("{IMPLICIT} ").as_bytes()],
                ),
            ),
            Refused(4),
        ),
        // The maximum length.
        with_maximum("a maximum length of 0", &["DIMSE-PDU-017"], 0, Works),
        with_maximum(
            "a maximum length of 9",
            &["DIMSE-PDU-016", "DIMSE-PDU-028"],
            9,
            Works,
        ),
        with_maximum(
            "a maximum length of 129",
            &["DIMSE-PDU-016", "DIMSE-PDU-028"],
            129,
            Works,
        ),
        with_maximum(
            "a maximum length of 7",
            &["DIMSE-PDU-021"],
            7,
            Rejected(1, 1, 1),
        ),
        with_user(
            "a request without a maximum length",
            &["DIMSE-PDU-020"],
            user(&[class_uid()]),
            Works,
        ),
        Case {
            then: Then::TooLong,
            ..case(
                "a P-DATA-TF over the maximum length",
                &["DIMSE-PDU-019"],
                wrong_length,
            )
        },
        with_contexts(
            "a request that is longer than the maximum length",
            &["DIMSE-PDU-022"],
            {
                // Each with a name of its own, as in a request for many SOP classes.
                let syntaxes =
                    Vec::from_iter((50..70).map(|it| format!("1.2.840.10008.1.2.4.{it}")));
                let mut syntaxes = Vec::from_iter(syntaxes.iter().map(String::as_bytes));
                syntaxes.push(IMPLICIT.as_bytes());
                let contexts = (1..=255).step_by(2).map(|id| {
                    let name = match id {
                        1 => VERIFICATION.to_owned(),
                        _ => format!("1.2.840.10008.5.1.4.1.1.{id}"),
                    };
                    context(id, &names(name.as_bytes(), &syntaxes))
                });
                Vec::from_iter(contexts).concat()
            },
            Works,
        ),
        // Pieces.
        sends("pieces of 2 bytes", &["DIMSE-PDU-035"], pieces(2), Works),
        sends("pieces of 7 bytes", &["DIMSE-PDU-029"], pieces(7), Works),
        sends(
            "pieces of 1 byte",
            &["DIMSE-PDU-029", "DIMSE-PDU-035"],
            pieces(1),
            Works,
        ),
        data(
            "two pieces in one PDU",
            &["DIMSE-PDU-031"],
            &[pdv(1, COMMAND, start), pdv(1, COMMAND | LAST, end)],
            Works,
        ),
        data(
            "an empty piece in the middle",
            &["DIMSE-PDU-033"],
            &[
                pdv(1, COMMAND, start),
                pdv(1, COMMAND, &[]),
                pdv(1, COMMAND | LAST, end),
            ],
            Works,
        ),
        data(
            "an empty piece at the end",
            &["DIMSE-PDU-033"],
            &[pdv(1, COMMAND, &echo), pdv(1, COMMAND | LAST, &[])],
            Works,
        ),
        data(
            "all bits of the control header set",
            &["DIMSE-PDU-034"],
            &[pdv(1, 0xFF, &echo)],
            Works,
        ),
        data(
            "the same element twice in a command",
            &["DIMSE-MSG-078"],
            &[pdv(1, COMMAND | LAST, &echo_with(&[1, 1]))],
            Works,
        ),
        data(
            "an element twice in a command, with different values",
            &["DIMSE-MSG-079"],
            &[pdv(1, COMMAND | LAST, &echo_with(&[1, 2]))],
            Aborted(0, 0),
        ),
        data(
            "data in a context that was not accepted",
            &["DIMSE-PDU-036"],
            &[pdv(99, COMMAND | LAST, &echo)],
            wrong_length,
        ),
        data(
            "a dataset where a command is due",
            &["DIMSE-PDU-037"],
            &[pdv(1, LAST, &echo)],
            Aborted(0, 0),
        ),
        data(
            "a dataset in the middle of a command",
            &["DIMSE-PDU-037"],
            &[pdv(1, COMMAND, start), pdv(1, LAST, end)],
            Aborted(0, 0),
        ),
    ];
    cases.push(Case {
        opening: {
            let it = usual();
            let contexts = [context(1, &verification()), context(3, &verification())].concat();
            request(&[it.application, contexts, it.user])
        },
        ..data(
            "another context in the middle of a command",
            &["DIMSE-PDU-037"],
            &[pdv(1, COMMAND, start), pdv(3, COMMAND | LAST, end)],
            Aborted(0, 0),
        )
    });
    cases.extend(order::cases(&normal(), &echo_pdu()));
    cases.extend(offers::cases(pacs, &echo_pdu()));
    cases.extend(messages::cases(pacs));
    cases
}
