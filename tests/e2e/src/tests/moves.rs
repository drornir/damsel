//! Fake PACSs that send images back with C-MOVE.

use std::{
    cell::RefCell,
    net::SocketAddr,
    time::{Duration, Instant},
};

use dicom_core::value::DataSetSequence;
use dicom_ul::ClientAssociationOptions;

use super::{
    formats::{Case, color_cases, gray_cases},
    *,
};

/// The numbers of images that a fake PACS says are completed, failed and remaining.
type Counts = (usize, usize, usize);

/// A PACS that stores the images of the set.
struct Fake {
    set: KnownSet,
    receiver: Receiver,
    pacs: Pacs,
    /// What came up in the last check.
    accepted: RefCell<Vec<pacs::Accepted>>,
}

/// `answer` gets the images that were asked for and a way to send images to the
/// harness. It returns the status to end with, and the counts of each reply.
fn fake(
    answer: impl Fn(Vec<Image>, &dyn Fn(&mut [Image])) -> (u16, Vec<Counts>) + Send + 'static,
) -> Fake {
    let set = confirmed_set();
    let receiver = Receiver::listen(&pacs("not used".to_owned()), "127.0.0.1:0").unwrap();
    let harness = harness(receiver.addr);
    let images = set.images.clone();
    let pacs = fake_pacs(move |mut association| {
        while let Some((request, identifier)) = receive(&mut association) {
            let destination = text(&request, tags::MOVE_DESTINATION);
            assert_eq!(destination.as_deref(), Some("DAMSEL_E2E"));
            let is_match = |image: &&Image| is_asked_for(&image.dataset, &identifier);
            let matches = images.iter().filter(is_match).cloned().collect();
            let (status, mut replies) = answer(matches, &|images| {
                store::store(&harness, images).unwrap();
                assert!(images.iter().all(|image| image.reply == Some(0)));
            });
            let last = replies.pop();
            let counts = |(completed, failed, remaining): Counts| {
                [
                    (tags::NUMBER_OF_COMPLETED_SUBOPERATIONS, completed),
                    (tags::NUMBER_OF_FAILED_SUBOPERATIONS, failed),
                    (tags::NUMBER_OF_REMAINING_SUBOPERATIONS, remaining),
                ]
                .map(|(tag, count)| (tag, u16::try_from(count).unwrap()))
            };
            for pending in replies {
                let reply = reply_with(&request, 0xFF00, &counts(pending), None);
                send(&mut association, reply);
            }
            match last {
                Some(last) => {
                    let reply = reply_with(&request, status, &counts(last), None);
                    send(&mut association, reply);
                }
                // Say nothing until the harness gives up.
                None => {
                    let _ = association.receive();
                    return;
                }
            }
        }
    });
    Fake {
        set,
        receiver,
        pacs,
        accepted: RefCell::default(),
    }
}

/// The harness, as the fake PACS sends images to it.
pub fn harness(addr: SocketAddr) -> Pacs {
    Pacs {
        addr: addr.to_string(),
        called_ae: "DAMSEL_E2E".to_owned(),
        calling_ae: "FAKE".to_owned(),
        ..pacs(String::new())
    }
}

/// Changes the images before it sends them, and counts those that it sent.
fn tampering(tamper: impl Fn(&mut Vec<Image>) + Send + 'static) -> Fake {
    fake(move |mut images, send| {
        tamper(&mut images);
        send(&mut images);
        (0, vec![(images.len(), 0, 0)])
    })
}

impl Fake {
    fn check(&self, queries: &[Query]) -> (Vec<String>, Result<usize, Error>) {
        let mut said = Vec::new();
        let mut not_compared = 0;
        let mut accepted = self.accepted.borrow_mut();
        accepted.clear();
        let result = retrieve::check(
            &self.pacs,
            &self.receiver,
            queries,
            self.set.images.iter(),
            &mut |finding| match finding {
                Finding::Wrong(difference) => said.push(difference.to_string()),
                Finding::NotCompared(_) => not_compared += 1,
                Finding::Accepted(it) => accepted.push(it),
                Finding::Asked | Finding::Answered => {}
            },
        );
        (said, result.map(|()| not_compared))
    }

    /// The kinds of accepted differences that came up in the last check, and with which
    /// attributes.
    fn accepted(&self) -> Vec<(AcceptedKind, Option<Tag>)> {
        let accepted = self.accepted.borrow();
        accepted.iter().map(|it| (it.kind, it.tag)).collect()
    }

    /// Moves the series of the first three images, and returns what the harness says
    /// about it.
    fn move_series(&self) -> (Vec<String>, Result<usize, Error>) {
        let (said, result) = self.check(&[self.series()]);
        let doing = format!("moving {}: ", self.series().name);
        let said = said
            .iter()
            .map(|line| line.strip_prefix(&doing).unwrap().to_owned())
            .collect();
        (said, result)
    }

    fn series(&self) -> Query {
        queries::moves(self.set.images.iter().take(3)).remove(1)
    }

    fn uid(&self, index: usize) -> &str {
        &self.set.images[index].instance_uid
    }
}

#[test]
fn right_images() {
    let fake = fake(|mut images, send| {
        let count = images.len();
        if count == 0 {
            return (0xC000, vec![(0, 0, 0)]);
        }
        send(&mut images);
        (0, vec![(0, 0, count), (1, 0, count - 1), (count, 0, 0)])
    });
    let queries = queries::moves(fake.set.images.iter());
    for level in [Level::Study, Level::Series, Level::Image] {
        let count = queries.iter().filter(|query| query.level == level).count();
        assert!(count > 3, "{count} {level:?}");
    }
    let (said, result) = fake.check(&queries);
    result.unwrap();
    assert!(said.is_empty(), "{said:?}");
}

#[test]
fn missing_image() {
    let fake = tampering(|images| {
        images.remove(1);
    });
    let (said, _) = fake.move_series();
    assert_eq!(said, [format!("image {} is missing", fake.uid(1))]);
}

#[test]
fn extra_image() {
    let fake = tampering(|images| {
        let mut extra = images[0].clone();
        extra.instance_uid = "1.2.3".to_owned();
        images.push(extra);
    });
    let (said, _) = fake.move_series();
    assert_eq!(said, [r#"image "1.2.3" should not be there"#]);
}

#[test]
fn repeated_image() {
    let fake = tampering(|images| images.push(images[0].clone()));
    let (said, _) = fake.move_series();
    assert_eq!(said, [format!("image {} came more than once", fake.uid(0))]);
}

#[test]
fn changed_attributes() {
    type Tamper = fn(&mut InMemDicomObject);
    let cases: [(Tamper, &str); 7] = [
        (
            |it| {
                it.update_value(tags::PIXEL_DATA, |pixels| {
                    let mut bytes = pixels.primitive().unwrap().to_bytes().into_owned();
                    bytes[100] ^= 1;
                    *pixels = PrimitiveValue::from(bytes).into();
                });
            },
            "PixelData is wrong from byte 101 on",
        ),
        (
            |it| {
                it.update_value(tags::PIXEL_DATA, |pixels| pixels.truncate(64));
            },
            "PixelData is wrong from byte 65 on, and has 64 bytes instead of 4096",
        ),
        (
            |it| {
                it.put(number(tags::ROWS, 65));
            },
            r#"Rows should be "64", but is "65""#,
        ),
        (
            |it| {
                it.put(element(tags::STUDY_DESCRIPTION, ""));
            },
            "StudyDescription came back empty",
        ),
        (
            |it| {
                it.put(element(tags::PATIENT_NAME, "FAKE^ALICF"));
            },
            "PatientName is wrong from character 10 on",
        ),
        (
            |it| {
                it.put(element(tags::ISSUER_OF_PATIENT_ID, "SECRET"));
            },
            "IssuerOfPatientID was added",
        ),
        (
            |it| {
                it.remove_element(tags::PATIENT_ORIENTATION);
            },
            "PatientOrientation is missing",
        ),
    ];
    for (tamper, what) in cases {
        let mut fake = tampering(move |images| tamper(&mut images[2].dataset));
        let (said, _) = fake.move_series();
        assert_eq!(said, [format!("image {}: {what}", fake.uid(2))]);

        // Only the added one can be accepted.
        let added = (
            AcceptedKind::AddedAttribute,
            Some(tags::ISSUER_OF_PATIENT_ID),
        );
        assert!(fake.accepted().is_empty());
        fake.pacs.added_attributes = &[tags::ISSUER_OF_PATIENT_ID];
        let (said, _) = fake.move_series();
        let is_added = what.ends_with("was added");
        assert_eq!(said.is_empty(), is_added, "{said:?}");
        assert_eq!(fake.accepted(), Vec::from_iter(is_added.then_some(added)));
    }
}

/// A PACS may change an attribute if that is accepted, and it says what was there.
#[test]
fn recorded_change() {
    let changed = (AcceptedKind::ChangedAttribute, Some(tags::STUDY_TIME));
    let originals = (
        AcceptedKind::OriginalsAdded,
        Some(tags::ORIGINAL_ATTRIBUTES_SEQUENCE),
    );
    for (original, accepted, differences, came_up) in [
        (
            Some("093000"),
            &[tags::STUDY_TIME][..],
            0,
            vec![changed, originals],
        ),
        (Some("093000"), &[tags::STUDY_DATE], 1, vec![originals]),
        (Some("093000"), &[], 2, vec![]),
        (Some("093001"), &[tags::STUDY_TIME], 1, vec![originals]),
        (None, &[tags::STUDY_TIME], 1, vec![]),
    ] {
        let mut fake = tampering(move |images| {
            let image = &mut images[2].dataset;
            image.put(element(tags::STUDY_TIME, "120000"));
            let Some(original) = original else { return };
            let sequence = |tag, item| {
                let items = DataSetSequence::from(vec![item]);
                InMemDicomObject::from_element_iter([DataElement::new(tag, VR::SQ, items)])
            };
            let original =
                InMemDicomObject::from_element_iter([element(tags::STUDY_TIME, original)]);
            let change = sequence(tags::MODIFIED_ATTRIBUTES_SEQUENCE, original);
            let changes = sequence(tags::ORIGINAL_ATTRIBUTES_SEQUENCE, change);
            changes.into_iter().for_each(|change| {
                image.put(change);
            });
        });
        fake.pacs.changed_attributes = accepted;
        let (said, _) = fake.move_series();
        assert_eq!(said.len(), differences, "{said:?}");
        assert_eq!(fake.accepted(), came_up);
    }
}

/// Puts the pixels and what describes them into the image.
fn put_pixels(image: &mut Image, case: &Case) {
    image.transfer_syntax = case.format;
    for element in &case.dataset {
        image.dataset.put(element.clone());
    }
}

/// A PACS may send an image back in another format, as long as the pixels are the same.
#[test]
fn another_format() {
    let same = |_: &mut Case| {};
    let wrong_pixel = |case: &mut Case| case.tamper(|pixels| pixels[24] ^= 1);
    let cut = |case: &mut Case| case.tamper(|pixels| pixels.truncate(66));
    let relabel = |format| move |case: &mut Case| case.format = transfer_syntax(format);
    let recolor = |case: &mut Case| {
        let element = element(tags::PHOTOMETRIC_INTERPRETATION, "MONOCHROME1");
        case.dataset.put(element);
    };
    let [uncompressed, jpeg, rle] = [0, 1, 2];
    type Tamper<'a> = &'a (dyn Fn(&mut Case) + Sync);
    let cases: [(usize, usize, Tamper, Option<&str>); 11] = [
        (jpeg, uncompressed, &same, None),
        (jpeg, rle, &same, None),
        (uncompressed, rle, &same, None),
        (jpeg, jpeg, &relabel(uids::JPEG_LOSSLESS), None),
        (
            jpeg,
            uncompressed,
            &wrong_pixel,
            Some("PixelData is wrong from byte 25 on"),
        ),
        (
            rle,
            uncompressed,
            &wrong_pixel,
            Some("PixelData is wrong from byte 25 on"),
        ),
        (
            jpeg,
            uncompressed,
            &recolor,
            Some(r#"PhotometricInterpretation should be "MONOCHROME2", but is "MONOCHROME1""#),
        ),
        (
            jpeg,
            uncompressed,
            &cut,
            Some("can't be read: the pixels can't be decoded"),
        ),
        // Nobody can read pixels that are labelled as another kind of compression.
        (
            jpeg,
            jpeg,
            &relabel(uids::JPEG2000_LOSSLESS),
            Some(
                r#"TransferSyntaxUID should be "1.2.840.10008.1.2.4.70", but is "1.2.840.10008.1.2.4.90""#,
            ),
        ),
        // We have no decoder for that one.
        (
            jpeg,
            jpeg,
            &relabel(uids::JPEGLS_LOSSLESS),
            Some(
                r#"TransferSyntaxUID should be "1.2.840.10008.1.2.4.70", but is "1.2.840.10008.1.2.4.80""#,
            ),
        ),
        // That one may lose something.
        (
            uncompressed,
            jpeg,
            &relabel(uids::JPEG_BASELINE8_BIT),
            Some(
                r#"TransferSyntaxUID should be "1.2.840.10008.1.2.1", but is "1.2.840.10008.1.2.4.50""#,
            ),
        ),
    ];
    for (index, (sent, got, tamper, expected)) in cases.into_iter().enumerate() {
        let formats = gray_cases();
        let mut back = formats[got].clone();
        tamper(&mut back);
        let mut fake = tampering(move |images| put_pixels(&mut images[2], &back));
        put_pixels(&mut fake.set.images[2], &formats[sent]);
        let (said, not_compared) = fake.move_series();
        assert_eq!(not_compared.unwrap(), 0, "{index}");
        match (expected, &said[..]) {
            (None, []) => {}
            (Some(expected), [said]) if said.contains(expected) => {}
            _ => panic!("{index}: {said:?}"),
        }
    }
}

/// Lossy formats decode a bit differently everywhere, so of these pixels only the size
/// counts, and the harness says that it didn't compare them.
#[test]
fn lossy_format() {
    let gray = || (gray_cases(), 1, uids::JPEG_EXTENDED12_BIT);
    // We have a decoder for this one, but the PACS may have another.
    let color = || (color_cases(), 4, uids::JPEG2000);
    for ((formats, index, format), length, differences) in
        [(gray(), 140, 0), (gray(), 138, 1), (color(), 106, 0)]
    {
        let mut back = formats[0].clone();
        back.tamper(|pixels| {
            pixels[24] ^= 1;
            pixels.truncate(length);
        });
        let mut fake = tampering(move |images| put_pixels(&mut images[2], &back));
        let mut lossy = formats[index].clone();
        lossy.format = transfer_syntax(format);
        put_pixels(&mut fake.set.images[2], &lossy);
        let (said, not_compared) = fake.move_series();
        assert_eq!(said.len(), differences, "{said:?}");
        assert_eq!(not_compared.unwrap(), 1 - differences);
    }
}

/// Compressing an image again may not lose anything more.
#[test]
fn lossy_twice() {
    let mut lossy = gray_cases().remove(1);
    lossy.format = transfer_syntax(uids::JPEG_EXTENDED12_BIT);
    let mut back = lossy.clone();
    back.tamper(|bytes| bytes[60] ^= 1);
    let mut fake = tampering(move |images| put_pixels(&mut images[2], &back));
    put_pixels(&mut fake.set.images[2], &lossy);
    let (said, _) = fake.move_series();
    assert_eq!(
        said,
        [format!("image {}: PixelData is different", fake.uid(2))]
    );
}

/// RGB is stored in another way in some formats, and the attributes say so.
#[test]
fn another_color_format() {
    let planar = |it: &mut Case, value| {
        it.dataset.put(number(tags::PLANAR_CONFIGURATION, value));
    };
    let colors = |it: &mut Case, value| {
        it.dataset
            .put(element(tags::PHOTOMETRIC_INTERPRETATION, value));
    };
    let formats = color_cases();
    let [mut uncompressed, mut rle, mut jpeg2000] = [0, 3, 4].map(|at| formats[at].clone());
    planar(&mut uncompressed, 0);
    planar(&mut rle, 1);
    colors(&mut uncompressed, "RGB");
    colors(&mut rle, "RGB");
    colors(&mut jpeg2000, "YBR_RCT");
    let mut mislabelled = uncompressed.clone();
    colors(&mut mislabelled, "YBR_RCT");
    for (sent, got, differences) in [
        (&uncompressed, &rle, 0),
        (&uncompressed, &jpeg2000, 0),
        (&jpeg2000, &uncompressed, 0),
        (&rle, &mislabelled, 1),
    ] {
        let back = got.clone();
        let mut fake = tampering(move |images| put_pixels(&mut images[2], &back));
        put_pixels(&mut fake.set.images[2], sent);
        let (said, _) = fake.move_series();
        assert_eq!(said.len(), differences, "{said:?}");
    }
}

/// The set has no sequences or compressed pixels, so this doesn't go through a PACS.
#[test]
fn changed_sequences() {
    let sequence = |uid| {
        let item =
            InMemDicomObject::from_element_iter([element(tags::REFERENCED_SOP_INSTANCE_UID, uid)]);
        InMemDicomObject::from_element_iter([DataElement::new(
            tags::REFERENCED_IMAGE_SEQUENCE,
            VR::SQ,
            DataSetSequence::from(vec![item]),
        )])
    };
    let name = KnownSet::new().images[0].name();
    let wrong = |got| retrieve::wrong_attributes(&name, &sequence("1.2"), &got).len();
    assert_eq!(wrong(sequence("1.2")), 0);
    assert_eq!(wrong(sequence("1.3")), 1);
}

#[test]
fn another_character_set() {
    let fake = tampering(|images| {
        // Encoded as the set of the patient, unless that can't be done.
        images[0]
            .dataset
            .put(element(tags::SPECIFIC_CHARACTER_SET, UTF_8));
        let garbled = text(&images[1].dataset, tags::PATIENT_NAME)
            .unwrap()
            .replace('ב', "?");
        images[1].dataset.put(element(tags::PATIENT_NAME, &garbled));
    });
    let hebrew = |image: &&Image| {
        text(&image.dataset, tags::SPECIFIC_CHARACTER_SET).as_deref() == Some(HEBREW)
    };
    let images: Vec<_> = fake.set.images.iter().filter(hebrew).take(2).collect();
    let (said, _) = fake.check(&queries::moves(images.iter().copied())[1..2]);
    // The text is the same in the first one, and only the set itself is different.
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(
        said[0].ends_with(r#"SpecificCharacterSet should be "ISO_IR 138", but is "ISO_IR 192""#),
        "{said:?}"
    );
    assert!(said[1].contains("PatientName is wrong from"), "{said:?}");
    assert!(said[1].is_ascii(), "{said:?}");
}

#[test]
fn wrong_counts() {
    for (counts, what) in [
        (
            vec![(2, 0, 0)],
            "the final reply counts 2 completed, 0 failed, 0 with a warning and 0 remaining",
        ),
        (
            vec![(3, 1, 0)],
            "the final reply counts 3 completed, 1 failed, 0 with a warning and 0 remaining",
        ),
        (
            vec![(1, 0, 2), (1, 0, 3), (3, 0, 0)],
            "a pending reply counts 1 completed, 0 failed, 0 with a warning and 3 remaining",
        ),
    ] {
        let fake = fake(move |mut images, send| {
            send(&mut images);
            (0, counts.clone())
        });
        let (said, _) = fake.move_series();
        assert_eq!(said, [format!("3 images arrived, but {what}")]);
    }
}

#[test]
fn accepted_miscount() {
    // Right only in the final reply, and then not even there.
    for (last, differences) in [((3, 0, 0), 0), ((2, 0, 0), 1)] {
        let mut fake = fake(move |mut images, send| {
            send(&mut images);
            (0, vec![(1, 0, 3), last])
        });
        fake.pacs.miscounts_pending = true;
        let (said, _) = fake.move_series();
        assert_eq!(said.len(), differences, "{said:?}");
        let miscounted = (differences == 0).then_some((AcceptedKind::MiscountedPending, None));
        assert_eq!(fake.accepted(), Vec::from_iter(miscounted));
    }
}

#[test]
fn failed_move() {
    let fake = fake(|mut images, send| {
        send(&mut images[1..]);
        (0xB000, vec![(2, 1, 0)])
    });
    let (said, _) = fake.move_series();
    assert_eq!(
        said,
        [
            "failed with status 0xB000".to_owned(),
            format!("image {} is missing", fake.uid(0)),
        ]
    );
}

#[test]
fn never_connects() {
    let fake = fake(|_, _| (0, Vec::new()));
    let started = Instant::now();
    let (said, result) = fake.move_series();
    assert!(said.is_empty(), "{said:?}");
    let error = result.unwrap_err();
    assert!(matches!(error, Error::NeverConnected { .. }), "{error:?}");
    assert!(started.elapsed() < TIMEOUT * 10);
}

#[test]
fn never_connects_and_says_so() {
    let fake = fake(|images, _| (0xA801, vec![(0, images.len(), 0)]));
    let (said, result) = fake.move_series();
    result.unwrap();
    let addr = fake.receiver.addr;
    assert_eq!(
        said,
        [
            "failed with status 0xA801".to_owned(),
            format!(
                "none of the 3 images arrived, and the PACS has never connected to \
                 DAMSEL_E2E at {addr}"
            )
        ]
    );
}

/// An image that wasn't confirmed may be missing, so a PACS that fails to send it isn't
/// wrong.
#[test]
fn has_nothing_confirmed() {
    let mut fake = fake(|images, _| (0xA801, vec![(0, images.len(), 0)]));
    let images = fake.set.images.iter_mut();
    images.for_each(|image| image.reply = None);
    let (said, result) = fake.move_series();
    result.unwrap();
    assert!(said.is_empty(), "{said:?}");
}

#[test]
fn stalls() {
    let fake = fake(|mut images, send| {
        send(&mut images[..1]);
        (0, Vec::new())
    });
    let (said, result) = fake.move_series();
    let missing = |index| format!("image {} is missing", fake.uid(index));
    assert_eq!(said, [missing(1), missing(2)]);
    let error = result.unwrap_err();
    assert!(matches!(error, Error::Stalled { .. }), "{error:?}");
}

#[test]
fn slow_but_sending() {
    let fake = fake(|mut images, send| {
        for image in images.chunks_mut(1) {
            thread::sleep(TIMEOUT / 2);
            send(image);
        }
        thread::sleep(Duration::from_millis(1));
        (0, vec![(3, 0, 0)])
    });
    let (said, result) = fake.move_series();
    result.unwrap();
    assert!(said.is_empty(), "{said:?}");
}

/// Connects to the harness, and breaks the connection in the middle of a command.
pub fn hang_up(harness: Pacs) {
    let mut association = ClientAssociationOptions::new()
        .called_ae_title(harness.called_ae)
        .with_presentation_context(known_set::SOP_CLASS, vec![uids::IMPLICIT_VR_LITTLE_ENDIAN])
        .establish(harness.addr)
        .unwrap();
    let data = vec![PDataValue {
        presentation_context_id: 1,
        value_type: PDataValueType::Command,
        is_last: false,
        data: vec![0; 10],
    }];
    association.send(&Pdu::PData { data }).unwrap();
}

/// Connections that go wrong in the middle of a move.
#[test]
fn broken_connections() {
    type Connect = fn(Pacs);
    let cases: [(Connect, &str); 2] = [
        (
            |mut harness| {
                harness.called_ae = "SOMEONE".to_owned();
                let mut images = KnownSet::new().images;
                store::store(&harness, &mut images[..1]).unwrap_err();
            },
            "opening an association with us",
        ),
        (hang_up, "sending us images"),
    ];
    for (connect, doing) in cases {
        let fake = fake(|_, _| (0xB000, vec![(0, 3, 0)]));
        connect(harness(fake.receiver.addr));
        let (said, _) = fake.move_series();
        // What went wrong comes before the failure that it led to.
        assert!(said[0].contains(doing), "{said:?}");
        assert_eq!(said.len(), 5, "{said:?}");
    }
}

/// Another PACS comes next, with a receiver of its own on the same port.
#[test]
fn frees_the_port() {
    let pacs = pacs(String::new());
    let is_free_after = |_| {
        let receiver = Receiver::listen(&pacs, "127.0.0.1:0").unwrap();
        let addr = receiver.addr;
        assert!(TcpStream::connect(addr).is_ok());
        drop(receiver);
        TcpStream::connect(addr).is_err()
    };
    // Another test can take a port as soon as it is free, but not every time.
    assert!((0..10).any(is_free_after));
}

#[test]
fn port_taken() {
    let pacs = pacs(String::new());
    let first = Receiver::listen(&pacs, "127.0.0.1:0").unwrap();
    let error = Receiver::listen(&pacs, &first.addr.to_string()).err();
    assert!(matches!(error, Some(Error::Listen { .. })), "{error:?}");
}
