//! Runs whole checks against a PACS that stores what it is sent, and answers from that,
//! but gets one thing wrong. What the harness says about it has to be right.
//!
//! The PACS works out its answers without the code that the harness expects them with,
//! so that a mistake there can't hide itself.

use std::{cell::RefCell, collections::BTreeSet};

use dicom_encoding::text::{SpecificCharacterSet, TextCodec};

use super::*;
use compare::Counts;

/// An image in the PACS.
pub struct Entry {
    /// What C-FIND knows about it.
    listed: InMemDicomObject,
    /// What C-MOVE sends.
    file: Option<Image>,
}

#[derive(Clone, Copy)]
pub enum Fault {
    Nothing,
    /// The status of the reply to each C-STORE, by the number of the image. What it
    /// refuses, it doesn't keep.
    Replies(fn(usize) -> u16),
    /// Drops the connection instead of replying to the image with this number.
    HangsUp(usize),
    /// Changes what it has, after it has confirmed everything.
    Stored(fn(&mut Vec<Entry>)),
    /// Gets what a C-FIND asks for, and changes the answers.
    Answers(fn(&InMemDicomObject, &mut Vec<InMemDicomObject>)),
    /// The status of each answer to a C-FIND, by its number.
    Pending(fn(usize) -> u16),
    /// Changes the images that a C-MOVE sends, and the final counts.
    Moves(fn(&mut Vec<Image>, &mut Counts)),
    /// Does what a C-FIND or a C-MOVE asks for, but ends it with this status.
    EndsWith(u16),
}

/// A PACS that sends images to `harness`.
pub fn liar(fault: Fault, harness: Pacs) -> Pacs {
    let mut entries = Vec::new();
    let mut received = 0;
    let last_status = match fault {
        Fault::EndsWith(status) => status,
        _ => 0,
    };
    fake_pacs(move |mut association| {
        let before = received;
        while let Some((request, dataset)) = receive(&mut association) {
            match request.get(tags::COMMAND_FIELD).unwrap().to_int().unwrap() {
                0x0001_u16 => {
                    if let Fault::HangsUp(number) = fault
                        && number == received
                    {
                        return;
                    }
                    let status = match fault {
                        Fault::Replies(status) => status(received),
                        _ => 0,
                    };
                    received += 1;
                    if status == 0 {
                        entries.push(entry(&request, dataset));
                    }
                    send(&mut association, reply(&request, status, None));
                }
                0x0020 => {
                    let listed = Vec::from_iter(entries.iter().map(|entry| &entry.listed));
                    let mut answers = answers(&listed, &dataset);
                    if let Fault::Answers(tamper) = fault {
                        tamper(&dataset, &mut answers);
                    }
                    for (number, answer) in answers.iter().enumerate() {
                        let status = match fault {
                            Fault::Pending(status) => status(number),
                            _ => 0xFF00,
                        };
                        let answer = charset::encode(answer, &IMPLICIT_VR_LITTLE_ENDIAN, "test");
                        let reply = reply(&request, status, Some(&answer.unwrap()));
                        send(&mut association, reply);
                    }
                    send(&mut association, reply(&request, last_status, None));
                }
                0x0021 => {
                    let mut images = files(&entries, &dataset);
                    let mut counts = Counts {
                        remaining: 0,
                        completed: images.len().try_into().unwrap(),
                        failed: 0,
                        warning: 0,
                    };
                    if let Fault::Moves(tamper) = fault {
                        tamper(&mut images, &mut counts);
                    }
                    let pending = Counts {
                        remaining: counts.completed,
                        completed: 0,
                        ..counts
                    };
                    let mut answer = |status, counts: Counts| {
                        let counts = [
                            (tags::NUMBER_OF_REMAINING_SUBOPERATIONS, counts.remaining),
                            (tags::NUMBER_OF_COMPLETED_SUBOPERATIONS, counts.completed),
                            (tags::NUMBER_OF_FAILED_SUBOPERATIONS, counts.failed),
                            (tags::NUMBER_OF_WARNING_SUBOPERATIONS, counts.warning),
                        ];
                        let reply = reply_with(&request, status, &counts, None);
                        send(&mut association, reply);
                    };
                    answer(0xFF00, pending);
                    if !images.is_empty() {
                        store::store(&harness, &mut images).unwrap();
                    }
                    answer(last_status, counts);
                }
                command => panic!("{command:#x}"),
            }
        }
        if let Fault::Stored(tamper) = fault
            && received > before
        {
            tamper(&mut entries);
        }
    })
}

fn entry(request: &InMemDicomObject, dataset: InMemDicomObject) -> Entry {
    Entry {
        listed: dataset.clone(),
        file: Some(stored(request, dataset)),
    }
}

/// The images that have exactly these keys.
fn files(entries: &[Entry], query: &InMemDicomObject) -> Vec<Image> {
    let matches = entries
        .iter()
        .filter(|entry| is_asked_for(&entry.listed, query));
    matches.filter_map(|entry| entry.file.clone()).collect()
}

/// What a C-FIND finds in the images.
pub fn answers(images: &[&InMemDicomObject], query: &InMemDicomObject) -> Vec<InMemDicomObject> {
    let level = text(query, tags::QUERY_RETRIEVE_LEVEL).unwrap();
    let unique_key = match level.as_str() {
        "PATIENT" => tags::PATIENT_ID,
        "STUDY" => tags::STUDY_INSTANCE_UID,
        "SERIES" => tags::SERIES_INSTANCE_UID,
        "IMAGE" => tags::SOP_INSTANCE_UID,
        _ => panic!("{level}"),
    };
    let mut seen = BTreeSet::new();
    let mut answers = Vec::new();
    for &listed in images {
        if !seen.insert(text(listed, unique_key)) {
            continue;
        }
        // The values of an attribute in all images of the same study or series.
        let values = |parent, tag| {
            let images = images.iter();
            let related = images.filter(move |image| text(image, parent) == text(listed, parent));
            related.map(move |image| text(image, tag).unwrap())
        };
        let value = |tag| match tag {
            tags::QUERY_RETRIEVE_LEVEL => level.clone(),
            tags::SPECIFIC_CHARACTER_SET => UTF_8.to_owned(),
            tags::MODALITIES_IN_STUDY => {
                let modalities: BTreeSet<_> =
                    values(tags::STUDY_INSTANCE_UID, tags::MODALITY).collect();
                Vec::from_iter(modalities).join("\\")
            }
            tags::NUMBER_OF_STUDY_RELATED_SERIES => {
                let series = values(tags::STUDY_INSTANCE_UID, tags::SERIES_INSTANCE_UID);
                series.collect::<BTreeSet<_>>().len().to_string()
            }
            tags::NUMBER_OF_STUDY_RELATED_INSTANCES => {
                let images = values(tags::STUDY_INSTANCE_UID, tags::SOP_INSTANCE_UID);
                images.count().to_string()
            }
            tags::NUMBER_OF_SERIES_RELATED_INSTANCES => {
                let images = values(tags::SERIES_INSTANCE_UID, tags::SOP_INSTANCE_UID);
                images.count().to_string()
            }
            tag => text(listed, tag).unwrap_or_default(),
        };
        let is_match = |key: &DataElement<InMemDicomObject>| {
            let wanted = text(query, key.tag()).unwrap();
            key.tag() == tags::SPECIFIC_CHARACTER_SET
                || wanted.is_empty()
                || value(key.tag())
                    .split('\\')
                    .any(|value| is_match(key.vr(), &wanted, value))
        };
        if query.iter().all(is_match) {
            let tags = query.tags().chain([tags::SPECIFIC_CHARACTER_SET]);
            let elements = tags.map(|tag| element(tag, &value(tag)));
            answers.push(InMemDicomObject::from_element_iter(elements));
        }
    }
    answers
}

fn is_match(vr: VR, key: &str, value: &str) -> bool {
    match key.split_once('-') {
        Some((from, to)) if vr == VR::DA => {
            let day = |date: &str, or| match date {
                "" => or,
                date => date.parse::<u32>().unwrap(),
            };
            (day(from, 0)..=day(to, u32::MAX)).contains(&day(value, 0))
        }
        _ if vr == VR::UI => key == value,
        _ => fits(key, value),
    }
}

/// `*` stands for any text, and `?` for any character.
fn fits(pattern: &str, value: &str) -> bool {
    let value: Vec<_> = value.chars().collect();
    // Whether the pattern so far fits this many characters.
    let mut so_far = vec![false; value.len() + 1];
    so_far[0] = true;
    for wanted in pattern.chars() {
        if wanted == '*' {
            let shortest = so_far.iter().position(|&fits| fits);
            so_far[shortest.unwrap_or(value.len())..].fill(shortest.is_some());
        } else {
            for end in (0..value.len()).rev() {
                so_far[end + 1] = so_far[end] && (wanted == '?' || wanted == value[end]);
            }
            so_far[0] = false;
        }
    }
    so_far[value.len()]
}

/// Runs a check as `main` does. Returns the lines of the output and the result. The
/// UIDs of the known set are replaced by numbers, such as #0 for the first study, the
/// first series and the first image. No line may have the name or the ID of a patient.
fn run_against(fault: Fault, check: Check, accepted: &Pacs) -> (Vec<String>, Result<(), Error>) {
    let receiver = Receiver::listen(accepted, "127.0.0.1:0").unwrap();
    let harness = Pacs {
        addr: receiver.addr.to_string(),
        called_ae: accepted.calling_ae.clone(),
        ..accepted.clone()
    };
    let pacs = Pacs {
        addr: liar(fault, harness).addr,
        ..accepted.clone()
    };
    let set = KnownSet::new();
    let mut numbers = Vec::new();
    for tag in [
        tags::STUDY_INSTANCE_UID,
        tags::SERIES_INSTANCE_UID,
        tags::SOP_INSTANCE_UID,
    ] {
        let mut uids: Vec<_> = set.images.iter().map(|it| text(&it.dataset, tag)).collect();
        uids.dedup();
        let uids = uids.into_iter().flatten().enumerate();
        numbers.extend(uids.map(|(number, uid)| (uid, format!("#{number}"))));
    }
    let lines = RefCell::new(Vec::new());
    let private = [tags::PATIENT_NAME, tags::PATIENT_ID];
    let private = private.map(|tag| {
        let values = set.images.iter().map(|it| text(&it.dataset, tag).unwrap());
        values.collect::<Vec<_>>()
    });
    let receiver = matches!(check, Check::Move).then_some(&receiver);
    let say = |mut line: String| {
        let mut private = private.iter().flatten();
        assert!(!private.any(|value| line.contains(value)), "{line}");
        for (uid, number) in &numbers {
            line = line.replace(uid, number);
        }
        lines.borrow_mut().push(plain(&line));
    };
    let mut output = Output::new(&pacs, &say);
    let result = run(&pacs, check, receiver, set, &mut output);
    let real_images = false;
    let settings = match check {
        Check::Store => Settings::Store { real_images },
        Check::Find => Settings::Find { real_images },
        Check::Move => Settings::Move {
            real_images,
            listen: Private::new().text("127.0.0.1:0"),
        },
    };
    let check = saved::save_check(output, settings, &result);
    let json = serde_json::to_string(&check).unwrap();
    let mut private = private.iter().flatten();
    assert!(!private.any(|value| json.contains(value)), "{json}");
    // The same problems as in the output, in the same order.
    let lines = lines.into_inner();
    let mut said = lines.iter();
    for problem in &check.problems {
        let mut message = format!("dcm4chee: {}", problem.message);
        for (uid, number) in &numbers {
            message = message.replace(uid, number);
        }
        assert!(said.any(|line| line.trim_end() == message), "{message}");
    }
    let wrong = match result {
        Err(Error::Differences { count, .. }) => count,
        _ => check.problems.len(),
    };
    assert_eq!(check.problems.len(), wrong);
    (lines, result)
}

/// For the PACS that keeps to the standard.
pub fn nothing_accepted() -> Pacs {
    pacs(String::new())
}

#[test]
fn honest() {
    for (check, queries) in [(Check::Store, 75), (Check::Find, 278), (Check::Move, 38)] {
        let (said, result) = run_against(Fault::Nothing, check, &nothing_accepted());
        assert_eq!(
            said,
            [
                "dcm4chee: confirmed 75 of 75 images".to_owned(),
                format!("dcm4chee: answered {queries} queries"),
            ]
        );
        result.unwrap();
    }
}

/// What a check should say about a fault. `*` stands for any text.
type Said = (Check, &'static [&'static str]);

/// The first study of the set has five images in two series, of three and two.
const CASES: &[(&str, Fault, &[Said])] = &[
    (
        "refuses an image",
        Fault::Replies(|number| if number == 0 { 0xA700 } else { 0 }),
        &[(Check::Store, &["refused image #0 with status 0xA700"])],
    ),
    (
        "refuses everything",
        Fault::Replies(|_| 0xA700),
        &[(
            Check::Store,
            &[
                "refused image #* with status 0xA700",
                "stored nothing, so there is nothing to check",
            ],
        )],
    ),
    (
        "confirms every image, but stores none",
        Fault::Stored(Vec::clear),
        &[(Check::Store, &["finding image #*: image #* is missing"])],
    ),
    (
        "loses an image",
        Fault::Stored(|entries| {
            entries.remove(0);
        }),
        &[
            (Check::Store, &["finding image #0: image #0 is missing"]),
            (
                Check::Find,
                &[
                    "finding image #0: image #0 is missing",
                    "finding all images of series #0: image #0 is missing",
                    r#"finding *: series #0: NumberOfSeriesRelatedInstances should be "3", but is "2""#,
                    r#"finding *: study #0: NumberOfStudyRelatedInstances should be "5", but is "4""#,
                ],
            ),
            (
                Check::Move,
                &[
                    "moving study #0: image #0 is missing",
                    "moving series #0: image #0 is missing",
                    "moving image #0: image #0 is missing",
                ],
            ),
        ],
    ),
    (
        "loses an image, but still lists it",
        Fault::Stored(|entries| entries[0].file = None),
        &[
            // They only see what the PACS says that it has.
            (Check::Store, &[]),
            (Check::Find, &[]),
            (
                Check::Move,
                &[
                    "moving study #0: image #0 is missing",
                    "moving series #0: image #0 is missing",
                    "moving image #0: image #0 is missing",
                ],
            ),
        ],
    ),
    (
        "gives an image another UID",
        Fault::Stored(|entries| {
            let Entry { listed, file } = &mut entries[0];
            let file = file.as_mut().unwrap();
            file.instance_uid = "1.2.3".to_owned();
            for dataset in [listed, &mut file.dataset] {
                dataset.put(element(tags::SOP_INSTANCE_UID, "1.2.3"));
            }
        }),
        &[
            (Check::Store, &["finding image #0: image #0 is missing"]),
            (
                Check::Find,
                &[
                    "finding image #0: image #0 is missing",
                    "finding all images of series #0: image #0 is missing",
                    r#"finding all images of series #0: image "1.2.3" should not be there"#,
                ],
            ),
            (
                Check::Move,
                &[
                    "moving study #0: image #0 is missing",
                    r#"moving study #0: image "1.2.3" should not be there"#,
                    "moving series #0: image #0 is missing",
                    r#"moving series #0: image "1.2.3" should not be there"#,
                    "moving image #0: image #0 is missing",
                ],
            ),
        ],
    ),
    (
        "lists a wrong instance number",
        Fault::Stored(|entries| {
            entries[0].listed.put(element(tags::INSTANCE_NUMBER, "7"));
        }),
        &[(
            Check::Store,
            &[r#"finding image #0: image #0: InstanceNumber should be "1", but is "7""#],
        )],
    ),
    (
        "leaves out a match",
        Fault::Answers(|query, answers| {
            if text(query, tags::STUDY_DATE).as_deref() == Some("20211130") {
                answers.remove(0);
            }
        }),
        &[(
            Check::Find,
            &["finding studies with StudyDate 20211130: study #1 is missing"],
        )],
    ),
    (
        "takes the end of a date range for the day after it",
        Fault::Answers(|query, answers| {
            if let Some((_, to)) = text(query, tags::STUDY_DATE)
                .unwrap_or_default()
                .split_once('-')
            {
                answers.retain(|answer| text(answer, tags::STUDY_DATE).unwrap() != to);
            }
        }),
        &[(
            Check::Find,
            &["finding studies with StudyDate 20190314-20211130: study #* is missing"],
        )],
    ),
    (
        "invents a match",
        Fault::Answers(|query, answers| {
            if text(query, tags::MODALITIES_IN_STUDY).as_deref() == Some("XA") {
                answers.push(InMemDicomObject::from_element_iter([
                    element(tags::QUERY_RETRIEVE_LEVEL, "STUDY"),
                    element(tags::STUDY_INSTANCE_UID, "1.2.3"),
                ]));
            }
        }),
        &[(
            Check::Find,
            &[r#"finding studies with ModalitiesInStudy XA: study "1.2.3" should not be there"#],
        )],
    ),
    (
        "invents a patient",
        Fault::Answers(|query, answers| {
            if text(query, tags::PATIENT_NAME).as_deref() == Some("NOBODY^*")
                && text(query, tags::QUERY_RETRIEVE_LEVEL).as_deref() == Some("PATIENT")
            {
                answers.push(InMemDicomObject::from_element_iter([
                    element(tags::QUERY_RETRIEVE_LEVEL, "PATIENT"),
                    element(tags::PATIENT_NAME, "NOBODY^SECRET"),
                    element(tags::PATIENT_ID, "SECRET"),
                ]));
            }
        }),
        &[(
            Check::Find,
            &[
                "finding patients by a name that nobody has: a patient that wasn't asked for \
                 should not be there",
            ],
        )],
    ),
    (
        "answers twice",
        Fault::Answers(|query, answers| {
            if text(query, tags::STUDY_ID).as_deref() == Some("2") {
                answers.push(answers[0].clone());
            }
        }),
        &[(
            Check::Find,
            &["finding studies with StudyID 2: study #1 came more than once"],
        )],
    ),
    (
        "says in its first answer that it ignores a key, but not in the others",
        Fault::Pending(|number| if number == 0 { 0xFF01 } else { 0xFF00 }),
        &[
            // It gets one answer to each of its queries.
            (Check::Store, &[]),
            (
                Check::Find,
                &[
                    "finding all *: * answers have status 0xFF00 instead of 0xFF01, though the \
                     PACS doesn't support every key",
                    "finding CT series of *: 1 of 2 answers have status 0xFF00 instead of 0xFF01, \
                     though the PACS doesn't support every key",
                    "finding studies *: * answers have status 0xFF00 instead of 0xFF01, though \
                     the PACS doesn't support every key",
                    "finding patients *: 1 of 2 answers have status 0xFF00 instead of 0xFF01, \
                     though the PACS doesn't support every key",
                ],
            ),
        ],
    ),
    (
        "takes Hebrew names for Latin-1",
        Fault::Stored(|entries| {
            let latin = |letter: char| match u32::from(letter) {
                code @ 0x05D0..=0x05EA => char::from_u32(code - 0x05D0 + 0xE0).unwrap(),
                _ => letter,
            };
            // Those of a single patient.
            for Entry { listed, .. } in &mut entries[15..30] {
                change(listed, tags::PATIENT_NAME, |name| {
                    name.chars().map(latin).collect()
                });
            }
        }),
        &[(
            Check::Find,
            &[
                "finding *: study #*: PatientName is garbled: none of its 9 non-ASCII characters \
                 came back",
                "finding *: the patient of study #3: PatientName is garbled: none of its 9 \
                 non-ASCII characters came back",
                "finding patients by a Hebrew name, asking in *: the patient of study #3 is \
                 missing",
                "finding studies by a Hebrew name, asking in *: study #* is missing",
            ],
        )],
    ),
    (
        "lists a Hebrew name backwards",
        Fault::Answers(|_, answers| {
            for answer in answers {
                let is_first = text(answer, tags::STUDY_INSTANCE_UID).is_none();
                if is_first && text(answer, tags::PATIENT_BIRTH_DATE).as_deref() == Some("19480514")
                {
                    change(answer, tags::PATIENT_NAME, |name| {
                        name.chars().rev().collect()
                    });
                }
            }
        }),
        &[(
            Check::Find,
            &["finding *: the patient of study #3: PatientName is wrong from character 1 on"],
        )],
    ),
    (
        "sends Hebrew in ISO 8859-8, but calls it UTF-8",
        Fault::Answers(|query, answers| {
            if text(query, tags::SPECIFIC_CHARACTER_SET).as_deref() == Some(HEBREW) {
                let codec = SpecificCharacterSet::from_code(HEBREW).unwrap();
                let name = text(&answers[0], tags::PATIENT_NAME).unwrap();
                let name = PrimitiveValue::from(codec.encode(&name).unwrap());
                answers[0].put(DataElement::new(tags::PATIENT_NAME, VR::PN, name));
            }
        }),
        &[(
            Check::Find,
            &[
                "finding patients by a Hebrew name, asking in ISO 8859-8: the patient of study \
                 #3: PatientName is garbled: none of its 9 non-ASCII characters came back",
                "finding studies by a Hebrew name, asking in ISO 8859-8: study #3: PatientName is \
                 garbled: none of its 9 non-ASCII characters came back",
            ],
        )],
    ),
    (
        "garbles a Japanese name",
        Fault::Stored(|entries| {
            let image = entries[45].file.as_mut().unwrap();
            change(&mut image.dataset, tags::PATIENT_NAME, |name| {
                name.replace(|letter: char| !letter.is_ascii(), "?")
            });
        }),
        &[(
            Check::Move,
            &[
                "moving study #9: image #45: PatientName is garbled: none of its 10 non-ASCII characters \
                 came back",
            ],
        )],
    ),
    (
        "changes a pixel",
        Fault::Stored(|entries| {
            let image = entries[0].file.as_mut().unwrap();
            let mut pixels = pixels(image);
            pixels[100] ^= 1;
            set_pixels(image, pixels);
        }),
        &[(
            Check::Move,
            &["moving *: image #0: PixelData is wrong from byte 101 on"],
        )],
    ),
    (
        "changes an attribute",
        Fault::Stored(|entries| {
            let image = entries[0].file.as_mut().unwrap();
            image.dataset.put(element(tags::STUDY_DATE, "20190315"));
        }),
        &[(
            Check::Move,
            &[r#"moving *: image #0: StudyDate should be "20190314", but is "20190315""#],
        )],
    ),
    (
        "drops an attribute",
        Fault::Stored(|entries| {
            let image = entries[0].file.as_mut().unwrap();
            image.dataset.remove_element(tags::CONVERSION_TYPE);
        }),
        &[(
            Check::Move,
            &["moving *: image #0: ConversionType is missing"],
        )],
    ),
    (
        "adds an attribute",
        Fault::Stored(|entries| {
            let image = entries[0].file.as_mut().unwrap();
            let name = element(tags::INSTITUTION_NAME, "SECRET");
            image.dataset.put(name);
        }),
        &[(
            Check::Move,
            &["moving *: image #0: InstitutionName was added"],
        )],
    ),
    (
        "files an image under another patient",
        Fault::Stored(|entries| {
            let other = text(&entries[15].listed, tags::PATIENT_ID).unwrap();
            let image = entries[0].file.as_mut().unwrap();
            image.dataset.put(element(tags::PATIENT_ID, &other));
        }),
        &[(
            Check::Move,
            &["moving *: image #0: PatientID is wrong from character 15 on"],
        )],
    ),
    (
        "sends the file of another image, under the right UID",
        Fault::Stored(|entries| {
            let other = entries[1].file.clone().unwrap().dataset;
            entries[0].file.as_mut().unwrap().dataset = other;
        }),
        &[(
            Check::Move,
            &[
                r##"moving *: image #0: SOPInstanceUID should be "#0", but is "#1""##,
                r#"moving *: image #0: InstanceNumber should be "1", but is "2""#,
                "moving *: image #0: PixelData is wrong from byte 1 on",
            ],
        )],
    ),
    (
        "sends another image instead",
        Fault::Stored(|entries| entries[0].file = entries[1].file.clone()),
        &[(
            Check::Move,
            &[
                "moving *: image #0 is missing",
                "moving study #0: image #1 came more than once",
                "moving series #0: image #1 came more than once",
                r##"moving image #0: image "#1" should not be there"##,
            ],
        )],
    ),
    (
        "mixes up the pixels of two images",
        Fault::Stored(|entries| {
            let [first, second] = [0, 1].map(|at| pixels(entries[at].file.as_ref().unwrap()));
            set_pixels(entries[0].file.as_mut().unwrap(), second);
            set_pixels(entries[1].file.as_mut().unwrap(), first);
        }),
        &[(
            Check::Move,
            &[
                "moving *: image #0: PixelData is wrong from byte 1 on",
                "moving *: image #1: PixelData is wrong from byte 1 on",
            ],
        )],
    ),
    (
        "sends an image as another SOP class",
        Fault::Stored(|entries| {
            entries[0].file.as_mut().unwrap().sop_class = uids::CT_IMAGE_STORAGE.to_owned();
        }),
        &[(
            Check::Move,
            &[
                r#"moving *: image #0: AffectedSOPClassUID should be "1.2.840.10008.5.1.4.1.1.7", but is "1.2.840.10008.5.1.4.1.1.2""#,
            ],
        )],
    ),
    (
        "says that it failed",
        Fault::EndsWith(0xB000),
        &[
            (
                Check::Store,
                &["finding image #*: failed with status 0xB000"],
            ),
            (Check::Move, &["moving *: failed with status 0xB000"]),
        ],
    ),
    (
        "sends an image twice",
        Fault::Moves(|images, counts| {
            if are_first(images, 5) {
                images.push(images[0].clone());
                counts.completed += 1;
            }
        }),
        &[(
            Check::Move,
            &["moving study #0: image #0 came more than once"],
        )],
    ),
    (
        "sends an image that nobody asked for",
        Fault::Moves(|images, counts| {
            if images.is_empty() {
                let mut image = KnownSet::new().images.remove(0);
                image.instance_uid = "1.2.3".to_owned();
                images.push(image);
                counts.completed += 1;
            }
        }),
        &[(
            Check::Move,
            &[r#"moving a study with an unknown UID: image "1.2.3" should not be there"#],
        )],
    ),
    (
        "counts an image that it sent as failed",
        Fault::Moves(|images, counts| {
            if are_first(images, 3) {
                counts.completed -= 1;
                counts.failed += 1;
            }
        }),
        &[(
            Check::Move,
            &[
                "moving series #0: 3 images arrived, but the final reply counts 2 completed, 1 \
                 failed, 0 with a warning and 0 remaining",
            ],
        )],
    ),
    (
        "counts an image that it didn't send",
        Fault::Moves(|images, _| {
            if are_first(images, 3) {
                images.remove(0);
            }
        }),
        &[(
            Check::Move,
            &[
                "moving series #0: 2 images arrived, but the final reply counts 3 completed, 0 \
                 failed, 0 with a warning and 0 remaining",
                "moving series #0: image #0 is missing",
            ],
        )],
    ),
    (
        "says that it sent the images, but never connects",
        Fault::Moves(|images, _| images.clear()),
        &[(
            Check::Move,
            &[
                "moving *: 0 images arrived, but the final reply counts * completed, 0 failed, 0 \
                 with a warning and 0 remaining",
                "moving *: none of the * images arrived, and the PACS has never connected to \
                 DAMSEL_E2E at 127.0.0.1:*",
            ],
        )],
    ),
];

/// Whether these are the images of the first patient, and as many.
fn are_first(images: &[Image], count: usize) -> bool {
    let name = |image: &Image| text(&image.dataset, tags::PATIENT_NAME);
    images.len() == count && name(&images[0]).as_deref() == Some("FAKE^ALICE")
}

fn change(dataset: &mut InMemDicomObject, tag: Tag, change: impl Fn(&str) -> String) {
    let value = change(&text(dataset, tag).unwrap());
    dataset.put(element(tag, &value));
}

fn pixels(image: &Image) -> Vec<u8> {
    let pixels = image.dataset.get(tags::PIXEL_DATA).unwrap();
    pixels.to_bytes().unwrap().into_owned()
}

fn set_pixels(image: &mut Image, pixels: Vec<u8>) {
    let pixels = PrimitiveValue::from(pixels);
    image
        .dataset
        .put(DataElement::new(tags::PIXEL_DATA, VR::OW, pixels));
}

/// What is wrong with what the harness said about a fault.
fn mistakes(fault: Fault, check: Check, accepted: &Pacs, expected: &[&str]) -> Vec<String> {
    let (mut said, result) = run_against(fault, check, accepted);
    let last = said.pop().unwrap_or_default();
    let mut mistakes = Vec::new();
    if !last.contains(": answered ") {
        mistakes.push(format!("didn't get to the end, but to {last:?}"));
    }
    said.retain(|line| !line.contains(": confirmed "));
    let failed = match result {
        Ok(()) => 0,
        Err(Error::Differences { count, .. }) => count,
        Err(error) => {
            mistakes.push(format!("failed with {error:?}"));
            0
        }
    };
    if failed != said.len() {
        mistakes.push(format!(
            "said {} things, but failed for {failed}",
            said.len()
        ));
    }
    let is_expected = |line: &str, expected: &str| fits(&format!("dcm4chee: {expected}"), line);
    for expected in expected {
        if !said.iter().any(|line| is_expected(line, expected)) {
            mistakes.push(format!("didn't say {expected:?}"));
        }
    }
    for line in said {
        if !expected.iter().any(|expected| is_expected(&line, expected)) {
            mistakes.push(format!("should not have said {line:?}"));
        }
    }
    mistakes
}

#[test]
fn hangs_up_while_storing() {
    let (said, result) = run_against(Fault::HangsUp(2), Check::Store, &nothing_accepted());
    assert_eq!(said, ["dcm4chee: confirmed 2 of 75 images"]);
    let error = result.unwrap_err();
    assert!(matches!(error, Error::Association { .. }), "{error:?}");
}

/// Runs a check against every fault that the table lists for it.
fn catches_faults(check: Check, accepted: &Pacs) {
    let mut wrong = String::new();
    for (name, fault, said) in CASES {
        for (_, expected) in said.iter().filter(|(by, _)| *by == check) {
            for mistake in mistakes(*fault, check, accepted, expected) {
                wrong += &format!("a PACS that {name}: {mistake}\n");
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn store_catches_faults() {
    catches_faults(Check::Store, &nothing_accepted());
}

#[test]
fn find_catches_faults() {
    catches_faults(Check::Find, &nothing_accepted());
}

#[test]
fn move_catches_faults() {
    catches_faults(Check::Move, &nothing_accepted());
}

/// What we accept from dcm4chee, the one whose images may come back different, doesn't
/// hide any of the faults.
#[test]
fn accepts_no_faults() {
    catches_faults(Check::Move, &Pacs::profile(PacsName::Dcm4chee));
}
