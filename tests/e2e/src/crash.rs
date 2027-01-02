//! Kills the PACS while it takes images, over and over, and checks that it still has
//! every image it confirmed.

use std::{
    panic::resume_unwind,
    thread,
    time::{Duration, Instant},
};

use dicom_dictionary_std::uids;
use snafu::ResultExt;

use crate::{
    compare::{Difference, Problem},
    control::Control,
    dimse::associate,
    error::{Error, NotBackSnafu, StillRunningSnafu},
    known_set::{SOP_CLASS, is_confirmed},
    output::Output,
    pacs::Pacs,
    receive::Receiver,
    results::{Round, Stage},
    scan::{self, Scan},
    store::store_one,
};

/// How many crashes there are, unless told otherwise. Each comes at another moment, so fewer
/// of them show less.
pub const ROUNDS: u16 = 20;

/// For the reports.
pub const NOT_TESTED: &[&str] = &[
    "A power cut. The crash check ends the process, not the machine, so it doesn't show whether \
     a confirmed image had reached the disk.",
    "Several scanners that send during a crash. There is only one.",
    "A crash while the PACS sends images or answers a search.",
];

/// How long the PACS may take to accept associations again after the start command is
/// done.
const STARTUP: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 180 });

/// How long images may still be confirmed after the kill command is done.
const GRACE: Duration = Duration::from_millis(if cfg!(test) { 200 } else { 5000 });

/// When to give the kill command.
pub struct Moment {
    /// The number of the image that is being sent at the time, from 1.
    pub image: usize,
    /// How much of that image is sent by then.
    pub percent: usize,
    /// Whether to wait there until the PACS is dead. Otherwise images keep going out while
    /// the command does its work, so that the PACS is as busy as it can be when it dies.
    pub holds: bool,
}

impl Moment {
    /// Depends on the round and nothing else, so that a round can be repeated. The
    /// multipliers spread the moments out, and don't repeat one for thousands of rounds.
    pub fn of(round: usize) -> Self {
        Self {
            // The PACS should have confirmed at least one.
            image: 2 + round * 8 % 21,
            percent: 1 + round * 37 % 98,
            holds: round % 2 == 1,
        }
    }
}

/// Every round kills the PACS at another moment, starts it again, and checks the images of
/// that round. Then it sends the image that was cut off again, as a scanner does, because
/// what is left of the first attempt may be in the way. At the end, all images are checked
/// again, as a later crash may harm what an earlier one didn't.
pub fn run(
    pacs: &Pacs,
    receiver: &Receiver,
    control: &impl Control,
    rounds: usize,
    output: &mut Output,
) -> Result<(), Error> {
    let Some(rehearsal) = scan::rehearse(pacs, receiver, scan::SIZE, output)? else {
        return output.finish();
    };
    let mut scans = vec![rehearsal];
    for round in 1..=rounds {
        output.stage(Stage::Round(round));
        let moment = Moment::of(round);
        let mut scan = Scan::new(scan::SIZE);
        let mut wrong = Vec::new();
        let sent = send_until_killed(pacs, control, &moment, &mut scan, &mut wrong);
        output.sent_scan(&scan);
        let restarted = sent.and_then(|last_percent| {
            output.numbers.rounds.push(Round {
                round,
                image: moment.image,
                percent: moment.percent,
                waited: moment.holds,
                last_percent,
                confirmed: scan.confirmed(),
            });
            control.start()?;
            wait_until_back(pacs)?;
            Ok(last_percent)
        });
        let percent = match restarted {
            Ok(percent) => percent,
            Err(error) => {
                output.wrong(wrong);
                return Err(error);
            }
        };
        // The errors of connections that died with the PACS.
        receiver.take();

        let confirmed = scan.confirmed();
        let Moment {
            image,
            percent: at,
            holds,
        } = moment;
        output.say(&match holds {
            true => format!(
                "round {round}: killed while it waited for the rest of image {image}, after \
                 {at}%. Confirmed {confirmed} images"
            ),
            false => format!(
                "round {round}: gave the kill command at {at}% of image {image}, and kept \
                 sending. Confirmed {confirmed} images, with {percent}% of the next one sent"
            ),
        });
        if confirmed == 0 {
            let message = "confirmed nothing before it was killed";
            wrong.push(Difference::storing_all(Problem::NothingConfirmed {
                message,
            }));
        }
        scans.push(scan);
        scan::check(pacs, receiver, &mut scans[round..], wrong, output)?;

        let wrong = send_again(pacs, &mut scans[round], output)?;
        scan::check(pacs, receiver, &mut scans[round..], wrong, output)?;
    }

    // Every restart but the last is followed by a round, which shows that the PACS still
    // takes new images.
    output.stage(Stage::Recheck);
    scans.push(scan::send_few(pacs, scan::SIZE, output)?);
    output.say("checking all images again");
    scan::check(pacs, receiver, &mut scans, Vec::new(), output)?;
    output.say(&format!("{rounds} crashes: {}", output.total));
    output.finish()
}

/// Sends the image that the PACS never replied to again. Returns what is wrong.
fn send_again(pacs: &Pacs, scan: &mut Scan, output: &mut Output) -> Result<Vec<Difference>, Error> {
    let Some(image) = scan.unconfirmed() else {
        return Ok(Vec::new());
    };
    let status = associate(pacs, SOP_CLASS, |association| {
        store_one(association, &image, &mut |_| {})
    })?;
    scan.replied(status);
    output.sent(0, [status]);
    Ok(match is_confirmed(status) {
        true => Vec::new(),
        false => vec![Difference::refused(&image, status, true)],
    })
}

/// Sends images without a pause until the connection breaks. Returns how much of the last
/// image was sent. The PACS may have read less of it.
fn send_until_killed(
    pacs: &Pacs,
    control: &impl Control,
    moment: &Moment,
    scan: &mut Scan,
    wrong: &mut Vec<Difference>,
) -> Result<usize, Error> {
    let mut percent = 0;
    let (sent, killed) = thread::scope(|scope| {
        let mut killing = None;
        let sent = associate(pacs, SOP_CLASS, |association| {
            let mut dead_since = None;
            for number in 1.. {
                let image = scan.next_image();
                let status = store_one(association, &image, &mut |now| {
                    percent = now;
                    if (number, now) != (moment.image, moment.percent) {
                        return;
                    }
                    let kill = scope.spawn(|| control.kill());
                    while moment.holds && !kill.is_finished() {
                        thread::sleep(Duration::from_millis(1));
                    }
                    killing = Some(kill);
                })?;
                scan.replied(status);
                if !is_confirmed(status) {
                    wrong.push(Difference::refused(&image, status, false));
                }
                if killing.as_ref().is_some_and(|kill| kill.is_finished())
                    && dead_since.get_or_insert_with(Instant::now).elapsed() >= GRACE
                {
                    break;
                }
            }
            Ok(())
        });
        let killed = killing.map(|kill| kill.join().unwrap_or_else(|panic| resume_unwind(panic)));
        (sent, killed)
    });
    match (sent, killed) {
        (Err(_), Some(Ok(()))) => Ok(percent),
        (_, Some(Err(error))) | (Err(error), None) => Err(error),
        (Ok(()), _) => StillRunningSnafu {
            called_ae: &pacs.called_ae,
            addr: &pacs.addr,
        }
        .fail(),
    }
}

/// Asks for an association until the PACS accepts one. That takes no more than the service
/// that every PACS must have.
fn wait_until_back(pacs: &Pacs) -> Result<(), Error> {
    let started = Instant::now();
    loop {
        match associate(pacs, uids::VERIFICATION, |_| Ok(())) {
            Ok(()) => return Ok(()),
            Err(error) if started.elapsed() >= STARTUP => {
                return Err(error).context(NotBackSnafu {
                    called_ae: &pacs.called_ae,
                    addr: &pacs.addr,
                    waited: STARTUP,
                });
            }
            Err(_) => thread::sleep(Duration::from_millis(100)),
        }
    }
}
