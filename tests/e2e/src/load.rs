//! Sends images from many scanners at once, and checks that the PACS still has every image
//! it confirmed.

use std::{
    panic::resume_unwind,
    sync::Barrier,
    thread,
    time::{Duration, Instant},
};

use crate::{
    compare::{Difference, Problem},
    dimse::associate,
    error::Error,
    known_set::{SOP_CLASS, is_confirmed},
    output::Output,
    pacs::Pacs,
    receive::Receiver,
    results::{Load, Speed, Stage},
    scan::{self, Scan, image_bytes},
    store::store_one,
};

/// For the reports.
pub const NOT_TESTED: &[&str] = &[
    "Searches, and images going out, during the load. The scanners only send.",
    "Load that goes on for hours, and images of different sizes or kinds at once. All of them \
     are uncompressed, and equally large.",
];

/// What one scanner sent, and what went wrong.
struct Scanner {
    scan: Scan,
    started: Instant,
    /// When the last image was confirmed.
    finished: Instant,
    /// From the start of each confirmed image to its confirmation.
    delays: Vec<Duration>,
    refused: Vec<Difference>,
    /// Why it stopped early.
    error: Option<Error>,
}

/// Runs once for each number of scanners. They all start at the same time, each with an
/// association, a patient and `images` images of its own. They are `size` pixels wide and high.
pub fn run(
    pacs: &Pacs,
    receiver: &Receiver,
    numbers: &[usize],
    images: usize,
    size: u16,
    output: &mut Output,
) -> Result<(), Error> {
    let Some(rehearsal) = scan::rehearse(pacs, receiver, size, output)? else {
        return output.finish();
    };
    let mut scans = vec![rehearsal];
    let mut earlier = 0;
    for &number in numbers {
        output.stage(Stage::Scanners(number));
        let scanners = send(pacs, number, images, size);
        let mut load = measure(&scanners, images, size);
        output.say(&load.to_string());

        earlier = scans.len();
        let mut wrong = Vec::new();
        for scanner in scanners {
            output.sent_scan(&scanner.scan);
            wrong.extend(scanner.refused);
            match scanner.error {
                // A PACS may limit its associations, and the standard has this reply for
                // it (DICOM PS3.8, 9.3.4). Scanners try again later.
                Some(error) if error.is_temporary_rejection() => load.turned_away += 1,
                Some(error) => {
                    wrong.push(Difference::storing_all(Problem::BrokeOff { error }));
                }
                None => {}
            }
            scans.push(scanner.scan);
        }
        if load.turned_away > 0 {
            output.say(&format!(
                "{} were told to try again later, which a PACS may do",
                load.turned_away
            ));
        }
        if scans[earlier..].iter().all(|scan| scan.confirmed() == 0) {
            let message = "confirmed nothing";
            wrong.push(Difference::storing_all(Problem::NothingConfirmed {
                message,
            }));
        }
        let found = scan::check(pacs, receiver, &mut scans[earlier..], wrong, output);
        if let Ok(found) = &found {
            load.lost = Some(found.lost.len());
            load.changed = Some(found.changed.len());
        }
        output.numbers.loads.push(load);
        output.say(&found?.to_string());
    }

    // The load may also have harmed what was there before it.
    output.stage(Stage::Recheck);
    output.say("checking the earlier images again");
    scan::check(pacs, receiver, &mut scans[..earlier], Vec::new(), output)?;
    output.say(&format!("in all: {}", output.total));
    output.finish()
}

fn send(pacs: &Pacs, number: usize, images: usize, size: u16) -> Vec<Scanner> {
    let start = Barrier::new(number);
    thread::scope(|scope| {
        let scanners: Vec<_> = (0..number)
            .map(|_| scope.spawn(|| send_one(pacs, images, size, &start)))
            .collect();
        scanners
            .into_iter()
            .map(|scanner| scanner.join().unwrap_or_else(|panic| resume_unwind(panic)))
            .collect()
    })
}

fn send_one(pacs: &Pacs, images: usize, size: u16, start: &Barrier) -> Scanner {
    let mut scan = Scan::new(size);
    let mut delays = Vec::new();
    let mut refused = Vec::new();
    start.wait();
    let started = Instant::now();
    let mut finished = started;
    let sent = associate(pacs, SOP_CLASS, |association| {
        for _ in 0..images {
            let image = scan.next_image();
            let sending = Instant::now();
            let status = store_one(association, &image, &mut |_| {})?;
            scan.replied(status);
            if is_confirmed(status) {
                finished = Instant::now();
                delays.push(finished - sending);
            } else {
                refused.push(Difference::refused(&image, status, false));
            }
        }
        Ok(())
    });
    Scanner {
        scan,
        started,
        finished,
        delays,
        refused,
        error: sent.err(),
    }
}

/// Says how fast the PACS confirmed the images, of which each scanner sent so many.
fn measure(scanners: &[Scanner], images: usize, size: u16) -> Load {
    let mut delays: Vec<_> = scanners.iter().flat_map(|it| it.delays.clone()).collect();
    delays.sort_unstable();
    let started = scanners.iter().map(|scanner| scanner.started).min();
    let finished = scanners.iter().map(|scanner| scanner.finished).max();
    let time = started.zip(finished).filter(|_| !delays.is_empty());
    Load {
        scanners: scanners.len(),
        images: scanners.len() * images,
        image_bytes: image_bytes(size),
        confirmed: delays.len(),
        turned_away: 0,
        lost: None,
        changed: None,
        speed: time.map(|(started, finished)| {
            let seconds = (finished - started).as_secs_f64();
            let milliseconds = |percent| percentile(&delays, percent).as_micros() as f64 / 1000.0;
            Speed {
                seconds,
                images_per_second: delays.len() as f64 / seconds,
                median_ms: milliseconds(50),
                within_95_ms: milliseconds(95),
                worst_ms: milliseconds(100),
            }
        }),
    }
}

/// The smallest delay that so many percent of the delays don't exceed.
pub fn percentile(sorted: &[Duration], percent: usize) -> Duration {
    let rank = (sorted.len() * percent).div_ceil(100);
    sorted[rank.max(1) - 1]
}
