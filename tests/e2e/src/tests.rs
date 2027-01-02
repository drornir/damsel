//! Runs the checks against fake PACSs, for the failures that a real one won't produce
//! on demand.

mod archive;
mod crashes;
mod docker;
mod formats;
mod liar;
mod lines;
mod loads;
mod moves;
mod protocols;
mod reports;
mod requirements;
mod runs;
mod saved;

use std::{
    fs,
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
};

use dicom_core::{DataElement, PrimitiveValue, Tag, VR, header::Header};
use dicom_dictionary_std::{tags, uids};
use dicom_encoding::{TransferSyntax, TransferSyntaxIndex};
use dicom_object::{FileMetaTableBuilder, InMemDicomObject};
use dicom_transfer_syntax_registry::TransferSyntaxRegistry;
use dicom_ul::{
    Pdu, ServerAssociation, ServerAssociationOptions, association,
    pdu::{PDataValue, PDataValueType},
};

use super::*;
use charset::{HEBREW, IMPLICIT_VR_LITTLE_ENDIAN, JAPANESE, UTF_8, text};
use compare::{Finding, Problem, check};
use dimse::number;
use find::{Level, Object, Query, matches, objects};
use known_set::{Image, new_uid};
use pacs::AcceptedKind;
use saved::Dir;

/// The line without our own colors. Any other code stays in it, and nothing expects one.
fn plain(line: &str) -> String {
    let styles = [color::GOOD, color::BAD, color::UNKNOWN, color::LESS];
    let codes = styles
        .iter()
        .flat_map(|it| [it.to_string(), format!("{it:#}")]);
    codes.fold(line.to_owned(), |line, code| line.replace(&code, ""))
}

type Association = ServerAssociation<TcpStream>;

/// Takes associations, one at a time, and hands them to `behave`.
fn fake_pacs(mut behave: impl FnMut(Association) + Send + 'static) -> Pacs {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    thread::spawn(move || {
        for socket in listener.incoming() {
            behave(accept(socket.unwrap()));
        }
    });
    pacs(addr)
}

/// Takes a single association. The thread fails if `behave` does.
fn fake_pacs_once(behave: impl FnOnce(Association) + Send + 'static) -> (Pacs, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let thread = thread::spawn(move || behave(accept(listener.accept().unwrap().0)));
    (pacs(addr), thread)
}

fn accept(socket: TcpStream) -> Association {
    try_accept(socket).unwrap()
}

fn try_accept(socket: TcpStream) -> Result<Association, association::Error> {
    dimse::send_at_once(&socket);
    ServerAssociationOptions::new()
        .accept_any()
        .with_transfer_syntax(uids::IMPLICIT_VR_LITTLE_ENDIAN)
        .with_abstract_syntax(known_set::SOP_CLASS)
        .with_abstract_syntax(uids::PATIENT_ROOT_QUERY_RETRIEVE_INFORMATION_MODEL_FIND)
        .with_abstract_syntax(uids::STUDY_ROOT_QUERY_RETRIEVE_INFORMATION_MODEL_FIND)
        .with_abstract_syntax(uids::STUDY_ROOT_QUERY_RETRIEVE_INFORMATION_MODEL_MOVE)
        .with_abstract_syntax(uids::VERIFICATION)
        .establish(socket)
}

fn pacs(addr: String) -> Pacs {
    Pacs {
        addr,
        called_ae: "FAKE".to_owned(),
        unsupported_keys: &[],
        hides_unsupported_keys: false,
        unknown_matches: true,
        added_attributes: &[],
        changed_attributes: &[],
        miscounts_pending: false,
        endings: &[],
        broken_rules: &[],
        ..Pacs::profile(PacsName::Dcm4chee)
    }
}

/// Receives a request and its dataset, or `None` if asked to release the association.
fn receive(association: &mut Association) -> Option<Request> {
    try_receive(association).unwrap()
}

type Request = (InMemDicomObject, InMemDicomObject);

/// Fails if the connection breaks.
fn try_receive(association: &mut Association) -> Result<Option<Request>, association::Error> {
    let (mut command, mut dataset) = (Vec::new(), Vec::new());
    loop {
        match association.receive()? {
            Pdu::PData { data } => {
                for fragment in data {
                    match fragment.value_type {
                        PDataValueType::Command => command.extend(fragment.data),
                        PDataValueType::Data => {
                            dataset.extend(fragment.data);
                            if fragment.is_last {
                                return Ok(Some((decode(&command), decode(&dataset))));
                            }
                        }
                    }
                }
            }
            Pdu::ReleaseRQ => {
                association.send(&Pdu::ReleaseRP)?;
                return Ok(None);
            }
            pdu => panic!("{pdu:?}"),
        }
    }
}

/// An image as a C-STORE brought it.
fn stored(request: &InMemDicomObject, dataset: InMemDicomObject) -> Image {
    Image {
        instance_uid: text(request, tags::AFFECTED_SOP_INSTANCE_UID).unwrap(),
        sop_class: text(request, tags::AFFECTED_SOP_CLASS_UID).unwrap(),
        dataset,
        transfer_syntax: &IMPLICIT_VR_LITTLE_ENDIAN,
        kind: None,
        is_turned_down: false,
        reply: None,
    }
}

/// Whether a C-MOVE with these keys asks for the image.
fn is_asked_for(image: &InMemDicomObject, keys: &InMemDicomObject) -> bool {
    keys.tags()
        .filter(|&tag| tag != tags::QUERY_RETRIEVE_LEVEL)
        .all(|tag| text(image, tag) == text(keys, tag))
}

fn decode(bytes: &[u8]) -> InMemDicomObject {
    charset::decode(
        bytes,
        &IMPLICIT_VR_LITTLE_ENDIAN,
        &pacs(String::new()),
        "testing",
    )
    .unwrap()
}

/// The fragments of a reply to a request.
fn reply(request: &InMemDicomObject, status: u16, dataset: Option<&[u8]>) -> Vec<PDataValue> {
    reply_with(request, status, &[], dataset)
}

fn reply_with(
    request: &InMemDicomObject,
    status: u16,
    counts: &[(Tag, u16)],
    dataset: Option<&[u8]>,
) -> Vec<PDataValue> {
    let has_dataset = if dataset.is_some() { 1 } else { 0x0101 };
    let id = request.get(tags::MESSAGE_ID).unwrap().to_int().unwrap();
    let mut command = Vec::new();
    let elements = [
        number(tags::MESSAGE_ID_BEING_RESPONDED_TO, id),
        number(tags::COMMAND_DATA_SET_TYPE, has_dataset),
        number(tags::STATUS, status),
    ];
    let counts = counts.iter().map(|&(tag, count)| number(tag, count));
    InMemDicomObject::command_from_element_iter(elements.into_iter().chain(counts))
        .write_dataset_with_ts(&mut command, &IMPLICIT_VR_LITTLE_ENDIAN)
        .unwrap();

    let fragments = |bytes: &[u8], value_type: &PDataValueType| {
        let mut fragments: Vec<_> = bytes
            .chunks(50)
            .map(|data| PDataValue {
                presentation_context_id: 1,
                value_type: value_type.clone(),
                is_last: false,
                data: data.to_vec(),
            })
            .collect();
        fragments.last_mut().unwrap().is_last = true;
        fragments
    };
    let mut reply = fragments(&command, &PDataValueType::Command);
    if let Some(dataset) = dataset {
        reply.extend(fragments(dataset, &PDataValueType::Data));
    }
    reply
}

fn send(association: &mut Association, data: Vec<PDataValue>) {
    association.send(&Pdu::PData { data }).unwrap();
}

/// A PACS that has the images and answers every query as it should, except that
/// `tamper` changes the answers.
fn find_with(
    images: Vec<Image>,
    tamper: impl Fn(&mut Vec<InMemDicomObject>) + Send + 'static,
) -> Pacs {
    find_with_status(images, tamper, |_| 0xFF00)
}

/// `status` gives that of each answer, by its number.
fn find_with_status(
    images: Vec<Image>,
    tamper: impl Fn(&mut Vec<InMemDicomObject>) + Send + 'static,
    status: impl Fn(usize) -> u16 + Send + 'static,
) -> Pacs {
    fake_pacs(move |mut association| {
        while let Some((request, identifier)) = receive(&mut association) {
            let mut answers = answers(&images, &identifier);
            tamper(&mut answers);
            for (number, answer) in answers.into_iter().enumerate() {
                let answer =
                    charset::encode(&answer, &IMPLICIT_VR_LITTLE_ENDIAN, "testing").unwrap();
                let mut split = reply(&request, status(number), Some(&answer));
                let together = split.split_off(split.len() / 2);
                for fragment in split {
                    send(&mut association, vec![fragment]);
                }
                send(&mut association, together);
            }
            send(&mut association, reply(&request, 0, None));
        }
    })
}

fn answers(images: &[Image], identifier: &InMemDicomObject) -> Vec<InMemDicomObject> {
    let level = match text(identifier, tags::QUERY_RETRIEVE_LEVEL).as_deref() {
        Some("PATIENT") => Level::Patient,
        Some("STUDY") => Level::Study,
        Some("SERIES") => Level::Series,
        Some("IMAGE") => Level::Image,
        level => panic!("{level:?}"),
    };
    let keys: Vec<_> = identifier
        .iter()
        .map(|element| element.tag())
        .filter(|&tag| tag != tags::SPECIFIC_CHARACTER_SET)
        .map(|tag| (tag, text(identifier, tag).unwrap()))
        .filter(|(_, value)| !value.is_empty())
        .collect();
    objects(level, images)
        .iter()
        .filter(|object| matches(&keys, object, true))
        .map(answer)
        .collect()
}

fn answer(object: &Object) -> InMemDicomObject {
    let attributes = object.attributes.iter();
    InMemDicomObject::from_element_iter(
        attributes
            .map(|(&tag, value)| element(tag, value))
            .chain([element(tags::SPECIFIC_CHARACTER_SET, UTF_8)]),
    )
}

fn element(tag: Tag, value: &str) -> DataElement<InMemDicomObject> {
    DataElement::new(tag, find::vr(tag), PrimitiveValue::from(value))
}

fn confirmed_set() -> KnownSet {
    let mut set = KnownSet::new();
    for image in &mut set.images {
        image.reply = Some(0);
    }
    set
}

fn differences(pacs: &Pacs, queries: &[Query], images: &[Image]) -> Vec<Difference> {
    findings(pacs, queries, images).0
}

fn findings(
    pacs: &Pacs,
    queries: &[Query],
    images: &[Image],
) -> (Vec<Difference>, Vec<pacs::Accepted>) {
    let (mut differences, mut accepted) = (Vec::new(), Vec::new());
    check(pacs, queries, images.iter(), &mut |finding| match finding {
        Finding::Wrong(difference) => differences.push(difference),
        Finding::Accepted(it) => accepted.push(it),
        _ => {}
    })
    .unwrap();
    (differences, accepted)
}

fn query(set: &KnownSet, name: &str) -> Query {
    let mut queries = queries::all(set).into_iter();
    queries.find(|query| query.name == name).unwrap()
}

/// Runs the query called `name` against a PACS that tampers with its answers, and
/// returns what the harness says about it, along with the set.
fn tampered(
    name: &str,
    tamper: impl Fn(&mut Vec<InMemDicomObject>) + Send + 'static,
) -> (Vec<String>, KnownSet) {
    let set = confirmed_set();
    let pacs = find_with(set.images.clone(), tamper);
    let differences = differences(&pacs, &[query(&set, name)], &set.images);
    (differences.iter().map(ToString::to_string).collect(), set)
}

/// A kill at 50% of an image should come when that much of it is on its way.
#[test]
fn says_how_much_it_sent() {
    let size = 4 << 20;
    let received = Arc::new(AtomicUsize::new(0));
    let counter = received.clone();
    let (pacs, thread) = fake_pacs_once(move |mut association| {
        while let Ok(Pdu::PData { data }) = association.receive() {
            let dataset = data
                .iter()
                .filter(|part| part.value_type == PDataValueType::Data);
            let length: usize = dataset.map(|part| part.data.len()).sum();
            if counter.fetch_add(length, Ordering::Relaxed) > size {
                return; // without a reply
            }
        }
    });
    let mut image = KnownSet::new().images.remove(0);
    let pixels = PrimitiveValue::from(vec![0_u8; size]);
    image
        .dataset
        .put(DataElement::new(tags::PIXEL_DATA, VR::OW, pixels));
    let mut percents = Vec::new();
    let result = dimse::associate(&pacs, known_set::SOP_CLASS, |association| {
        store::store_one(association, &image, &mut |percent| {
            percents.push(percent);
            if percent == 50 {
                thread::sleep(Duration::from_millis(100));
                let received = received.load(Ordering::Relaxed);
                let expected = size * 99 / 200..size * 101 / 200;
                assert!(expected.contains(&received), "{received} of {size}");
            }
        })
    });
    assert!(result.is_err());
    assert_eq!(percents, Vec::from_iter(1..=100));
    thread.join().unwrap();
}

#[test]
fn records_every_reply() {
    let statuses = [0, 0xB000, 0x0107, 0xA700, 0];
    let (pacs, thread) = fake_pacs_once(move |mut association| {
        for status in statuses {
            let (request, _) = receive(&mut association).unwrap();
            send(&mut association, reply(&request, status, None));
        }
        assert!(receive(&mut association).is_none());
    });
    let mut images = KnownSet::new().images;
    images.truncate(statuses.len());
    store::store(&pacs, &mut images).unwrap();
    let replies: Vec<_> = images.iter().map(|image| image.reply).collect();
    assert_eq!(replies, statuses.map(Some));
    let confirmed: Vec<_> = images.iter().map(Image::is_confirmed).collect();
    assert_eq!(confirmed, [true, true, true, false, true]);
    thread.join().unwrap(); // fails unless the association was released
}

/// Stores images with a PACS that takes one, and does something else with the next.
fn store_interrupted(interrupt: impl FnOnce(Association) + Send + 'static) -> Error {
    let (pacs, _) = fake_pacs_once(|mut association| {
        let (request, _) = receive(&mut association).unwrap();
        send(&mut association, reply(&request, 0, None));
        receive(&mut association).unwrap();
        interrupt(association);
    });
    let mut images = KnownSet::new().images;
    let error = store::store(&pacs, &mut images).unwrap_err();
    assert_eq!(images[0].reply, Some(0));
    assert!(images[1..].iter().all(|image| image.reply.is_none()));
    error
}

#[test]
fn aborted() {
    let error = store_interrupted(|association| association.abort().unwrap());
    assert!(matches!(error, Error::Aborted { .. }), "{error:?}");
}

#[test]
fn disconnected() {
    let error = store_interrupted(drop);
    assert!(matches!(error, Error::Association { .. }), "{error:?}");
}

#[test]
fn stuck() {
    let error = store_interrupted(|mut association| {
        // Say nothing until the other side gives up.
        let _ = association.receive();
    });
    assert!(matches!(error, Error::Timeout { .. }), "{error:?}");
}

#[test]
fn replied_to_another_request() {
    let error = store_interrupted(|mut association| {
        let first = DataElement::new(tags::MESSAGE_ID, VR::US, PrimitiveValue::from(1_u16));
        let first = InMemDicomObject::from_element_iter([first]);
        send(&mut association, reply(&first, 0, None));
        let _ = association.receive();
    });
    assert!(matches!(error, Error::Protocol { .. }), "{error:?}");
}

#[test]
fn skips_what_the_pacs_does_not_accept() {
    let (pacs, thread) = fake_pacs_once(|mut association| {
        while let Some((request, _)) = receive(&mut association) {
            send(&mut association, reply(&request, 0, None));
        }
    });
    let mut images = KnownSet::new().images;
    images.truncate(3);
    images[0].transfer_syntax = transfer_syntax(uids::JPEG2000_LOSSLESS);
    images[1].sop_class = uids::CT_IMAGE_STORAGE.to_owned();
    store::store(&pacs, &mut images).unwrap();
    let replies: Vec<_> = images.iter().map(|image| image.reply).collect();
    assert_eq!(replies, [None, None, Some(0)]);
    assert_eq!(
        Vec::from_iter(store::turned_down(&images)),
        [
            (
                "CT Image Storage in Implicit VR Little Endian".to_owned(),
                1
            ),
            (
                "Secondary Capture Image Storage in JPEG 2000 Image Compression (Lossless Only)"
                    .to_owned(),
                1
            ),
        ]
    );
    thread.join().unwrap();
}

#[test]
fn queries_have_the_expected_answers() {
    let set = confirmed_set();
    let count = |level| objects(level, &set.images).len();
    assert_eq!(
        [Level::Patient, Level::Study, Level::Series, Level::Image].map(count),
        [5, 15, 35, 75]
    );
    for (name, count) in [
        ("all patients of this run", 5),
        ("patients by an ASCII name", 1),
        ("patients by the Latin part of a Japanese name", 2),
        ("patients by a Hebrew name, asking in UTF-8", 2),
        ("studies by a Japanese name, asking in ISO 2022", 6),
        ("patients by a name that nobody has", 0),
        ("studies with StudyDate 20211130", 5),
        ("studies with StudyDate 20190314-20211130", 10),
        ("studies with StudyDate 20211201-", 5),
        ("studies with StudyDate -20211129", 5),
        ("studies with StudyDate 20220101-20221231", 0),
        ("studies with ModalitiesInStudy CT", 10),
        ("studies with ModalitiesInStudy PT", 5),
        ("studies with ModalitiesInStudy US", 0),
        ("a study with an unknown UID", 0),
    ] {
        let query = query(&set, name);
        let objects = objects(query.level, &set.images);
        let found = objects
            .iter()
            .filter(|object| matches(&query.keys, object, true));
        assert_eq!(found.count(), count, "{name}");
    }
}

#[test]
fn right_answers() {
    let set = confirmed_set();
    let pacs = find_with(set.images.clone(), |_| {});
    let differences = differences(&pacs, &queries::all(&set), &set.images);
    assert!(differences.is_empty(), "{differences:?}");
}

/// Has five answers, in the order of `studies`.
const QUERY: &str = "studies with StudyDate 20211130";

fn studies(set: &KnownSet) -> Vec<String> {
    objects(Level::Study, &set.images)
        .into_iter()
        .filter(|study| study.attributes[&tags::STUDY_DATE] == "20211130")
        .map(|study| study.name.to_string())
        .collect()
}

#[test]
fn missing_match() {
    let (said, set) = tampered(QUERY, |answers| {
        answers.remove(1);
    });
    let study = &studies(&set)[1];
    assert_eq!(said, [format!("finding {QUERY}: {study} is missing")]);
}

#[test]
fn extra_match() {
    let (said, _) = tampered(QUERY, |answers| {
        let mut extra = answers[0].clone();
        extra.put(element(tags::STUDY_INSTANCE_UID, "1.2.3"));
        answers.push(extra);
    });
    let what = r#"study "1.2.3" should not be there"#;
    assert_eq!(said, [format!("finding {QUERY}: {what}")]);
}

#[test]
fn repeated_match() {
    let (said, set) = tampered(QUERY, |answers| answers.push(answers[0].clone()));
    let study = &studies(&set)[0];
    assert_eq!(
        said,
        [format!("finding {QUERY}: {study} came more than once")]
    );
}

#[test]
fn wrong_values() {
    let (said, set) = tampered(QUERY, |answers| {
        answers[0].put(element(tags::NUMBER_OF_STUDY_RELATED_INSTANCES, "5"));
        answers[1].put(element(tags::STUDY_TIME, ""));
        answers[2].remove_element(tags::STUDY_ID);
    });
    let expected: Vec<_> = studies(&set)
        .iter()
        .zip([
            r#"NumberOfStudyRelatedInstances should be "6", but is "5""#,
            "StudyTime came back empty",
            "StudyID is missing",
        ])
        .map(|(study, what)| format!("finding {QUERY}: {study}: {what}"))
        .collect();
    assert_eq!(said, expected);
}

#[test]
fn garbled_names() {
    type Tamper = fn(&str) -> String;
    let cases: [(Tamper, &str); 4] = [
        // Hebrew letters that were taken for Latin-1.
        (|_| "áãåé^àáøäí".to_owned(), "is garbled: none of its"),
        (
            |name| name.replace(|char: char| !char.is_ascii(), "?"),
            "is garbled: none of its",
        ),
        (|name| name.replace('^', " "), "is wrong from character"),
        (|name| format!("{name}X"), ", and has length"),
    ];
    for (tamper, what) in cases {
        let (said, _) = tampered(
            "studies by a Hebrew name, asking in UTF-8",
            move |answers| {
                let name = tamper(&text(&answers[0], tags::PATIENT_NAME).unwrap());
                answers[0].put(element(tags::PATIENT_NAME, &name));
            },
        );
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains(": PatientName is "), "{said:?}");
        assert!(said[0].contains(what), "{said:?}");
        // No part of the name is given away.
        assert!(!said[0].contains('^') && said[0].is_ascii(), "{said:?}");
    }
}

#[test]
fn accepts_unsupported_keys_only_from_the_list() {
    let set = confirmed_set();
    let images = set.images.clone();
    // Ignores the key, so it returns all the studies, and leaves out the attribute.
    let mut pacs = fake_pacs(move |mut association| {
        while let Some((request, _)) = receive(&mut association) {
            for study in objects(Level::Study, &images) {
                let mut answer = answer(&study);
                answer.remove_element(tags::MODALITIES_IN_STUDY);
                let answer =
                    charset::encode(&answer, &IMPLICIT_VR_LITTLE_ENDIAN, "testing").unwrap();
                send(&mut association, reply(&request, 0xFF01, Some(&answer)));
            }
            send(&mut association, reply(&request, 0, None));
        }
    });
    let queries = [query(&set, "studies with ModalitiesInStudy US")];
    assert_eq!(differences(&pacs, &queries, &set.images).len(), 15);

    pacs.unsupported_keys = &[(Level::Study, tags::MODALITIES_IN_STUDY)];
    let (differences, accepted) = findings(&pacs, &queries, &set.images);
    assert!(differences.is_empty(), "{differences:?}");
    let ignored = pacs::Accepted {
        kind: AcceptedKind::UnsupportedKey,
        level: Some(Level::Study),
        tag: Some(tags::MODALITIES_IN_STUDY),
        what: None,
    };
    // Each study didn't match, and came without the attribute.
    assert_eq!(accepted, [ignored; 30]);

    // It isn't an accepted difference if the PACS doesn't make use of it.
    let pacs = Pacs {
        unsupported_keys: pacs.unsupported_keys,
        ..find_with(set.images.clone(), |_| {})
    };
    let queries = [query(&set, "studies with StudyID 2")];
    let (differences, accepted) = findings(&pacs, &queries, &set.images);
    assert!(
        differences.is_empty() && accepted.is_empty(),
        "{accepted:?}"
    );
}

#[test]
fn wants_to_know_of_unsupported_keys() {
    const KEY: Tag = tags::MODALITIES_IN_STUDY;
    /// Of the five answers, the first that leaves out the key, the first with status 0xFF01,
    /// and how many should have had it.
    type Case = (usize, usize, Option<usize>);
    let none = 5;
    let cases: [Case; 8] = [
        (none, none, None),
        // It could be about a key that it ignores, but does return.
        (none, 0, None),
        (none, 4, Some(4)),
        (0, 0, None),
        (0, none, Some(5)),
        (0, 1, Some(1)),
        (4, none, Some(5)),
        (4, 4, Some(4)),
    ];
    for case @ (leaves_out, says_so, expected) in cases {
        for hides_unsupported_keys in [false, true] {
            let set = confirmed_set();
            let tamper = move |answers: &mut Vec<InMemDicomObject>| {
                for answer in &mut answers[leaves_out..] {
                    answer.remove_element(KEY);
                }
            };
            let status = move |number| if number < says_so { 0xFF00 } else { 0xFF01 };
            let pacs = Pacs {
                unsupported_keys: &[(Level::Study, KEY)],
                hides_unsupported_keys,
                ..find_with_status(set.images.clone(), tamper, status)
            };
            let (differences, accepted) = findings(&pacs, &[query(&set, QUERY)], &set.images);
            let said = Vec::from_iter(differences.iter().map(ToString::to_string));
            let is_hidden = |it: &&pacs::Accepted| it.kind == AcceptedKind::HiddenUnsupportedKey;
            let hidden = Vec::from_iter(accepted.iter().filter(is_hidden));
            // Only that of a PACS that never says so.
            if hides_unsupported_keys && expected == Some(5) {
                assert!(said.is_empty(), "{case:?}: {said:?}");
                assert_eq!(hidden.len(), 1, "{case:?}");
                assert_eq!((hidden[0].level, hidden[0].tag), (Some(Level::Study), None));
                continue;
            }
            let expected = expected.map(|answers| {
                format!(
                    "finding {QUERY}: {answers} of 5 answers have status 0xFF00 instead of \
                     0xFF01, though the PACS doesn't support every key"
                )
            });
            assert_eq!(said, Vec::from_iter(expected), "{case:?}");
            assert!(hidden.is_empty(), "{case:?}");
        }
    }

    // A key that should have been there is wrong by itself, whatever the status.
    let (said, set) = tampered(QUERY, |answers| {
        answers[0].remove_element(KEY);
    });
    let study = &studies(&set)[0];
    let missing = format!("finding {QUERY}: {study}: ModalitiesInStudy is missing");
    assert_eq!(said, [missing]);
}

#[test]
fn a_failed_query_does_not_hide_the_others() {
    let set = confirmed_set();
    let mut number = 0;
    let pacs = fake_pacs(move |mut association| {
        number += 1;
        let (request, _) = receive(&mut association).unwrap();
        match number {
            1 => send(&mut association, reply(&request, 0xA900, None)),
            2 => return association.abort().unwrap(),
            _ => {
                let charset = element(tags::SPECIFIC_CHARACTER_SET, "ISO_IR 9999");
                let mut answer = Vec::new();
                InMemDicomObject::from_element_iter([charset])
                    .write_dataset_with_ts(&mut answer, &IMPLICIT_VR_LITTLE_ENDIAN)
                    .unwrap();
                send(&mut association, reply(&request, 0xFF00, Some(&answer)));
            }
        }
        let _ = receive(&mut association);
    });
    let differences = differences(&pacs, &queries::presence(&set.images[..3]), &set.images);
    let problems: Vec<_> = differences.iter().map(|it| &it.problem).collect();
    assert!(
        matches!(
            problems[..],
            [
                Problem::Status { status: 0xA900 },
                Problem::Missing { .. },
                Problem::Failed {
                    error: Error::Aborted { .. }
                },
                Problem::Failed {
                    error: Error::Charset { .. }
                },
            ]
        ),
        "{problems:?}"
    );
}

#[test]
fn encodes_text_as_the_standard_does() {
    // DICOM PS3.5, H.3.1.
    let yamada =
        b"Yamada^Tarou=\x1b$B;3ED\x1b(B^\x1b$BB@O:\x1b(B=\x1b$B$d$^$@\x1b(B^\x1b$B$?$m$&\x1b(B";
    for (charset, name, bytes) in [
        (
            JAPANESE,
            "Yamada^Tarou=山田^太郎=やまだ^たろう",
            &yamada[..],
        ),
        (
            HEBREW,
            "שרון^דבורה",
            b"\xF9\xF8\xE5\xEF^\xE3\xE1\xE5\xF8\xE4",
        ),
        (UTF_8, "שרון^דבורה", "שרון^דבורה".as_bytes()),
    ] {
        let dataset = InMemDicomObject::from_element_iter([
            element(tags::SPECIFIC_CHARACTER_SET, charset),
            element(tags::PATIENT_NAME, name),
        ]);
        let encoded = charset::encode(&dataset, &IMPLICIT_VR_LITTLE_ENDIAN, "testing").unwrap();
        assert!(
            encoded.windows(bytes.len()).any(|window| window == bytes),
            "{encoded:x?}"
        );
        let decoded = decode(&encoded);
        assert_eq!(text(&decoded, tags::PATIENT_NAME).unwrap(), name);
    }
}

#[test]
fn unknown_values_match_unless_accepted_otherwise() {
    let mut set = confirmed_set();
    let study = studies(&set)[0].clone();
    for image in &mut set.images {
        if study.ends_with(&text(&image.dataset, tags::STUDY_INSTANCE_UID).unwrap()) {
            image.dataset.remove_element(tags::STUDY_ID);
        }
    }
    let mut pacs = find_with(set.images.clone(), |_| {});
    let queries = [Query {
        keys: vec![(tags::STUDY_ID, "1".to_owned())],
        ..query(&set, "studies with StudyID 2")
    }];
    let found = differences(&pacs, &queries, &set.images);
    assert!(found.is_empty(), "{found:?}");

    pacs.unknown_matches = false;
    let (found, accepted) = findings(&pacs, &queries, &set.images);
    assert!(accepted.is_empty(), "{accepted:?}");
    assert!(
        matches!(
            &found[..],
            [Difference {
                problem: Problem::Extra { .. },
                ..
            }]
        ),
        "{found:?}"
    );

    let mut pacs = find_with(set.images.clone(), |answers| {
        answers.retain(|answer| text(answer, tags::STUDY_ID).unwrap() != "");
    });
    pacs.unknown_matches = false;
    let (found, accepted) = findings(&pacs, &queries, &set.images);
    assert!(found.is_empty(), "{found:?}");
    let left_out = pacs::Accepted {
        kind: AcceptedKind::UnknownLeftOut,
        level: Some(Level::Study),
        tag: Some(tags::STUDY_ID),
        what: None,
    };
    assert_eq!(accepted, [left_out]);
}

#[test]
fn lists_real_images() {
    let files = download::parse(download::LIST).unwrap();
    assert!(!files.is_empty());
    for lines in ["ct 1 ab", "ct one ab https://example.com/a.dcm"] {
        let error = download::parse(&format!("# credit\n\n{lines}")).unwrap_err();
        assert!(matches!(error, Error::List { number: 3 }), "{error:?}");
    }
}

#[test]
fn downloads_what_is_not_in_the_cache() {
    let dir = std::env::temp_dir().join(format!("damsel-e2e-{}", new_uid()));
    let cache = dir.join("cache");
    fs::create_dir_all(&cache).unwrap();
    let source = dir.join("a.dcm");
    let list = format!(
        "ct 3 ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad file://{}",
        source.display()
    );
    let files = download::parse(&list).unwrap();
    let fetch = || download::fetch(&files, &cache);
    let cached = || {
        let entries = fs::read_dir(&cache).unwrap();
        Vec::from_iter(entries.map(|entry| entry.unwrap().file_name()))
    };

    let error = fetch().unwrap_err();
    assert!(matches!(error, Error::Download { .. }), "{error:?}");
    assert!(cached().is_empty());

    for wrong in ["abd", "abcd"] {
        fs::write(&source, wrong).unwrap();
        let error = fetch().unwrap_err();
        assert!(matches!(error, Error::WrongFile { .. }), "{error:?}");
        assert!(cached().is_empty());
    }

    fs::write(&source, "abc").unwrap();
    fs::write(cache.join("not-listed.dcm"), "abc").unwrap();
    assert_eq!(fetch().unwrap(), [b"abc"]);
    assert_eq!(cached(), ["ct-a.dcm"]);

    fs::write(cache.join("ct-a.dcm"), "abd").unwrap();
    assert_eq!(fetch().unwrap(), [b"abc"]);
    fs::remove_file(&source).unwrap();
    assert_eq!(fetch().unwrap(), [b"abc"]); // from the cache
    fs::remove_dir_all(&dir).unwrap();
}

fn transfer_syntax(uid: &str) -> &'static TransferSyntax {
    TransferSyntaxRegistry.get(uid).unwrap()
}

/// A DICOM file with this dataset.
fn file(transfer_syntax: &str, dataset: &[u8]) -> Vec<u8> {
    let meta = FileMetaTableBuilder::new()
        .transfer_syntax(transfer_syntax)
        .media_storage_sop_class_uid("1.2.3")
        .media_storage_sop_instance_uid("1.2.3")
        .build()
        .unwrap();
    let mut file = [[0; 128].as_slice(), b"DICM"].concat();
    meta.write(&mut file).unwrap();
    file.extend(dataset);
    file
}

/// What changes in every run.
struct Ids {
    patient: String,
    study: String,
    series: String,
    instance: String,
    frame_of_reference: String,
    /// The instance UID of another image.
    reference: String,
}

/// Explicit VR Big Endian. dicom-rs marks its constant as deprecated, as the standard
/// has retired it.
const BIG_ENDIAN: &str = "1.2.840.10008.1.2.2";

/// A dataset with what makes real images hard to copy: private attributes, sequences of
/// undefined length, and an attribute that is unsigned while the pixels are signed.
fn real_dataset(transfer_syntax: &str, ids: &Ids) -> Vec<u8> {
    let is_big = transfer_syntax == BIG_ENDIAN;
    let u16 = |number: u16| match is_big {
        true => number.to_be_bytes(),
        false => number.to_le_bytes(),
    };
    let tag = |Tag(group, element)| [u16(group), u16(element)].concat();
    let element = |at, vr: &[u8; 2], value: &[u8]| {
        let length = u16(value.len().try_into().unwrap());
        [&tag(at), vr.as_slice(), &length, value].concat()
    };
    let text = |at, vr, value: &str, padding: &str| {
        let padding = if value.len() % 2 == 1 { padding } else { "" };
        element(at, vr, format!("{value}{padding}").as_bytes())
    };
    let uid = |at, value| text(at, b"UI", value, "\0");
    let undefined = |at, vr: &[u8; 2]| [&tag(at), vr.as_slice(), &[0, 0], &[0xFF; 4]].concat();
    let item = [tag(Tag(0xFFFE, 0xE000)), vec![0xFF; 4]].concat();
    let item_end = [tag(Tag(0xFFFE, 0xE00D)), vec![0; 4]].concat();
    let sequence_end = [tag(Tag(0xFFFE, 0xE0DD)), vec![0; 4]].concat();
    let pixels = if is_big {
        [
            &tag(tags::PIXEL_DATA)[..],
            b"OW\0\0\0\0\0\x04",
            &[1, 2, 3, 4],
        ]
        .concat()
    } else {
        // An empty offset table, and a single fragment.
        let fragment = [tag(Tag(0xFFFE, 0xE000)), vec![4, 0, 0, 0, 1, 2, 3, 4]].concat();
        let table = [tag(Tag(0xFFFE, 0xE000)), vec![0; 4]].concat();
        let start = undefined(tags::PIXEL_DATA, b"OB");
        [start, table, fragment, sequence_end.clone()].concat()
    };
    [
        uid(tags::SOP_CLASS_UID, "1.2.3"),
        uid(tags::SOP_INSTANCE_UID, &ids.instance),
        undefined(tags::REFERENCED_IMAGE_SEQUENCE, b"SQ"),
        item.clone(),
        uid(tags::REFERENCED_SOP_INSTANCE_UID, &ids.reference),
        item_end.clone(),
        item,
        uid(tags::REFERENCED_SOP_INSTANCE_UID, "1.2.3.4"), // not in the set
        item_end,
        sequence_end,
        element(Tag(0x0009, 0x0010), b"LO", b"PRIVATE "),
        element(Tag(0x0009, 0x1001), b"SL", &[1, 2, 3, 4]),
        text(tags::PATIENT_ID, b"LO", &ids.patient, " "),
        uid(tags::STUDY_INSTANCE_UID, &ids.study),
        uid(tags::SERIES_INSTANCE_UID, &ids.series),
        uid(tags::FRAME_OF_REFERENCE_UID, &ids.frame_of_reference),
        element(tags::PIXEL_REPRESENTATION, b"US", &u16(1)),
        element(tags::PIXEL_PADDING_VALUE, b"US", &u16(0xF830)),
        pixels,
    ]
    .concat()
}

#[test]
fn changes_only_the_ids_of_real_images() {
    for transfer_syntax in [BIG_ENDIAN, uids::JPEG2000_LOSSLESS] {
        let ids = |instance: &str, reference: &str| Ids {
            patient: "original".to_owned(),
            study: "1.1".to_owned(),
            series: "1.1.1".to_owned(),
            instance: instance.to_owned(),
            frame_of_reference: "1.1.2".to_owned(),
            reference: reference.to_owned(),
        };
        let originals = [ids("1.1.1.1", "1.1.1.20"), ids("1.1.1.20", "1.1.1.1")];
        let decoded = originals.iter().map(|ids| {
            let file = file(transfer_syntax, &real_dataset(transfer_syntax, ids));
            real_images::decode("test", "test.dcm", &file).unwrap()
        });
        let images = real_images::freshen(decoded.collect(), "FAKE-");
        for (image, other) in [(&images[0], &images[1]), (&images[1], &images[0])] {
            let get = |tag| text(&image.dataset, tag).unwrap();
            let ids = Ids {
                patient: "FAKE-R1".to_owned(),
                study: get(tags::STUDY_INSTANCE_UID),
                series: get(tags::SERIES_INSTANCE_UID),
                instance: image.instance_uid.clone(),
                frame_of_reference: get(tags::FRAME_OF_REFERENCE_UID),
                reference: other.instance_uid.clone(),
            };
            for uid in [
                &ids.study,
                &ids.series,
                &ids.instance,
                &ids.frame_of_reference,
            ] {
                assert!(uid.starts_with("2.25."), "{uid}");
            }
            let sent = charset::encode(&image.dataset, image.transfer_syntax, "testing").unwrap();
            assert_eq!(sent, real_dataset(transfer_syntax, &ids));
        }
    }
}

#[test]
fn refuses_to_send_an_inexact_copy() {
    // An empty item, in a sequence of a defined length. dicom-rs writes it as undefined.
    let sequence = b"\x08\0\x40\x11SQ\0\0\x08\0\0\0\xFE\xFF\0\xE0\0\0\0\0";
    let file = file(uids::EXPLICIT_VR_LITTLE_ENDIAN, sequence);
    let error = real_images::decode("test", "test.dcm", &file)
        .err()
        .unwrap();
    assert!(matches!(error, Error::NotLossless { .. }), "{error:?}");

    let error = real_images::decode("test", "test.dcm", b"<html>")
        .err()
        .unwrap();
    assert!(matches!(error, Error::ReadMeta { .. }), "{error:?}");
}
