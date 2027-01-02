//! Says what is going on, without getting in the way of the results.

use std::{
    io::{self, IsTerminal, Write},
    os::fd::AsFd,
};

use rustix::termios::tcgetwinsize;
use snafu::Report;

use crate::{
    color::{BAD, Colors, LESS, PLAIN, paint},
    error::Error,
    results::{Settings, Stage},
};

/// How far a check is.
#[derive(Debug, Default)]
pub struct Now {
    pub stage: Option<Stage>,
    /// That the PACS answered.
    pub queries: usize,
    pub lost: usize,
    pub wrong: usize,
}

/// What the check is doing, and what it counted so far.
pub fn describe(settings: &Settings, now: &Now) -> (String, String) {
    let step = match (now.stage, settings) {
        (None, _) => String::new(),
        (Some(Stage::Rehearsal), _) => "a few images first".to_owned(),
        (Some(Stage::Round(round)), Settings::Crash { rounds, .. }) => {
            format!("round {round} of {rounds}")
        }
        (Some(Stage::Round(round)), _) => format!("round {round}"),
        (Some(Stage::Scanners(1)), _) => "1 scanner".to_owned(),
        (Some(Stage::Scanners(number)), _) => format!("{number} scanners"),
        (Some(Stage::Recheck), _) => "checking everything again".to_owned(),
    };
    let mut counts = Vec::new();
    match settings {
        Settings::Crash { .. } | Settings::Load { .. } => counts.push(format!("{} lost", now.lost)),
        _ if now.queries > 0 => counts.push(format!("{} queries", now.queries)),
        _ => {}
    }
    if now.wrong > 0 {
        counts.push(format!("{} wrong", now.wrong));
    }
    (step, counts.join(" · "))
}

/// Writes the results to one place, and the progress to another, which can be the same
/// terminal.
pub struct Progress {
    results: Box<dyn Write + Send>,
    progress: Box<dyn Write + Send>,
    /// Whether the progress is a single line that changes. Otherwise every step is a line.
    is_live: bool,
    /// How many columns the terminal has, if anyone knows.
    pub width: Box<dyn Fn() -> Option<usize> + Send>,
    /// What the live line says.
    line: String,
    /// How many characters of it are on the terminal.
    drawn: usize,
    step: String,
}

/// Nobody may be reading anymore, as in `| head`. The run goes on for the file, so all of
/// this ignores errors.
impl Progress {
    pub fn new(
        results: impl Write + Send + 'static,
        progress: impl Write + Send + 'static,
        is_live: bool,
    ) -> Self {
        Self {
            results: Box::new(results),
            progress: Box::new(progress),
            is_live,
            width: Box::new(|| None),
            line: String::new(),
            drawn: 0,
            step: String::new(),
        }
    }

    pub fn standard(colors: Colors) -> Self {
        let is_live = io::stderr().is_terminal();
        Self {
            width: Box::new(|| columns(io::stderr())),
            ..Self::new(colors.stdout(), colors.stderr(), is_live)
        }
    }

    /// Joins the parts that aren't empty. Without a live line, this says nothing if only
    /// the counts are new.
    pub fn show(&mut self, step: &[&str], counts: &str) {
        let join = |parts: &[&str]| {
            let parts = parts.iter().filter(|part| !part.is_empty());
            Vec::from_iter(parts.copied()).join(" · ")
        };
        let step = join(step);
        let line = join(&[&step, counts]);
        if self.is_live {
            self.clear();
            self.line = line;
            self.draw();
        } else if step != self.step {
            let _ = writeln!(self.progress, "{}", paint(LESS, &line));
        }
        self.step = step;
    }

    /// A line for the results, as `paint` made it.
    pub fn result(&mut self, line: &str) {
        self.clear();
        let _ = writeln!(self.results, "{line}");
        let _ = self.results.flush();
        self.draw();
    }

    /// Something else that should stay on the terminal.
    pub fn note(&mut self, line: &str) {
        self.add(&paint(PLAIN, line));
    }

    pub fn error(&mut self, error: &Error) {
        self.add(&paint(BAD, &Report::from_error(error).to_string()));
    }

    fn add(&mut self, line: &str) {
        self.clear();
        let _ = writeln!(self.progress, "{line}");
        self.draw();
    }

    pub fn end(&mut self) {
        self.clear();
        self.line.clear();
    }

    /// Goes on below the live line, for when the terminal added to it, as in `^C`.
    pub fn leave(&mut self) {
        if !self.line.is_empty() {
            let _ = writeln!(self.progress);
            self.line.clear();
        }
    }

    /// Leaves the cursor at the start of an empty line.
    fn clear(&mut self) {
        if !self.line.is_empty() {
            let spaces = " ".repeat(self.drawn.min(self.room()));
            let _ = write!(self.progress, "\r{spaces}\r");
            let _ = self.progress.flush();
        }
    }

    fn draw(&mut self) {
        let line = String::from_iter(self.line.chars().take(self.room()));
        self.drawn = line.chars().count();
        let _ = write!(self.progress, "{}", paint(LESS, &line));
        let _ = self.progress.flush();
    }

    /// How long the live line can be. Nothing can clear a line that went on below. The last
    /// column stays free, because some terminals go on below as soon as it is full.
    fn room(&self) -> usize {
        (self.width)().map_or(usize::MAX, |width| width.saturating_sub(1))
    }
}

/// A terminal that doesn't know its width says 0.
fn columns(terminal: impl AsFd) -> Option<usize> {
    let size = tcgetwinsize(terminal).ok()?;
    (size.ws_col > 0).then_some(size.ws_col.into())
}
