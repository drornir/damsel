//! Sums up saved results, for the command line and as an HTML page. What a view shows
//! comes from here, so that they can't disagree.

pub mod charts;
pub mod groups;
mod html;
mod speeds;
mod summary;

use std::{fmt, fs, path::PathBuf, slice};

use anstyle::Style;
use clap::ValueEnum;
use jiff::Timestamp;
use snafu::ResultExt;

use crate::{
    color::{BAD, GOOD, UNKNOWN},
    crash,
    error::{Error, SaveReportSnafu},
    pacs::{AcceptedKind, PacsName},
    results::{self, Check, Implementation, Outcome, Results, Settings},
};
use groups::{Group, groups};

#[derive(Debug, clap::Args)]
pub struct Args {
    /// Files that checks saved their results in. Several become one report
    #[arg(required = true, value_name = "RESULTS")]
    files: Vec<PathBuf>,

    /// Also write the report as a web page, to this .html file. Replaces what is there
    // Without the ending, a forgotten name would replace the first file with results.
    #[arg(long, value_name = "FILE", value_parser = html_file)]
    html: Option<PathBuf>,

    /// List every problem, and not only an example of each kind
    #[arg(long)]
    all: bool,
}

fn html_file(path: &str) -> Result<PathBuf, String> {
    let path = PathBuf::from(path);
    match path.extension() {
        Some(ending) if ending == "html" => Ok(path),
        _ => Err("its name has to end in .html".to_owned()),
    }
}

pub fn run(args: &Args, say: &dyn Fn(String)) -> Result<(), Error> {
    let results = args.files.iter().map(|path| Results::read(path));
    let results = results.collect::<Result<Vec<_>, _>>()?;
    let report = Report::new(&results);
    summary::print(&report, args.all, say);
    if let Some(path) = &args.html {
        let dir = path.parent().map_or(Ok(()), fs::create_dir_all);
        dir.and_then(|()| fs::write(path, html::page(&report)))
            .context(SaveReportSnafu { path })?;
        eprintln!("saved the report in {}", path.display());
    }
    Ok(())
}

/// For the end of a run.
pub fn sum_up(results: &Results, say: &dyn Fn(String)) {
    summary::print(&Report::new(slice::from_ref(results)), false, say);
}

/// The checks that there are, in the order of the views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub enum Kind {
    Store,
    Find,
    Move,
    Crash,
    Load,
    Protocol,
}

impl Kind {
    fn of(settings: &Settings) -> Self {
        match settings {
            Settings::Store { .. } => Self::Store,
            Settings::Find { .. } => Self::Find,
            Settings::Move { .. } => Self::Move,
            Settings::Protocol { .. } => Self::Protocol,
            Settings::Crash { .. } => Self::Crash,
            Settings::Load { .. } => Self::Load,
        }
    }
}

/// As on the command line.
impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::Store => "store",
            Self::Find => "find",
            Self::Move => "move",
            Self::Protocol => "protocol",
            Self::Crash => "crash",
            Self::Load => "load",
        })
    }
}

/// How a check ended. The worst comes first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, ValueEnum)]
pub enum Status {
    Failed,
    CouldNotFinish,
    CouldNotRun,
    /// There are no results of it.
    NotRun,
    Passed,
}

impl Status {
    pub fn of(check: &Check) -> Self {
        match check.outcome {
            Outcome::Passed if check.problems.is_empty() => Self::Passed,
            Outcome::Passed | Outcome::Failed => Self::Failed,
            Outcome::CouldNotFinish { .. } => Self::CouldNotFinish,
            Outcome::CouldNotRun { .. } => Self::CouldNotRun,
        }
    }

    /// For the terminal.
    pub fn style(self) -> Style {
        match self {
            Self::Failed => BAD,
            Self::CouldNotFinish | Self::CouldNotRun | Self::NotRun => UNKNOWN,
            Self::Passed => GOOD,
        }
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::Failed => "FAILED",
            Self::CouldNotFinish => "could not finish",
            Self::CouldNotRun => "could not run",
            Self::NotRun => "not run",
            Self::Passed => "passed",
        })
    }
}

pub struct Report<'a> {
    pub results: &'a [Results],
    /// At least one for each PACS in the results.
    pub rows: Vec<Row<'a>>,
}

/// A PACS with the same version and settings in all of its runs, as far as we know.
pub struct Row<'a> {
    /// With a number if there are several with the same name.
    pub name: String,
    pub pacs: &'a results::Pacs,
    /// `None` if it accepted no association in any run.
    pub implementation: Option<&'a Implementation>,
    /// In the order of the views, and the oldest first.
    pub runs: Vec<Run<'a>>,
}

/// A check that was run.
pub struct Run<'a> {
    /// The file it comes from.
    pub results: &'a Results,
    pub kind: Kind,
    pub check: &'a Check,
    pub status: Status,
    pub groups: Vec<Group<'a>>,
}

/// Something that the run left out.
pub struct Gap {
    /// The name of the row, or what else it is about.
    pub about: String,
    pub what: String,
}

/// The same accepted difference in several attributes.
pub struct Accepted<'a> {
    pub kind: AcceptedKind,
    pub why: &'a str,
    /// Each with how often it came up, and in which checks.
    pub where_: Vec<(String, usize, Vec<Kind>)>,
}

impl<'a> Report<'a> {
    pub fn new(results: &'a [Results]) -> Self {
        let mut rows = Vec::<Row>::new();
        for results in results {
            for pacs in &results.pacs {
                let row = match rows.iter_mut().find(|row| row.is_same(pacs)) {
                    Some(row) => row,
                    None => rows.push_mut(Row {
                        name: pacs.name.to_string(),
                        pacs,
                        implementation: None,
                        runs: Vec::new(),
                    }),
                };
                row.implementation = row.implementation.or(pacs.implementation.as_ref());
                for check in &pacs.checks {
                    // The same file can be given twice.
                    if !row.runs.iter().any(|run| run.check == check) {
                        row.runs.push(Run {
                            results,
                            kind: Kind::of(&check.settings),
                            check,
                            status: Status::of(check),
                            groups: groups(&check.problems),
                        });
                    }
                }
            }
        }
        for name in PacsName::value_variants() {
            let same = rows.iter_mut().filter(|row| row.pacs.name == *name);
            let same = Vec::from_iter(same);
            if same.len() > 1 {
                for (number, row) in (1..).zip(same) {
                    row.name = format!("{name} #{number}");
                }
            }
        }
        for row in &mut rows {
            row.runs.sort_by_key(|run| (run.kind, run.check.started));
        }
        let order = PacsName::value_variants();
        rows.sort_by_key(|row| order.iter().position(|name| *name == row.pacs.name));
        Self { results, rows }
    }

    /// How many checks ended in each way.
    fn count(&self, status: Status) -> usize {
        let cells = |row: &Row| {
            let cells = Kind::value_variants()
                .iter()
                .map(|&kind| row.statuses(kind));
            cells.flatten().filter(|&it| it == status).count()
        };
        self.rows.iter().map(cells).sum()
    }

    /// The whole report in a sentence.
    pub fn verdict(&self) -> String {
        let count = |status| match (self.count(status), status) {
            (0, _) => None,
            (count, Status::Failed) => Some(format!("{count} failed")),
            (1, Status::NotRun) => Some("1 was not run".to_owned()),
            (count, Status::NotRun) => Some(format!("{count} were not run")),
            (count, status) => Some(format!("{count} {status}")),
        };
        let all: usize = Status::value_variants()
            .iter()
            .map(|&it| self.count(it))
            .sum();
        let parts = Vec::from_iter(Status::value_variants().iter().filter_map(|&it| count(it)));
        match &parts[..] {
            [] => "There are no results".to_owned(),
            [_] if self.count(Status::Passed) == all => format!("All {all} checks passed"),
            parts => format!("Of {all} checks, {}", and(parts)),
        }
    }

    /// The worst status there is.
    pub fn worst(&self) -> Status {
        let mut all = Status::value_variants().iter();
        let worst = all.find(|&&status| self.count(status) > 0);
        worst.copied().unwrap_or(Status::NotRun)
    }

    /// What these runs left out of what the harness can test.
    pub fn gaps(&self) -> Vec<Gap> {
        let mut gaps = Vec::from_iter(self.rows.iter().flat_map(Row::gaps));
        let is_there = |name: &&PacsName| self.rows.iter().any(|row| row.pacs.name == **name);
        let missing = PacsName::value_variants()
            .iter()
            .filter(|name| !is_there(name));
        gaps.extend(missing.map(|name| Gap {
            about: name.to_string(),
            what: "Not in these results at all.".to_owned(),
        }));
        gaps
    }
}

impl<'a> Row<'a> {
    fn is_same(&self, pacs: &results::Pacs) -> bool {
        fn key(pacs: &results::Pacs) -> impl PartialEq {
            // Whether the setup is certain can differ from run to run.
            let setup = pacs.setup.as_ref();
            (
                pacs.name,
                &pacs.addr,
                &pacs.called_ae,
                &pacs.calling_ae,
                setup.map(|setup| (&setup.version, &setup.files)),
            )
        }
        // A PACS that is down doesn't say what it is.
        let implementation = self.implementation.zip(pacs.implementation.as_ref());
        key(self.pacs) == key(pacs) && implementation.is_none_or(|(one, other)| one == other)
    }

    /// Whether there are others with the same name.
    pub fn has_number(&self) -> bool {
        self.name != self.pacs.name.to_string()
    }

    /// The version that we set up, and what the PACS says that it is.
    pub fn identity(&self) -> (String, String) {
        let version = self.pacs.setup.as_ref().map(|setup| setup.version.clone());
        let itself = self.implementation.map(|it| {
            let parts = [&it.version_name, &it.class_uid];
            let parts = parts.into_iter().flatten().map(ToString::to_string);
            Vec::from_iter(parts).join(", ")
        });
        (
            version.unwrap_or("Unknown version, not the one of tests/e2e/other-pacs".to_owned()),
            itself
                .filter(|it| !it.is_empty())
                .unwrap_or("nothing".to_owned()),
        )
    }

    /// The runs of a check.
    pub fn runs(&self, kind: Kind) -> impl Iterator<Item = &Run<'a>> {
        self.runs.iter().filter(move |run| run.kind == kind)
    }

    /// How each run of a check ended.
    pub fn statuses(&self, kind: Kind) -> Vec<Status> {
        let statuses = Vec::from_iter(self.runs(kind).map(|run| run.status));
        match statuses.is_empty() {
            true => vec![Status::NotRun],
            false => statuses,
        }
    }

    pub fn accepted(&self) -> Vec<Accepted<'a>> {
        let mut all = Vec::<Accepted>::new();
        for run in &self.runs {
            for accepted in &run.check.accepted {
                let is_it =
                    |it: &&mut Accepted| (it.kind, it.why) == (accepted.kind, &accepted.why);
                let entry = match all.iter_mut().find(is_it) {
                    Some(entry) => entry,
                    None => all.push_mut(Accepted {
                        kind: accepted.kind,
                        why: &accepted.why,
                        where_: Vec::new(),
                    }),
                };
                let attribute = accepted.attribute.as_ref().map(|it| it.name.clone());
                let attribute = attribute.or_else(|| accepted.what.clone());
                let level = accepted.level.map(groups::several);
                let what = match (attribute, level) {
                    (Some(attribute), Some(level)) => format!("{attribute} of {level}"),
                    (Some(what), None) => what,
                    (None, Some(what)) => what.to_owned(),
                    (None, None) => String::new(),
                };
                let place = match entry.where_.iter_mut().find(|(it, ..)| *it == what) {
                    Some(place) => place,
                    None => entry.where_.push_mut((what, 0, Vec::new())),
                };
                place.1 += accepted.times;
                if !place.2.contains(&run.kind) {
                    place.2.push(run.kind);
                }
            }
        }
        all
    }

    fn gaps(&self) -> Vec<Gap> {
        // What, and the checks that it is true for.
        let mut gaps = Vec::<(String, Vec<Kind>)>::new();
        let mut add = |what: String, kind| match gaps.iter_mut().find(|(it, _)| *it == what) {
            Some((_, kinds)) if kinds.contains(&kind) => {}
            Some((_, kinds)) => kinds.push(kind),
            None => gaps.push((what, vec![kind])),
        };
        for &kind in Kind::value_variants() {
            if self.runs(kind).next().is_none() {
                add("Not run.".to_owned(), kind);
            }
            for run in self.runs(kind) {
                run.gaps(&mut |what| add(what, kind));
            }
        }
        let gaps = gaps.into_iter().map(|(what, kinds)| Gap {
            about: self.name.clone(),
            what: format!("{}: {what}", list(&kinds)),
        });
        gaps.collect()
    }
}

impl Run<'_> {
    /// What failed, if the check didn't get to the end, followed by its causes.
    pub fn error(&self) -> Option<String> {
        match &self.check.outcome {
            Outcome::CouldNotFinish { error } | Outcome::CouldNotRun { error } => {
                Some(groups::chain(error))
            }
            Outcome::Passed | Outcome::Failed => None,
        }
    }

    fn gaps(&self, add: &mut impl FnMut(String)) {
        let numbers = &self.check.numbers;
        match self.status {
            Status::CouldNotRun => return add("Could not run, so it says nothing.".to_owned()),
            Status::CouldNotFinish => add("Stopped halfway, so the rest is unknown.".to_owned()),
            _ => {}
        }
        for not_accepted in &numbers.not_accepted {
            let images = count(not_accepted.images, "image");
            add(format!(
                "{images} not sent, because the PACS doesn't accept {}.",
                not_accepted.what
            ));
        }
        if let Some(images @ 1..) = numbers.not_compared {
            add(format!(
                "{} came back in another format, with pixels that could not be compared.",
                count(images, "image")
            ));
        }
        match self.check.settings {
            Settings::Store { real_images }
            | Settings::Find { real_images }
            | Settings::Move { real_images, .. } => {
                if !real_images {
                    add("No real images, only fake ones.".to_owned());
                }
            }
            Settings::Crash { .. } => {
                let rounds = numbers.rounds.len();
                if rounds < crash::ROUNDS.into() {
                    let crashes = if rounds == 1 { "crash" } else { "crashes" };
                    add(format!(
                        "Only {rounds} {crashes}, each at another moment. By default there are {}.",
                        crash::ROUNDS
                    ));
                }
            }
            Settings::Protocol { .. } | Settings::Load { .. } => {}
        }
    }
}

/// Such as "1 image" and "2 images".
pub fn count(number: usize, what: &str) -> String {
    match number {
        1 => format!("1 {what}"),
        _ => format!("{number} {what}s"),
    }
}

/// Such as "1, 2 and 3".
pub fn and(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

pub fn list(kinds: &[Kind]) -> String {
    Vec::from_iter(kinds.iter().map(Kind::to_string)).join(", ")
}

pub fn date(time: Timestamp) -> String {
    time.strftime("%Y-%m-%d %H:%M UTC").to_string()
}

/// Of at least two digits, as more aren't the same the next time anyway.
pub fn rounded(number: f64) -> String {
    match number {
        ..9.95 => format!("{number:.1}"),
        _ => format!("{number:.0}"),
    }
}

/// Errors can have several lines.
fn one_line(text: &str) -> String {
    let lines = text
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty());
    Vec::from_iter(lines).join(" ")
}

/// Shows what could take over a terminal, or make text look like something it isn't. A PACS
/// can put anything in a value.
pub fn harmless(text: &str) -> String {
    let is_harmful = |char: char| {
        char.is_control()
            || matches!(char,
                // Invisible, or changing the direction of what comes after it.
                '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e0fff}')
    };
    let mut shown = String::with_capacity(text.len());
    for char in text.chars() {
        match is_harmful(char) {
            true => shown.extend(char.escape_unicode()),
            false => shown.push(char),
        }
    }
    shown
}
