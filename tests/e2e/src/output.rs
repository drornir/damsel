//! What a check says along the way, and what it keeps for the results.

use std::{
    collections::{BTreeMap, BTreeSet},
    time::Instant,
};

use anstyle::Style;
use jiff::Timestamp;
use snafu::ensure;

use crate::{
    color::{BAD, PLAIN, paint},
    compare::{Difference, Finding},
    error::{DifferencesSnafu, Error},
    find::Name,
    known_set::{Image, is_confirmed},
    pacs::{Accepted, Pacs},
    private::Private,
    progress::Now,
    results::{self, Check, Numbers, Object, Outcome, Problem, Settings, Stage, chain, hex},
    scan::{Found, Scan},
};

/// Passes on every line, and records what the check finds.
pub struct Output<'a> {
    pacs: &'a Pacs,
    /// Gets each line.
    say: &'a dyn Fn(String),
    /// What every line starts with.
    pub heading: String,
    /// Hears about every step.
    pub watch: &'a dyn Fn(&Now),
    pub private: Private,
    /// What the next lines and problems are about.
    stage: Option<Stage>,
    started: (Timestamp, Instant),
    /// Of all images so far.
    pub total: Found,
    decompressed: BTreeSet<Name>,
    /// Whether the PACS has replied to an image.
    has_reply: bool,
    /// Without what is counted above.
    pub numbers: Numbers,
    problems: Vec<Problem>,
    accepted: BTreeMap<Accepted, usize>,
}

impl<'a> Output<'a> {
    pub fn new(pacs: &'a Pacs, say: &'a dyn Fn(String)) -> Self {
        Self {
            pacs,
            say,
            heading: pacs.name.to_string(),
            watch: &|_| {},
            private: Private::new(),
            stage: None,
            started: (Timestamp::now(), Instant::now()),
            total: Found::default(),
            decompressed: BTreeSet::new(),
            has_reply: false,
            numbers: Numbers::default(),
            problems: Vec::new(),
            accepted: BTreeMap::new(),
        }
    }

    pub fn stage(&mut self, stage: Stage) {
        self.stage = Some(stage);
        self.now();
    }

    fn now(&self) {
        (self.watch)(&Now {
            stage: self.stage,
            queries: self.numbers.queries_answered,
            lost: self.total.lost.len(),
            wrong: self.problems.len(),
        });
    }

    pub fn say(&self, what: &str) {
        self.say_in(PLAIN, what);
    }

    fn say_in(&self, style: Style, what: &str) {
        let about = match self.stage {
            Some(Stage::Scanners(1)) => "1 scanner: ".to_owned(),
            Some(Stage::Scanners(number)) => format!("{number} scanners: "),
            _ => String::new(),
        };
        let what = self.private.without_patients(what);
        let what = paint(style, &what);
        (self.say)(format!("{}: {about}{what}", self.heading));
    }

    /// Says what is wrong. Messages that only differ in their numbers and quoted values,
    /// such as UIDs, share a line.
    pub fn wrong(&mut self, differences: Vec<Difference>) {
        let mut groups = BTreeMap::<String, (usize, String)>::new();
        for difference in differences {
            let problem = Problem::new(&difference, self.stage, &self.private);
            self.problems.push(problem);
            let message = difference.to_string();
            groups.entry(kind(&message)).or_insert((0, message)).0 += 1;
        }
        for (times, message) in groups.into_values() {
            match times {
                1 => self.say_in(BAD, &message),
                _ => self.say_in(BAD, &format!("{times} times, such as: {message}")),
            }
        }
    }

    pub fn found(&mut self, finding: Finding) {
        match finding {
            Finding::Asked => self.numbers.queries += 1,
            Finding::Answered => self.numbers.queries_answered += 1,
            Finding::Wrong(difference) => self.wrong(vec![difference]),
            Finding::Accepted(accepted) => *self.accepted.entry(accepted).or_default() += 1,
            Finding::Decompressed(image) => {
                self.decompressed.insert(image);
            }
        }
        self.now();
    }

    /// The PACS said something, so the check says something about the PACS.
    pub fn replied(&mut self) {
        self.has_reply = true;
    }

    /// Counts images that were sent, and the statuses that the PACS replied with.
    pub fn sent(&mut self, images: usize, replies: impl IntoIterator<Item = u16>) {
        self.numbers.images += images;
        for status in replies {
            self.has_reply = true;
            self.total.confirmed += usize::from(is_confirmed(status));
        }
    }

    pub fn sent_scan(&mut self, scan: &Scan) {
        scan.hide_patient(&mut self.private);
        self.sent(scan.len(), scan.replies());
    }

    pub fn warned(&mut self, image: &Image, status: u16) {
        self.say(&format!("stored {image} with warning 0x{status:04X}"));
        self.numbers.with_warning.push(results::Warned {
            image: Object::new(&image.name(), &self.private),
            status: hex(status),
        });
    }

    pub fn not_accepted(&mut self, what: &str, images: usize) {
        self.say(&format!("does not accept {what}: {images} not sent"));
        let what = self.private.text(what);
        let not_accepted = results::NotAccepted { what, images };
        self.numbers.not_accepted.push(not_accepted);
    }

    /// The number of different images that came back without their compression.
    pub fn decompressed(&self) -> usize {
        self.decompressed.len()
    }

    /// Fails if anything was wrong.
    pub fn finish(&self) -> Result<(), Error> {
        ensure!(
            self.problems.is_empty(),
            DifferencesSnafu {
                pacs: self.pacs.name,
                count: self.problems.len()
            }
        );
        Ok(())
    }

    /// The results of the check, which ended with `result`.
    pub fn into_check(self, settings: Settings, result: &Result<(), Error>) -> Check {
        let outcome = match result {
            Ok(()) if self.problems.is_empty() => Outcome::Passed,
            Ok(()) | Err(Error::Differences { .. }) => Outcome::Failed,
            Err(error) => {
                let error = chain(error, &self.private);
                match self.has_reply {
                    true => Outcome::CouldNotFinish { error },
                    false => Outcome::CouldNotRun { error },
                }
            }
        };
        let keeps_no_count = matches!(
            settings,
            Settings::Store { .. }
                | Settings::Find { .. }
                | Settings::Move { .. }
                | Settings::Protocol { .. }
        );
        let is_move = matches!(settings, Settings::Move { .. });
        let decompressed = is_move.then_some(self.decompressed());
        let (started, clock) = self.started;
        let accepted = self.accepted.iter();
        Check {
            started,
            seconds: clock.elapsed().as_millis() as f64 / 1000.0,
            outcome,
            numbers: Numbers {
                confirmed: self.total.confirmed,
                decompressed,
                lost: (!keeps_no_count).then_some(self.total.lost.len()),
                changed: (!keeps_no_count).then_some(self.total.changed.len()),
                ..self.numbers
            },
            problems: self.problems,
            accepted: accepted
                .map(|(accepted, &times)| results::Accepted::new(accepted, times))
                .collect(),
            settings,
        }
    }
}

/// The message without what is different each time.
pub fn kind(message: &str) -> String {
    let unquoted = Vec::from_iter(message.split('"').step_by(2)).join("\"");
    let words = unquoted.split(' ').map(|word| match word.contains("0x") {
        true => word.to_owned(), // a status
        false => word.replace(|char: char| char.is_ascii_digit(), ""),
    });
    Vec::from_iter(words).join(" ")
}
