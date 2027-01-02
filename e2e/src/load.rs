//! Sends images from many scanners at once, and checks that the PACS still has every image
//! it confirmed.

use std::{
    panic::resume_unwind,
    sync::Barrier,
    thread,
    time::{Duration, Instant},
};

use crate::{
    dimse::associate,
    error::Error,
    known_set::{SOP_CLASS, is_confirmed},
    output::Output,
    pacs::Pacs,
    receive::Receiver,
    scan::{self, Found, Scan},
    store::store_one,
};

/// What one scanner sent, and what went wrong.
struct Scanner {
    scan: Scan,
    started: Instant,
    /// When the last image was confirmed.
    finished: Instant,
    /// From the start of each confirmed image to its confirmation.
    delays: Vec<Duration>,
    refused: Vec<String>,
    /// Why it stopped early.
    error: Option<Error>,
}

/// Runs once for each number of scanners. They all start at the same time, each with an
/// association, a patient and `images` images of its own.
pub fn run(
    pacs: &Pacs,
    receiver: &Receiver,
    numbers: &[usize],
    images: usize,
    say: impl Fn(String),
) -> Result<(), Error> {
    let mut output = Output::new(pacs, &say);
    let Some(rehearsal) = scan::rehearse(pacs, receiver, &mut output)? else {
        return output.finish();
    };
    let mut total = Found {
        confirmed: rehearsal.confirmed(),
        ..Found::default()
    };
    let mut scans = vec![rehearsal];
    let mut earlier = 0;
    for &number in numbers {
        let scanners = send(pacs, number, images);
        output.about(&match number {
            1 => "1 scanner: ".to_owned(),
            _ => format!("{number} scanners: "),
        });
        output.say(&speed(&scanners, number * images));

        earlier = scans.len();
        let mut wrong = Vec::new();
        let mut turned_away = 0;
        for scanner in scanners {
            wrong.extend(scanner.refused);
            match scanner.error {
                // A PACS may limit its associations, and the standard has this reply for
                // it (DICOM PS3.8, 9.3.4). Scanners try again later.
                Some(error) if error.is_temporary_rejection() => turned_away += 1,
                Some(error) => wrong.push(snafu::Report::from_error(error).to_string()),
                None => {}
            }
            scans.push(scanner.scan);
        }
        if turned_away > 0 {
            output.say(&format!(
                "{turned_away} were told to try again later, which a PACS may do"
            ));
        }
        if scans[earlier..].iter().all(|scan| scan.confirmed() == 0) {
            wrong.push("confirmed nothing".to_owned());
        }
        let found = scan::check(pacs, receiver, &mut scans[earlier..], wrong, &mut output)?;
        output.say(&found.to_string());
        total.confirmed += found.confirmed;
        total.add_problems(found);
    }

    // The load may also have harmed what was there before it.
    output.about("");
    output.say("checking the earlier images again");
    let found = scan::check(
        pacs,
        receiver,
        &mut scans[..earlier],
        Vec::new(),
        &mut output,
    )?;
    total.add_problems(found);
    output.say(&format!("in all: {total}"));
    output.finish()
}

fn send(pacs: &Pacs, number: usize, images: usize) -> Vec<Scanner> {
    let start = Barrier::new(number);
    thread::scope(|scope| {
        let scanners: Vec<_> = (0..number)
            .map(|_| scope.spawn(|| send_one(pacs, images, &start)))
            .collect();
        scanners
            .into_iter()
            .map(|scanner| scanner.join().unwrap_or_else(|panic| resume_unwind(panic)))
            .collect()
    })
}

fn send_one(pacs: &Pacs, images: usize, start: &Barrier) -> Scanner {
    let mut scan = Scan::new();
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
                refused.push(scan::refused(&image, status));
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

/// Describes how fast the PACS confirmed the images.
fn speed(scanners: &[Scanner], images: usize) -> String {
    let mut delays: Vec<_> = scanners.iter().flat_map(|it| it.delays.clone()).collect();
    delays.sort_unstable();
    let started = scanners.iter().map(|scanner| scanner.started).min();
    let finished = scanners.iter().map(|scanner| scanner.finished).max();
    let (Some(started), Some(finished), Some(worst)) = (started, finished, delays.last()) else {
        return format!("confirmed 0 of {images} images");
    };
    let seconds = (finished - started).as_secs_f64();
    format!(
        "confirmed {} of {images} images in {seconds:.1} s, {:.1} per second. Delay per image: \
         median {} ms, 95% within {} ms, worst {} ms",
        delays.len(),
        delays.len() as f64 / seconds,
        percentile(&delays, 50).as_millis(),
        percentile(&delays, 95).as_millis(),
        worst.as_millis()
    )
}

/// The smallest delay that so many percent of the delays don't exceed.
pub fn percentile(sorted: &[Duration], percent: usize) -> Duration {
    let rank = (sorted.len() * percent).div_ceil(100);
    sorted[rank.max(1) - 1]
}
