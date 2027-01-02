//! PACSs that take images from several scanners at once.

use std::time::Duration;

use super::{
    archive::{Archive, Faults, NO_FAULTS, Said, Stored, keep, listen},
    *,
};

/// Sends to the PACS from 1 and then from 4 scanners, 5 images each.
fn load(faults: Faults) -> Said {
    let Archive { pacs, receiver, .. } = &Archive::start(faults);
    let said = listen(|say| load::run(pacs, receiver, &[1, 4], 5, say));
    assert!(said.error.is_none(), "{said:?}");
    said
}

const ALONE: &str = "1 scanner: 5 images confirmed, 0 lost, 0 changed";

#[test]
fn takes_everything() {
    let said = load(NO_FAULTS);
    assert!(said.wrong.is_empty(), "{said:?}");
    let first = "1 scanner: confirmed 5 of 5 images in ";
    assert!(said.fine[0].starts_with(first), "{said:?}");
    let second = "4 scanners: confirmed 20 of 20 images in ";
    assert!(said.fine[2].starts_with(second), "{said:?}");
    assert_eq!(said.fine[1], ALONE);
    assert_eq!(
        said.fine[3..],
        [
            "4 scanners: 20 images confirmed, 0 lost, 0 changed",
            "checking the earlier images again",
            // Three of them from the rehearsal.
            "in all: 28 images confirmed, 0 lost, 0 changed",
        ]
    );
}

fn is_same_patient(a: &Image, b: &Image) -> bool {
    let patient = |image: &Image| text(&image.dataset, tags::PATIENT_ID);
    patient(a) == patient(b)
}

/// Whether the last image came from another scanner, when there are several.
fn is_mixed(images: &[Stored], image: &Image) -> bool {
    // The rehearsal, and the images of a single scanner.
    let last = images.last().filter(|_| images.len() > 8);
    last.is_some_and(|last| !is_same_patient(&last.image, image))
}

#[test]
fn loses_images_only_under_load() {
    let said = load(Faults {
        store: |images, image| {
            if is_mixed(images, &image) {
                images.pop();
            }
            keep(images, image);
            Some(0)
        },
        ..NO_FAULTS
    });
    assert_eq!(said.fine[1], ALONE);
    let counts = said.fine[3].strip_prefix("4 scanners: 20 images confirmed, ");
    let (lost, rest) = counts.unwrap().split_once(" lost, ").unwrap();
    assert!(lost.parse::<usize>().unwrap() >= 3, "{said:?}");
    assert_eq!(rest, "0 changed");
    // One line for each kind of problem, however many were lost.
    let missing = said.wrong.iter().filter(|it| it.ends_with(" is missing"));
    let missing = Vec::from_iter(missing);
    assert_eq!(missing.len(), 1, "{said:?}");
    assert!(
        missing[0].starts_with("4 scanners: moving image "),
        "{said:?}"
    );
}

/// Writes two images to the same file, as dcmqrscp does by default, so that one comes back
/// with the content of the other.
#[test]
fn mixes_up_patients() {
    let said = load(Faults {
        store: |images, image| {
            if images.len() == 20 {
                let other = images.iter_mut().skip(8);
                let mut other = other.filter(|it| !is_same_patient(&it.image, &image));
                let other = other.next().unwrap();
                let keys = [
                    tags::STUDY_INSTANCE_UID,
                    tags::SERIES_INSTANCE_UID,
                    tags::SOP_INSTANCE_UID,
                ];
                // It still finds the image by these.
                let mut dataset = image.dataset.clone();
                for key in keys {
                    dataset.put(other.image.dataset.get(key).unwrap().clone());
                }
                other.image.dataset = dataset;
            }
            keep(images, image);
            Some(0)
        },
        ..NO_FAULTS
    });
    assert_eq!(
        said.fine[3],
        "4 scanners: 20 images confirmed, 0 lost, 1 changed"
    );
    for what in [
        "PatientID is wrong from ",
        "PixelData is wrong from byte 1 on",
    ] {
        assert!(said.wrong.iter().any(|it| it.contains(what)), "{said:?}");
    }
}

#[test]
fn harms_earlier_images() {
    let said = load(Faults {
        store: |images, image| {
            if images.len() == 12 {
                let first = &mut images[0].image.dataset;
                first.put(element(tags::STUDY_ID, "2"));
            }
            keep(images, image);
            Some(0)
        },
        ..NO_FAULTS
    });
    assert_eq!(
        said.fine[3],
        "4 scanners: 20 images confirmed, 0 lost, 0 changed"
    );
    assert_eq!(
        said.fine[5],
        "in all: 28 images confirmed, 0 lost, 1 changed"
    );
    assert_eq!(said.wrong.len(), 1, "{said:?}");
    assert!(said.wrong[0].contains("StudyID should be"), "{said:?}");
}

#[test]
fn refuses_images_under_load() {
    let said = load(Faults {
        store: |images, image| {
            if images.len() >= 20 {
                return Some(0xA700);
            }
            keep(images, image);
            Some(0)
        },
        ..NO_FAULTS
    });
    let some = "4 scanners: confirmed 12 of 20 images in ";
    assert!(said.fine[2].starts_with(some), "{said:?}");
    assert_eq!(said.wrong.len(), 1, "{said:?}");
    let what = "4 scanners: refused image 2.25.";
    assert!(said.wrong[0].starts_with(what), "{said:?}");
    assert!(said.wrong[0].ends_with(" with status 0xA700"), "{said:?}");
}

#[test]
fn confirms_nothing_under_load() {
    let said = load(Faults {
        store: |images, image| {
            if images.len() >= 8 {
                return Some(0xA700);
            }
            keep(images, image);
            Some(0)
        },
        ..NO_FAULTS
    });
    assert_eq!(said.fine[2], "4 scanners: confirmed 0 of 20 images");
    let what = "4 scanners: confirmed nothing".to_owned();
    assert!(said.wrong.contains(&what), "{said:?}");
}

/// A PACS may have a limit, if it says that the scanner can try again later.
#[test]
fn refuses_associations() {
    for (result, is_temporary) in [(2, true), (1, false)] {
        let said = load(Faults {
            limit: Some((1, result)),
            // So that the others come while the first association is still open.
            delay: |_| Duration::from_millis(20),
            ..NO_FAULTS
        });
        let told = "4 scanners: 3 were told to try again later, which a PACS may do";
        assert_eq!(
            said.fine.iter().any(|it| it == told),
            is_temporary,
            "{said:?}"
        );
        let some = "4 scanners: confirmed 5 of 20 images in ";
        assert!(said.fine[2].starts_with(some), "{said:?}");
        // One scanner sent them all, each in at least 20 ms.
        assert!(per_second(&said.fine[2]) < 50.0, "{said:?}");
        assert_eq!(said.wrong.is_empty(), is_temporary, "{said:?}");
        for what in &said.wrong {
            assert!(what.starts_with("4 scanners: FAKE at "), "{what}");
            let rejected = " rejected an association from DAMSEL_E2E for ";
            assert!(what.contains(rejected), "{what}");
        }
    }
}

#[test]
fn breaks_off() {
    let said = load(Faults {
        store: |images, image| {
            keep(images, image);
            (images.len() != 20).then_some(0)
        },
        ..NO_FAULTS
    });
    // Without the one that wasn't confirmed, and those after it.
    let confirmed = said.fine[2].split(' ').nth(3).unwrap().parse().unwrap();
    assert!((15..20).contains(&confirmed), "{said:?}");
    assert_eq!(said.wrong.len(), 1, "{said:?}");
    assert!(
        said.wrong[0].contains("aborted the association"),
        "{said:?}"
    );
}

fn per_second(line: &str) -> f64 {
    let (before, _) = line.split_once(" per second").unwrap();
    before.rsplit(' ').next().unwrap().parse().unwrap()
}

#[test]
fn measures_the_speed() {
    let said = load(Faults {
        delay: |image| match text(&image.dataset, tags::INSTANCE_NUMBER).as_deref() {
            Some("3") => Duration::from_millis(100),
            _ => Duration::from_millis(20),
        },
        ..NO_FAULTS
    });
    let words = Vec::from_iter(said.fine[2].split([' ', ',']));
    let number = |after: &str| -> f64 {
        let at = words.iter().position(|word| *word == after).unwrap();
        words[at + 1].parse().unwrap()
    };
    let per_second = per_second(&said.fine[2]);
    // Each scanner needs at least 180 ms. One after the other would be 28 per second.
    assert!(per_second > 28.0 && per_second < 112.0, "{said:?}");
    assert!((20.0..100.0).contains(&number("median")), "{said:?}");
    assert!(number("within") >= 100.0, "{said:?}");
    assert!(number("worst") >= number("within"), "{said:?}");
}

#[test]
fn percentiles() {
    let delays = Vec::from_iter((1..=20).map(Duration::from_millis));
    let percentile = |percent| load::percentile(&delays, percent).as_millis();
    assert_eq!([50, 95, 100].map(percentile), [10, 19, 20]);
    assert_eq!(load::percentile(&delays[..1], 50), delays[0]);
}
