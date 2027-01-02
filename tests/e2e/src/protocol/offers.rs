//! Who we say we are, and what we offer.

use super::{
    bytes::{APPLICATION_CONTEXT, ASYNCHRONOUS, COMMON_EXTENDED, EXTENDED, IDENTITY, ROLES, item},
    cases::{
        CT_IMAGES, Case, EXPLICIT,
        Ending::{Refused, Rejected, Takes, TakesAll, Works},
        IMPLICIT, OUR_MAXIMUM, Then, VERIFICATION, class_uid, context, maximum, names, request,
        user, usual, version_name,
    },
};
use crate::pacs::Pacs;

const BIG_ENDIAN: &str = "1.2.840.10008.1.2.2";

/// Those that the specification wants for images, in the same order, without the first two.
const SYNTAXES: &[(&str, &[&str])] = &[
    ("images in Encapsulated Uncompressed", &["1.98"]),
    ("images in Deflated", &["1.99"]),
    ("images in JPEG", &["4.50", "4.51", "4.57", "4.70"]),
    ("images in JPEG-LS", &["4.80", "4.81"]),
    ("images in JPEG 2000", &["4.90", "4.91", "4.92", "4.93"]),
    ("images in HTJ2K", &["4.201", "4.202", "4.203"]),
    ("images in JPEG XL", &["4.110", "4.111", "4.112"]),
    (
        "videos",
        &[
            "4.100", "4.101", "4.102", "4.103", "4.104", "4.105", "4.106", "4.107", "4.108",
            "4.100.1", "4.101.1", "4.102.1", "4.103.1", "4.104.1", "4.105.1", "4.106.1",
        ],
    ),
    ("images in RLE", &["5"]),
    ("images in Deflated Image Frame", &["8.1"]),
];

/// They only point to the pixels.
const POINTERS: &[&str] = &["4.94", "4.95", "4.204", "4.205", "7.1", "7.2", "7.3"];

/// The same SOP class once for each of these, which are the ends of their UIDs.
fn each(syntaxes: &[&str]) -> Vec<u8> {
    let contexts = (1..).step_by(2).zip(syntaxes).map(|(id, end)| {
        let syntax = format!("{IMPLICIT}.{end}");
        context(id, &names(CT_IMAGES.as_bytes(), &[syntax.as_bytes()]))
    });
    Vec::from_iter(contexts).concat()
}

/// A UID and its length.
fn with_length(uid: &str) -> Vec<u8> {
    let length = u16::try_from(uid.len()).expect("a UID is short");
    [&length.to_be_bytes()[..], uid.as_bytes()].concat()
}

/// `echo` is a C-ECHO in a P-DATA-TF.
pub fn cases(pacs: &Pacs, echo: &[u8]) -> Vec<Case> {
    let case = |name, requirements, parts: &[Vec<u8>], then, expected| Case {
        name,
        requirements,
        opening: request(pacs, parts),
        then,
        is_slow: false,
        maximum: OUR_MAXIMUM,
        expected,
    };
    let send = || Then::Send(echo.to_vec());
    let it = usual();
    let normal = [it.application, it.contexts, it.user];
    let [application, verification, information] = &normal;

    let titles = |name, requirements, called: &str, calling: &str, expected| {
        let mut case = case(name, requirements, &normal, send(), expected);
        case.opening[10..42].copy_from_slice(format!("{called:16}{calling:16}").as_bytes());
        case
    };
    let (called, calling) = (&pacs.called_ae[..], &pacs.calling_ae[..]);
    let (no_called, no_calling) = (Rejected(1, 1, 7), Rejected(1, 1, 3));
    let mut small = titles(
        "a maximum length of 7 from an unknown AE title",
        &["DIMSE-NEG-001"],
        called,
        "NOBODY",
        no_calling,
    );
    let fields = small.opening[6..74].to_vec();
    let too_small = user(&[maximum(7), class_uid()]);
    small.opening = request(
        pacs,
        &[application.clone(), verification.clone(), too_small],
    );
    small.opening[6..74].copy_from_slice(&fields);
    small.maximum = 7;
    let mut other_application = titles(
        "another application context for an unknown AE title",
        &["DIMSE-NEG-001"],
        "NOBODY",
        calling,
        Rejected(1, 1, 2),
    );
    let fields = other_application.opening[6..74].to_vec();
    let name = item(APPLICATION_CONTEXT, VERIFICATION.as_bytes());
    other_application.opening = request(pacs, &[name, verification.clone(), information.clone()]);
    other_application.opening[6..74].copy_from_slice(&fields);

    let contexts = |name, requirements, contexts: Vec<u8>, then, expected| {
        let parts = [application.clone(), contexts, information.clone()];
        case(name, requirements, &parts, then, expected)
    };
    let all = |name, requirements, offered, expected| {
        contexts(name, requirements, offered, Then::Look(&[]), expected)
    };
    let images = |id, syntaxes: &[&str]| {
        let syntaxes = Vec::from_iter(syntaxes.iter().map(|it| it.as_bytes()));
        context(id, &names(CT_IMAGES.as_bytes(), &syntaxes))
    };
    let picks = |name, requirements, syntaxes: &'static [&str], expected| {
        let then = Then::Look(syntaxes);
        contexts(name, requirements, images(1, syntaxes), then, expected)
    };
    let classes = |classes: &[&str]| {
        let contexts = (1..).step_by(2).zip(classes);
        let contexts =
            contexts.map(|(id, it)| context(id, &names(it.as_bytes(), &[IMPLICIT.as_bytes()])));
        Vec::from_iter(contexts).concat()
    };

    let options = [
        maximum(OUR_MAXIMUM),
        class_uid(),
        item(ASYNCHRONOUS, &[0, 5, 0, 5]),
        item(ROLES, &[&with_length(VERIFICATION)[..], &[1, 1]].concat()),
        version_name(),
        item(
            EXTENDED,
            &[&with_length(CT_IMAGES)[..], &[2, 0, 3, 0, 0, 0]].concat(),
        ),
        item(
            COMMON_EXTENDED,
            &[
                with_length(CT_IMAGES),
                with_length("1.2.840.10008.4.2"),
                vec![0, 0],
            ]
            .concat(),
        ),
        // A name, and that we want an answer.
        item(IDENTITY, &[1, 1, 0, 4, b'u', b's', b'e', b'r', 0, 0]),
    ];
    let with_user = |name, requirements, information| {
        let parts = [application.clone(), verification.clone(), information];
        case(name, requirements, &parts, send(), Works)
    };

    let mut cases = vec![
        titles(
            "spaces before the AE titles",
            &["DIMSE-NEG-005"],
            &format!("{called:>16}"),
            &format!("{calling:>16}"),
            Works,
        ),
        titles(
            "the called AE title in lower case",
            &["DIMSE-NEG-006"],
            &called.to_lowercase(),
            calling,
            no_called,
        ),
        titles(
            "another called AE title",
            &["DIMSE-NEG-009"],
            "NOBODY",
            calling,
            no_called,
        ),
        titles(
            "an empty called AE title",
            &["DIMSE-NEG-008"],
            "",
            calling,
            no_called,
        ),
        titles(
            "an unknown calling AE title",
            &["DIMSE-NEG-010"],
            called,
            "NOBODY",
            no_calling,
        ),
        titles(
            "an empty calling AE title",
            &["DIMSE-NEG-008"],
            called,
            "",
            no_calling,
        ),
        titles(
            "a calling AE title with a backslash",
            &["DIMSE-NEG-008"],
            called,
            "NO\\BODY",
            no_calling,
        ),
        titles(
            "two unknown AE titles",
            &["DIMSE-NEG-001"],
            "NOBODY",
            "NOBODY",
            no_called,
        ),
        other_application,
        small,
        picks(
            "Explicit before Implicit VR Little Endian",
            &["DIMSE-NEG-013"],
            &[EXPLICIT, IMPLICIT],
            Takes(EXPLICIT),
        ),
        picks(
            "Implicit before Explicit VR Little Endian",
            &["DIMSE-NEG-013"],
            &[IMPLICIT, EXPLICIT],
            Takes(IMPLICIT),
        ),
        picks(
            "Big Endian before Implicit VR Little Endian",
            &["DIMSE-NEG-030"],
            &[BIG_ENDIAN, IMPLICIT],
            Takes(IMPLICIT),
        ),
        all(
            "images in Big Endian",
            &["DIMSE-NEG-030"],
            images(1, &[BIG_ENDIAN]),
            TakesAll,
        ),
        all(
            "images in Big Endian, and in Little Endian in another context",
            &["DIMSE-NEG-030"],
            [images(1, &[BIG_ENDIAN]), images(3, &[IMPLICIT])].concat(),
            Refused(4),
        ),
        all(
            "every SOP class in Implicit VR Little Endian",
            &["DIMSE-NEG-015"],
            classes(&[
                VERIFICATION,
                CT_IMAGES,
                "1.2.840.10008.5.1.4.1.2.1.1",
                "1.2.840.10008.5.1.4.1.2.1.2",
                "1.2.840.10008.5.1.4.1.2.2.1",
                "1.2.840.10008.5.1.4.1.2.2.2",
            ]),
            TakesAll,
        ),
        all(
            "the same SOP class in several contexts",
            &["DIMSE-NEG-017", "DIMSE-NEG-028"],
            [
                images(1, &[IMPLICIT]),
                images(3, &[EXPLICIT]),
                images(5, &[IMPLICIT]),
            ]
            .concat(),
            TakesAll,
        ),
        all(
            "an unknown SOP class",
            &["DIMSE-NEG-031"],
            classes(&["1.2.840.10008.5.1.4.1.1.999"]),
            TakesAll,
        ),
        all(
            "a private SOP class",
            &["DIMSE-NEG-031"],
            classes(&["2.25.99999"]),
            TakesAll,
        ),
        contexts(
            "only a SOP class for printing",
            &["DIMSE-NEG-016"],
            classes(&["1.2.840.10008.5.1.1.9"]),
            send(),
            Refused(3),
        ),
        contexts(
            "images that only point to their pixels",
            &["DIMSE-NEG-029"],
            each(POINTERS),
            send(),
            Refused(4),
        ),
        with_user("every option", &["DIMSE-NEG-032"], user(&options)),
        with_user(
            "a request without an implementation class UID",
            &["DIMSE-NEG-036"],
            user(&[maximum(OUR_MAXIMUM)]),
        ),
    ];
    let syntaxes = SYNTAXES.iter();
    cases.extend(syntaxes.map(|(name, ends)| all(name, &["DIMSE-NEG-028"], each(ends), TakesAll)));
    cases
}
