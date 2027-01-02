//! PACSs that crash.

use std::time::{Duration, Instant};

use super::{
    archive::{Archive, Faults, File, Kill, NO_FAULTS, Said, Stored, cut_in_half, keep, listen},
    *,
};
use control::Control;
use crash::Moment;
use results::{Outcome, ProblemKind, Round, Stage};

/// Crashes the PACS twice. The first time, the harness stops in the middle of an image, and
/// the second time it doesn't.
fn crash(faults: Faults) -> Said {
    crash_archive(&Archive::start(faults))
}

fn crash_archive(archive: &Archive) -> Said {
    let settings = Settings::Crash {
        rounds: 2,
        own_commands: true,
        listen: Private::new().text("127.0.0.1:0"),
    };
    listen(&archive.pacs, settings, |output| {
        crash::run(&archive.pacs, &archive.receiver, archive, 2, output)
    })
}

/// Checks the line that sums up the run.
fn assert_sum(said: &Said, lost: usize, changed: usize) {
    let sum = said.fine.last().unwrap();
    assert!(sum.starts_with("2 crashes: "), "{said:?}");
    let end = format!(" images confirmed, {lost} lost, {changed} changed");
    assert!(sum.ends_with(&end), "{said:?}");
}

#[test]
fn keeps_everything() {
    // It doesn't matter whether images that weren't confirmed are there.
    for interrupt in [NO_FAULTS.interrupt, keep] {
        let archive = Archive::start(Faults {
            interrupt,
            ..NO_FAULTS
        });
        let said = crash_archive(&archive);
        assert!(said.error.is_none() && said.wrong.is_empty(), "{said:?}");
        let first = "round 1: killed while it waited for the rest of image 10, after 38%. \
                     Confirmed 9 images";
        assert_eq!(said.fine[0], first);
        let second = "round 2: gave the kill command at 75% of image 18, and kept sending. \
                      Confirmed ";
        let confirmed = said.fine[1].strip_prefix(second).unwrap();
        let confirmed: usize = confirmed.split(' ').next().unwrap().parse().unwrap();
        // The rehearsal, both rounds with the images that were sent again, and the last ones.
        let sum = 3 + (9 + 1) + (confirmed + 1) + 3;
        let sum = format!("2 crashes: {sum} images confirmed, 0 lost, 0 changed");
        assert_eq!(
            said.fine[2..],
            ["checking all images again".to_owned(), sum]
        );
        let check = &said.check;
        assert_eq!(check.outcome, Outcome::Passed);
        let numbers = &check.numbers;
        let images = 3 + 10 + (confirmed + 1) + 3;
        assert_eq!((numbers.images, numbers.confirmed), (images, images));
        assert_eq!((numbers.lost, numbers.changed), (Some(0), Some(0)));
        let [first, second] = &numbers.rounds[..] else {
            panic!("{numbers:?}")
        };
        let expected = Round {
            round: 1,
            image: 10,
            percent: 38,
            waited: true,
            // Its network takes some after that.
            last_percent: first.last_percent,
            confirmed: 9,
        };
        assert_eq!(*first, expected);
        assert_eq!((second.round, second.image, second.percent), (2, 18, 75));
        assert!(!second.waited);
        assert_eq!(second.confirmed, confirmed);
        // Only the second time, a whole image was on its way.
        assert_eq!(archive.kills(), (2, 1));
    }
}

#[test]
fn spreads_the_moments() {
    let moments = Vec::from_iter((1..=20).map(Moment::of));
    let images = moments.iter().map(|moment| moment.image);
    assert!(images.clone().min().unwrap() <= 3 && images.max().unwrap() >= 20);
    for part in 0..4 {
        let percents = part * 25 + 1..=part * 25 + 25;
        let inside = moments.iter().filter(|it| percents.contains(&it.percent));
        assert!(inside.count() >= 3, "{percents:?}");
    }
    assert_eq!(moments.iter().filter(|moment| moment.holds).count(), 10);
    let mut distinct = Vec::from_iter(moments.iter().map(|it| (it.image, it.percent)));
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(distinct.len(), 20);
}

/// The PACS can't send the series either, but that doesn't mean that all of it is lost.
#[test]
fn loses_a_confirmed_image() {
    let said = crash(Faults {
        // In each crash, the last image that was confirmed.
        crash: |images| images.last_mut().unwrap().file = File::Gone,
        ..NO_FAULTS
    });
    assert_sum(&said, 2, 0);
    let missing = said
        .wrong
        .iter()
        .filter(|what| what.ends_with(" is missing"));
    assert_eq!(missing.count(), 2, "{said:?}");
    // Of the 9 images that the first round confirmed.
    let what = "left out 8 of the images, which do come when asked for one by one";
    let left_out = said.wrong.iter().find(|what| what.contains("left out"));
    assert!(left_out.unwrap().ends_with(what), "{said:?}");
    assert_eq!(said.check.numbers.lost, Some(2));
    let mut problems = said.check.problems.iter();
    let left_out = problems.find(|it| it.kind == ProblemKind::LeftOut).unwrap();
    assert_eq!(left_out.images, Some(8));
    assert_eq!(left_out.stage, Some(Stage::Round(1)));
}

#[test]
fn loses_an_image_of_an_earlier_round() {
    let said = crash(Faults {
        crash: |images| {
            if images.len() > 15 {
                images.remove(0);
            }
        },
        ..NO_FAULTS
    });
    assert_sum(&said, 1, 0);
}

#[test]
fn damages_an_image() {
    let confirmed = Faults {
        crash: |images| cut_in_half(&mut images[0].image),
        ..NO_FAULTS
    };
    let unconfirmed = Faults {
        interrupt: |images, mut image| {
            cut_in_half(&mut image);
            keep(images, image);
        },
        ..NO_FAULTS
    };
    let unreadable = Faults {
        crash: |images| {
            // Not the items that a sequence should have.
            let junk = PrimitiveValue::from(vec![1_u8; 16]);
            let junk = DataElement::new(tags::REFERENCED_IMAGE_SEQUENCE, VR::OB, junk);
            images[0].image.dataset.put(junk);
        },
        ..NO_FAULTS
    };
    let halved = "PixelData is wrong from byte 16385 on, and has 16384 bytes instead of 32768";
    let cases = [
        (confirmed, halved),
        (unconfirmed, halved),
        (unreadable, " can't be read: "),
    ];
    for (faults, what) in cases {
        let said = crash(faults);
        assert_sum(&said, 0, 1);
        assert_eq!(said.wrong.len(), 1, "{said:?}");
        assert!(said.wrong[0].contains(what), "{said:?}");
    }
}

#[test]
fn leaves_an_image_out_of_its_series() {
    let said = crash(Faults {
        move_series: |images| {
            if images.len() > 5 {
                images.pop();
            }
        },
        ..NO_FAULTS
    });
    assert_sum(&said, 0, 0);
    let what = "left out 1 of the images, which do come when asked for one by one";
    assert!(said.wrong.iter().all(|it| it.ends_with(what)), "{said:?}");
    assert_eq!(said.wrong.len(), 2, "{said:?}");
}

/// Remembers the image that it never confirmed, but not its content.
fn half_remember(images: &mut Vec<Stored>, image: Image) {
    let file = File::Unlisted;
    images.push(Stored { image, file });
}

fn knows(images: &[Stored], image: &Image) -> bool {
    let mut uids = images.iter().map(|it| &it.image.instance_uid);
    uids.any(|uid| *uid == image.instance_uid)
}

#[test]
fn does_not_need_an_image_again() {
    let said = crash(Faults {
        interrupt: half_remember,
        store: |images, image| {
            if !knows(images, &image) {
                keep(images, image);
            }
            Some(0)
        },
        ..NO_FAULTS
    });
    assert_sum(&said, 1, 0);
    let [failed, missing] = &said.wrong[..] else {
        panic!("{said:?}")
    };
    assert!(failed.ends_with(": failed with status 0xC000"), "{said:?}");
    assert!(missing.ends_with(" is missing"), "{said:?}");
    // It says so in the round where it happened.
    let line = |what: &str| said.all.iter().position(|line| line.contains(what));
    assert!(
        line(" is missing") < line("checking all images again"),
        "{said:?}"
    );
}

#[test]
fn refuses_an_image_that_is_sent_again() {
    let said = crash(Faults {
        interrupt: half_remember,
        store: |images, image| {
            if knows(images, &image) {
                return Some(0x0111);
            }
            keep(images, image);
            Some(0)
        },
        ..NO_FAULTS
    });
    assert_sum(&said, 0, 0);
    assert_eq!(said.wrong.len(), 1, "{said:?}");
    assert!(said.wrong[0].starts_with("refused image 2.25."), "{said:?}");
    let what = "with status 0x0111 when it was sent again";
    assert!(said.wrong[0].ends_with(what), "{said:?}");
}

#[test]
fn keeps_an_image_twice_that_is_sent_again() {
    let said = crash(Faults {
        interrupt: keep,
        store: |images, image| {
            keep(images, image);
            Some(0)
        },
        ..NO_FAULTS
    });
    assert_eq!(said.wrong.len(), 1, "{said:?}");
    assert!(said.wrong[0].ends_with(" came more than once"), "{said:?}");
}

#[test]
fn takes_no_images_after_a_crash() {
    let said = crash(Faults {
        store: |images, image| {
            // The rehearsal, and the first round with the image that was sent again.
            if images.len() > 13 + 17 {
                return Some(0xA700);
            }
            keep(images, image);
            Some(0)
        },
        ..NO_FAULTS
    });
    let refused = |what: &String| what.starts_with("refused image 2.25.");
    assert!(said.wrong.iter().all(refused), "{said:?}");
    assert!(
        said.wrong
            .iter()
            .any(|what| what.ends_with("with status 0xA700"))
    );
}

#[test]
fn confirms_nothing_in_a_round() {
    let said = crash(Faults {
        store: |images, image| {
            if (3..30).contains(&images.len()) {
                half_remember(images, image);
                return Some(0xA700);
            }
            keep(images, image);
            Some(0)
        },
        ..NO_FAULTS
    });
    let what = "confirmed nothing before it was killed".to_owned();
    assert!(said.wrong.contains(&what), "{said:?}");
    // That it can't send any of them back isn't wrong.
    let is_known = |it: &String| *it == what || it.starts_with("refused image 2.25.");
    assert!(said.wrong.iter().all(is_known), "{said:?}");
    let refused = said.wrong.iter().find(|what| what.starts_with("refused"));
    assert!(refused.unwrap().ends_with("0xA700"), "{said:?}");
}

/// There is no point in going on then.
#[test]
fn fails_before_the_first_crash() {
    let lies = Faults {
        store: |_, _| Some(0),
        ..NO_FAULTS
    };
    let refuses = Faults {
        store: |_, _| Some(0xA700),
        ..NO_FAULTS
    };
    let cases = [
        (lies, "none of the 3 images arrived"),
        (refuses, "with status 0xA700"),
    ];
    for (faults, what) in cases {
        let said = crash(faults);
        assert_eq!(
            said.fine,
            ["stopped here, because even a few images went wrong"]
        );
        assert!(said.wrong.iter().any(|it| it.contains(what)), "{said:?}");
    }
}

#[test]
fn comes_back_late() {
    let said = crash(Faults {
        back_after: Some(Duration::from_millis(300)),
        ..NO_FAULTS
    });
    assert_sum(&said, 0, 0);
}

#[test]
fn does_not_come_back() {
    let said = crash(Faults {
        back_after: None,
        // Before it dies.
        store: |images, image| {
            if images.len() == 5 {
                half_remember(images, image);
                return Some(0xA700);
            }
            keep(images, image);
            Some(0)
        },
        ..NO_FAULTS
    });
    let error = &said.error;
    assert!(matches!(error, Some(Error::NotBack { .. })), "{error:?}");
    let check = &said.check;
    assert!(matches!(check.outcome, Outcome::CouldNotFinish { .. }));
    // What was found until then is there.
    assert_eq!(check.numbers.rounds.len(), 1);
    assert_eq!((check.numbers.images, check.numbers.confirmed), (13, 11));
    let kinds = Vec::from_iter(check.problems.iter().map(|it| it.kind));
    assert_eq!(kinds, [ProblemKind::Refused]);
}

/// That is no surprise when it dies.
#[test]
fn breaks_a_connection_to_us() {
    let said = crash(Faults {
        hangs_up: true,
        ..NO_FAULTS
    });
    assert!(said.error.is_none() && said.wrong.is_empty(), "{said:?}");
}

#[test]
fn survives_the_kill_command() {
    let kill = Kill::DoesNothing;
    let error = crash(Faults { kill, ..NO_FAULTS }).error;
    assert!(
        matches!(error, Some(Error::StillRunning { .. })),
        "{error:?}"
    );
}

#[test]
fn kill_command_fails() {
    for kill in [Kill::Fails, Kill::WorksButFails] {
        let error = crash(Faults { kill, ..NO_FAULTS }).error;
        assert!(
            matches!(error, Some(Error::CommandFailed { .. })),
            "{error:?}"
        );
    }
}

#[test]
fn breaks_before_it_is_killed() {
    let said = crash(Faults {
        store: |images, image| {
            keep(images, image);
            (images.len() < 10).then_some(0)
        },
        ..NO_FAULTS
    });
    assert!(
        matches!(said.error, Some(Error::Aborted { .. })),
        "{said:?}"
    );
    assert!(said.all.is_empty(), "{said:?}");
    let check = &said.check;
    assert!(matches!(check.outcome, Outcome::CouldNotFinish { .. }));
    assert_eq!((check.numbers.images, check.numbers.confirmed), (10, 9));
}

#[test]
fn runs_commands() {
    let commands = Commands {
        kill: "exit 3".to_owned(),
        // Doesn't wait for what the command leaves running.
        start: "sleep 5 &".to_owned(),
    };
    let error = commands.kill().unwrap_err();
    assert!(matches!(error, Error::CommandFailed { .. }), "{error:?}");
    let started = Instant::now();
    commands.start().unwrap();
    assert!(started.elapsed() < Duration::from_secs(4));
}

#[test]
fn groups_what_differs_in_numbers() {
    let messages = [
        "image 2.25.1 is missing",
        "failed with status 0xA700",
        "image 2.25.22 is missing",
        "failed with status 0xA900",
        r#"Rows should be "64", but is "a""#,
        r#"Rows should be "64", but is "b""#,
    ];
    let pacs = pacs(String::new());
    let lines = std::cell::RefCell::new(Vec::new());
    let say = |line: String| lines.borrow_mut().push(plain(&line));
    let mut output = Output::new(&pacs, &say);
    output.stage(Stage::Scanners(2));
    let problems = messages.map(|message| Problem::NothingConfirmed { message });
    output.wrong(problems.map(Difference::storing_all).into());
    let error = output.finish().unwrap_err();
    assert!(matches!(error, Error::Differences { count: 6, .. }));
    assert_eq!(
        lines.into_inner(),
        [
            r#"dcm4chee: 2 scanners: 2 times, such as: Rows should be "64", but is "a""#,
            "dcm4chee: 2 scanners: failed with status 0xA700",
            "dcm4chee: 2 scanners: failed with status 0xA900",
            "dcm4chee: 2 scanners: 2 times, such as: image 2.25.1 is missing",
        ]
    );
}
