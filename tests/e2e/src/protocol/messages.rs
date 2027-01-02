//! What a request says, and whether its dataset fits to it.

use std::collections::BTreeMap;

use dicom_dictionary_std::tags;
use dicom_encoding::TransferSyntax;
use dicom_transfer_syntax_registry::entries;

use super::{
    bytes::{ABORT, COMMAND, DATA, LAST, RELEASE, command, element, pdu, pdv, uid as padded},
    cases::{
        CT_IMAGES, Case, EXPLICIT,
        Ending::{self, Aborted, Failed, Missing, Stored, Works},
        IMPLICIT, OUR_MAXIMUM, Then, VERIFICATION, context, names, request, usual,
    },
};
use crate::{
    charset::{IMPLICIT_VR_LITTLE_ENDIAN, encode, text as text_of},
    known_set::{Image, new_uid, text},
    pacs::Pacs,
    scan::Scan,
};

/// The presentation contexts of all these cases.
const ECHOES: u8 = 1;
const IMAGES: u8 = 3;
const EXPLICIT_IMAGES: u8 = 5;

const MR_IMAGES: &str = "1.2.840.10008.5.1.4.1.1.4";

/// Small enough for a single PDU.
const IMAGE_SIZE: u16 = 16;

/// Of a command, without the Group Length.
type Elements = BTreeMap<u16, Vec<u8>>;

fn number(value: u16) -> Vec<u8> {
    value.to_le_bytes().to_vec()
}

/// A command whose Command Data Set Type says that there is no dataset.
fn asks(operation: u16, sop_class: &str) -> Elements {
    Elements::from([
        (0x0002, padded(sop_class)),
        (0x0100, number(operation)),
        (0x0110, number(1)),
        (0x0800, number(0x0101)),
    ])
}

fn echo() -> Elements {
    asks(0x0030, VERIFICATION)
}

fn with(mut elements: Elements, number: u16, value: Vec<u8>) -> Elements {
    elements.insert(number, value);
    elements
}

fn without(mut elements: Elements, number: u16) -> Elements {
    elements.remove(&number);
    elements
}

fn bytes(elements: &Elements) -> Vec<u8> {
    let elements = elements.iter().map(|(number, value)| (*number, &value[..]));
    command(&Vec::from_iter(elements))
}

/// A command and a dataset, each in a P-DATA-TF of its own.
fn message(context: u8, command: &[u8], dataset: &[u8]) -> Vec<u8> {
    let command = pdu(DATA, &pdv(context, COMMAND | LAST, command));
    let dataset = match dataset {
        [] => Vec::new(),
        _ => pdu(DATA, &pdv(context, LAST, dataset)),
    };
    [command, dataset].concat()
}

/// The next image of a scan, as one from a CT.
fn ct(scan: &mut Scan) -> Image {
    let mut image = scan.next_image();
    image.sop_class = CT_IMAGES.to_owned();
    image
        .dataset
        .put(text(tags::SOP_CLASS_UID, dicom_core::VR::UI, CT_IMAGES));
    image
}

/// An image that no PACS knows yet, in a study of its own.
fn new_image() -> Image {
    ct(&mut Scan::new(IMAGE_SIZE))
}

fn study(image: &Image) -> String {
    text_of(&image.dataset, tags::STUDY_INSTANCE_UID).expect("every image has a study")
}

fn encoded(image: &Image, syntax: &TransferSyntax) -> Vec<u8> {
    encode(&image.dataset, syntax, "making an image").expect("our own images can be encoded")
}

fn dataset(image: &Image) -> Vec<u8> {
    encoded(image, &IMPLICIT_VR_LITTLE_ENDIAN)
}

/// The command to store it.
fn store(image: &Image) -> Elements {
    let mut elements = asks(0x0001, &image.sop_class);
    elements.extend([
        (0x0700, number(0)),
        (0x0800, number(1)),
        (0x1000, padded(&image.instance_uid)),
    ]);
    elements
}

/// Every image that these cases store stays there, as no PACS lets us delete one over DIMSE.
pub fn cases(pacs: &Pacs) -> Vec<Case> {
    let it = usual();
    let classes = [
        (ECHOES, VERIFICATION, IMPLICIT),
        (IMAGES, CT_IMAGES, IMPLICIT),
        (EXPLICIT_IMAGES, CT_IMAGES, EXPLICIT),
    ];
    let contexts = classes
        .map(|(id, class, syntax)| context(id, &names(class.as_bytes(), &[syntax.as_bytes()])));
    let opening = request(pacs, &[it.application, contexts.concat(), it.user]);
    let case = |name, requirements, then, expected| Case {
        name,
        requirements,
        opening: opening.clone(),
        then,
        is_slow: false,
        maximum: OUR_MAXIMUM,
        expected,
    };
    let sends = |name, requirements, bytes: Vec<u8>, expected| {
        case(name, requirements, Then::Send(bytes), expected)
    };

    let mut cases = Vec::new();
    // Something odd about a command without a dataset.
    let mut asks_as = |name, requirements, command: &[u8], expected: Ending| {
        let message = message(ECHOES, command, &[]);
        cases.push(sends(name, requirements, message, expected));
    };
    asks_as(
        "a command with its elements in another order",
        &["DIMSE-MSG-003"],
        &{
            let echo = echo();
            let elements = echo.iter().rev();
            let elements = elements.map(|(number, value)| (*number, &value[..]));
            command(&Vec::from_iter(elements))
        },
        Works,
    );
    asks_as(
        "a command with a wrong Group Length",
        &["DIMSE-MSG-006"],
        &{
            let mut command = bytes(&echo());
            command[8] = 20;
            command
        },
        Works,
    );
    asks_as(
        "a command without a Group Length",
        &["DIMSE-MSG-006", "DIMSE-MSG-009"],
        &bytes(&echo())[12..],
        Works,
    );
    asks_as(
        "an unknown element in a command",
        &["DIMSE-MSG-007"],
        &bytes(&with(echo(), 0x4321, b"abcd".to_vec())),
        Works,
    );
    asks_as(
        "an element that runs past the end of its command",
        &["DIMSE-MSG-008"],
        &{
            let mut command = bytes(&echo());
            // The length of the last one, which has 2 bytes.
            let at = command.len() - 6;
            command[at] = 100;
            command
        },
        Aborted(0, 0),
    );
    asks_as(
        "a Message ID of 4 bytes",
        &["DIMSE-MSG-008"],
        &bytes(&with(echo(), 0x0110, vec![1, 0, 0, 0])),
        Aborted(0, 0),
    );
    asks_as(
        "a command without a Command Field",
        &["DIMSE-MSG-008"],
        &bytes(&without(echo(), 0x0100)),
        Aborted(0, 0),
    );
    asks_as(
        "a command without a Message ID",
        &["DIMSE-MSG-008"],
        &bytes(&without(echo(), 0x0110)),
        Aborted(0, 0),
    );
    // No standard has this one.
    let unknown = || asks(0x0FF0, VERIFICATION);
    asks_as(
        "an unknown operation that doesn't say if it has a dataset",
        &["DIMSE-MSG-008"],
        &bytes(&without(unknown(), 0x0800)),
        Aborted(0, 0),
    );
    asks_as(
        "a C-ECHO without a SOP class",
        &["DIMSE-MSG-009"],
        &bytes(&without(echo(), 0x0002)),
        Works,
    );
    asks_as(
        "a C-ECHO that doesn't say if it has a dataset",
        &["DIMSE-MSG-009"],
        &bytes(&without(echo(), 0x0800)),
        Works,
    );
    asks_as(
        "an unknown operation",
        &["DIMSE-MSG-024"],
        &bytes(&unknown()),
        Failed(0x0211),
    );
    asks_as(
        "a C-ECHO with the SOP class of images",
        &["DIMSE-MSG-025"],
        &bytes(&asks(0x0030, CT_IMAGES)),
        Failed(0x0122),
    );
    asks_as(
        "an answer that nobody asked for",
        &["DIMSE-MSG-026"],
        &bytes(&Elements::from([
            (0x0002, padded(VERIFICATION)),
            (0x0100, number(0x8030)),
            (0x0120, number(1)),
            (0x0800, number(0x0101)),
            (0x0900, number(0)),
        ])),
        Aborted(0, 0),
    );

    let some = new_image();
    let (some, some_data) = (store(&some), dataset(&some));
    let echo_pdu = || message(ECHOES, &bytes(&echo()), &[]);
    let cancel = |kind| {
        Elements::from([
            (0x0100, number(0x0FFF)),
            (0x0120, number(7)),
            (0x0800, number(kind)),
        ])
    };
    cases.extend([
        sends(
            "a C-ECHO in a context for images",
            &["DIMSE-MSG-025"],
            message(IMAGES, &bytes(&asks(0x0030, CT_IMAGES)), &[]),
            Failed(0x0122),
        ),
        sends(
            "a C-ECHO with a dataset",
            &["DIMSE-MSG-012"],
            message(ECHOES, &bytes(&with(echo(), 0x0800, number(1))), &some_data),
            Works,
        ),
        sends(
            "an unknown operation with a dataset",
            &["DIMSE-MSG-024"],
            message(
                ECHOES,
                &bytes(&with(unknown(), 0x0800, number(1))),
                &some_data,
            ),
            Failed(0x0211),
        ),
        sends(
            "a C-CANCEL for nothing",
            &["DIMSE-MSG-075"],
            [message(ECHOES, &bytes(&cancel(0x0101)), &[]), echo_pdu()].concat(),
            Works,
        ),
        sends(
            "a C-CANCEL with a dataset",
            &["DIMSE-MSG-012"],
            [message(ECHOES, &bytes(&cancel(1)), &some_data), echo_pdu()].concat(),
            Works,
        ),
        sends(
            "two C-ECHOs at once",
            &["DIMSE-MSG-019"],
            {
                let second = bytes(&with(echo(), 0x0110, number(2)));
                [echo_pdu(), message(ECHOES, &second, &[])].concat()
            },
            Works,
        ),
        sends(
            "a C-STORE that says it has no dataset",
            &["DIMSE-MSG-012"],
            message(
                IMAGES,
                &bytes(&with(some.clone(), 0x0800, number(0x0101))),
                &[],
            ),
            Failed(0xC000),
        ),
        sends(
            "an image in a context for C-ECHO",
            &["DIMSE-MSG-025"],
            message(ECHOES, &bytes(&some), &some_data),
            Failed(0x0122),
        ),
        sends(
            "an image with another SOP class than that of its context",
            &["DIMSE-MSG-025"],
            message(
                IMAGES,
                &bytes(&with(some.clone(), 0x0002, padded(MR_IMAGES))),
                &some_data,
            ),
            Failed(0x0122),
        ),
        case(
            "a wrong SOP class, and half a dataset for a while",
            &["DIMSE-MSG-022"],
            {
                let command = bytes(&with(some, 0x0002, padded(MR_IMAGES)));
                let (start, end) = some_data.split_at(200);
                let start = pdu(DATA, &pdv(IMAGES, 0, start));
                let start = [message(IMAGES, &command, &[]), start].concat();
                Then::Halves(start, pdu(DATA, &pdv(IMAGES, LAST, end)))
            },
            Failed(0x0122),
        ),
    ]);

    // An image that should be stored, with something odd about its command.
    let mut stores_as = |name, requirements, change: &dyn Fn(Elements) -> Elements| {
        let image = new_image();
        let message = message(IMAGES, &bytes(&change(store(&image))), &dataset(&image));
        cases.push(sends(name, requirements, message, Works));
    };
    stores_as("an image", &["DIMSE-MSG-010"], &|it| it);
    for (name, missing) in [
        ("an image without a SOP class in its command", 0x0002),
        ("an image without a priority", 0x0700),
        ("an image that doesn't say if it has a dataset", 0x0800),
        ("an image without an instance UID in its command", 0x1000),
    ] {
        stores_as(name, &["DIMSE-MSG-009"], &|it| without(it, missing));
    }
    for (name, kind) in [
        ("an image whose Command Data Set Type is 0x0000", 0),
        ("an image whose Command Data Set Type is 0xFEFE", 0xFEFE),
    ] {
        stores_as(name, &["DIMSE-MSG-010"], &|it| {
            with(it, 0x0800, number(kind))
        });
    }
    for (name, priority) in [
        ("an image with a high priority", 1),
        ("an image with a low priority", 2),
    ] {
        stores_as(name, &["DIMSE-MSG-027"], &|it| {
            with(it, 0x0700, number(priority))
        });
    }

    // An image whose dataset names another one.
    for (name, tag, other) in [
        (
            "an image with another instance UID in its dataset",
            tags::SOP_INSTANCE_UID,
            new_uid(),
        ),
        (
            "an image with another SOP class in its dataset",
            tags::SOP_CLASS_UID,
            MR_IMAGES.to_owned(),
        ),
    ] {
        let mut image = new_image();
        let command = bytes(&store(&image));
        image.dataset.put(text(tag, dicom_core::VR::UI, &other));
        let message = message(IMAGES, &command, &dataset(&image));
        let then = Then::Refused(message, study(&image));
        cases.push(case(name, &["DIMSE-MSG-035"], then, Failed(0xA900)));
    }

    let image = new_image();
    let (first, data) = (bytes(&store(&image)), dataset(&image));
    let whole = || message(IMAGES, &first, &data);
    let second = bytes(&with(store(&image), 0x0110, number(2)));
    cases.push(sends(
        "the same image twice",
        &["DIMSE-MSG-038"],
        [whole(), message(IMAGES, &second, &data)].concat(),
        Works,
    ));
    let image = new_image();
    let (first, data) = (bytes(&store(&image)), dataset(&image));
    let whole = || message(IMAGES, &first, &data);
    let second = bytes(&with(store(&image), 0x0110, number(2)));
    let explicit = encoded(&image, &entries::EXPLICIT_VR_LITTLE_ENDIAN.erased());
    cases.push(sends(
        "the same image twice, in different transfer syntaxes",
        &["DIMSE-MSG-038"],
        [whole(), message(EXPLICIT_IMAGES, &second, &explicit)].concat(),
        Works,
    ));
    let mut scan = Scan::new(IMAGE_SIZE);
    let image = ct(&mut scan);
    let (first, data) = (bytes(&store(&image)), dataset(&image));
    let second = bytes(&with(store(&image), 0x0110, number(2)));
    let mut other = ct(&mut scan);
    let same_uid = text(
        tags::SOP_INSTANCE_UID,
        dicom_core::VR::UI,
        &image.instance_uid,
    );
    other.dataset.put(same_uid);
    cases.push(sends(
        "two different images with the same UID",
        &["DIMSE-MSG-039"],
        [
            message(IMAGES, &first, &data),
            message(IMAGES, &second, &dataset(&other)),
        ]
        .concat(),
        Failed(0xC001),
    ));
    let image = new_image();
    let file = element(0x0002, 0x0010, &padded(EXPLICIT));
    cases.push(sends(
        "an image with an element that belongs to files only",
        &["DIMSE-MSG-042"],
        message(
            IMAGES,
            &bytes(&store(&image)),
            &[file, dataset(&image)].concat(),
        ),
        Works,
    ));
    let image = new_image();
    let whole = message(IMAGES, &bytes(&store(&image)), &dataset(&image));
    let release = pdu(RELEASE, &[0; 4]);
    cases.push(sends(
        "an image and a release at once",
        &["DIMSE-CON-016"],
        [whole, release].concat(),
        Works,
    ));

    // The connection ends too early.
    let mut breaks = |name, requirements, cut: &dyn Fn(&Image) -> Vec<u8>, expected| {
        let image = new_image();
        let then = Then::Breaks(cut(&image), study(&image));
        cases.push(case(name, requirements, then, expected));
    };
    // The command, and a whole piece of the dataset that isn't the last one.
    let half = |image: &Image| {
        let data = dataset(image);
        let start = pdu(DATA, &pdv(IMAGES, 0, &data[..data.len() - 300]));
        [message(IMAGES, &bytes(&store(image)), &[]), start].concat()
    };
    breaks(
        "a connection that ends in the middle of an image",
        &["DIMSE-CON-025", "DIMSE-MSG-034"],
        &half,
        Missing,
    );
    breaks(
        "an abort in the middle of an image",
        &["DIMSE-CON-025", "DIMSE-MSG-034"],
        &|image| [half(image), pdu(ABORT, &[0; 4])].concat(),
        Missing,
    );
    breaks(
        "a connection that ends right after an image",
        &["DIMSE-MSG-040"],
        &|image| message(IMAGES, &bytes(&store(image)), &dataset(image)),
        Stored,
    );
    cases
}
