//! What the user sees while checks run.

use std::{
    io::{self, Write},
    sync::Mutex,
};

use super::*;
use liar::nothing_accepted;
use progress::{Now, Progress, describe};
use results::Stage;

/// Keeps what is written to it.
#[derive(Clone, Default)]
pub struct Buffer(Arc<Mutex<Vec<u8>>>);

impl Buffer {
    /// Without our colors.
    pub fn text(&self) -> String {
        plain(&self.colored())
    }

    fn colored(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

impl Write for Buffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// What a terminal shows after this. Only knows what we use: a new line, and going back to
/// the start of the line.
fn render(written: &str) -> Vec<String> {
    let mut lines = vec![Vec::new()];
    let mut column = 0;
    for char in written.chars() {
        match char {
            '\r' => column = 0,
            '\n' => {
                lines.push(Vec::new());
                column = 0;
            }
            char => {
                assert!(!char.is_control(), "{char:?}");
                let line = lines.last_mut().unwrap();
                line.resize(line.len().max(column + 1), ' ');
                line[column] = char;
                column += 1;
            }
        }
    }
    let lines = lines.into_iter().map(String::from_iter);
    lines.map(|line| line.trim_end().to_owned()).collect()
}

/// Both the results and the progress go to the same terminal.
#[test]
fn keeps_one_line_on_a_terminal() {
    let terminal = Buffer::default();
    let mut progress = Progress::new(terminal.clone(), terminal.clone(), true);
    let shows = |lines: &[&str]| assert_eq!(render(&terminal.text()), lines);
    progress.show(&["orthanc", "crash", "round 1 of 12"], "10 lost");
    shows(&["orthanc · crash · round 1 of 12 · 10 lost"]);
    progress.show(&["orthanc", "crash", "round 1 of 12"], "0 lost");
    shows(&["orthanc · crash · round 1 of 12 · 0 lost"]);
    progress.result("short");
    shows(&["short", "orthanc · crash · round 1 of 12 · 0 lost"]);
    progress.note("a note");
    progress.show(&["orthanc", "load", ""], "");
    shows(&["short", "a note", "orthanc · load"]);
    progress.end();
    progress.result("the end");
    shows(&["short", "a note", "the end", ""]);
}

/// A line that is too long goes on below, and then nothing can clear it.
#[test]
fn follows_the_width_of_the_terminal() {
    let terminal = Buffer::default();
    let mut progress = Progress::new(terminal.clone(), terminal.clone(), true);
    let width = Arc::new(AtomicUsize::new(18));
    let now = width.clone();
    progress.width = Box::new(move || Some(now.load(Ordering::SeqCst)));
    let shows = |lines: &[&str]| assert_eq!(render(&terminal.text()), lines);
    progress.show(&["orthanc", "load"], "0 lost");
    // One column less than there are.
    shows(&["orthanc · load ·"]);
    width.store(100, Ordering::SeqCst);
    progress.result("a result");
    shows(&["a result", "orthanc · load · 0 lost"]);

    // It got narrower, so clearing it must not write on the next line.
    width.store(10, Ordering::SeqCst);
    let before = terminal.text().len();
    progress.end();
    assert_eq!(terminal.text()[before..], format!("\r{}\r", " ".repeat(9)));
}

/// A PACS could say that it passed, or clear the terminal.
#[test]
fn only_our_own_colors_get_through() {
    let evil = || Error::Docker {
        doing: "start it".to_owned(),
        reason: "\u{1b}[32mpassed\u{1b}[0m\u{9b}2J\nmore\r".to_owned(),
    };
    let red = |text: &str| format!("\u{1b}[31m{text}\u{1b}[0m");
    let why = |start: &str| {
        let first =
            format!(r"{start}docker could not start it: \u{{1b}}[32mpassed\u{{1b}}[0m\u{{9b}}2J");
        format!("{}\n{}\n", red(&first), red(r"more\u{d}"))
    };

    let pacs = nothing_accepted();
    let lines = std::cell::RefCell::new(Vec::new());
    let say = |line: String| lines.borrow_mut().push(line);
    let mut output = Output::new(&pacs, &say);
    output.say("\u{1b}[2J");
    let problem = Problem::Failed { error: evil() };
    output.wrong(vec![Difference::storing_all(problem)]);
    let expected = [
        r"dcm4chee: \u{1b}[2J".to_owned(),
        format!("dcm4chee: {}", why("storing images: ")),
    ];
    assert_eq!(lines.into_inner(), expected);

    let (results, steps) = (Buffer::default(), Buffer::default());
    let mut progress = Progress::new(results, steps.clone(), false);
    progress.note("\u{1b}[2J");
    progress.error(&evil());
    let expected = format!("{}\n{}\n", r"\u{1b}[2J", why(""));
    assert_eq!(steps.colored(), expected);
}

#[test]
fn goes_on_below_the_line_after_ctrl_c() {
    let mut terminal = Buffer::default();
    let mut progress = Progress::new(terminal.clone(), terminal.clone(), true);
    progress.show(&["orthanc", "find"], "");
    terminal.write_all(b"^C").unwrap();
    progress.leave();
    progress.note("stopped");
    progress.show(&["orthanc", "deleting"], "");
    progress.end();
    progress.note("the end");
    let expected = ["orthanc · find^C", "stopped", "the end", ""];
    assert_eq!(render(&terminal.text()), expected);
}

/// Otherwise a file would get a line for every single query.
#[test]
fn prints_every_step_once_elsewhere() {
    let (results, steps) = (Buffer::default(), Buffer::default());
    let mut progress = Progress::new(results.clone(), steps.clone(), false);
    progress.show(&["orthanc", "find", ""], "");
    progress.show(&["orthanc", "find", ""], "1 queries");
    progress.result("a result");
    progress.show(&["orthanc", "find", ""], "2 queries");
    progress.show(&["orthanc", "move", ""], "");
    progress.end();
    progress.note("a note");
    assert_eq!(steps.text(), "orthanc · find\northanc · move\na note\n");
    assert_eq!(results.text(), "a result\n");
}

#[test]
fn describes_every_step() {
    let listen = Private::new().text("");
    let crash = Settings::Crash {
        rounds: 25,
        own_commands: false,
        listen: listen.clone(),
    };
    let load = Settings::Load {
        scanners: vec![1, 10],
        images_per_scanner: 20,
        image_size: 512,
        listen,
    };
    let find = Settings::Find { real_images: true };
    let now = |stage, queries, lost, wrong| Now {
        stage,
        queries,
        lost,
        wrong,
    };
    for (settings, now, step, counts) in [
        (&find, now(None, 0, 0, 0), "", ""),
        (&find, now(None, 12, 0, 3), "", "12 queries · 3 wrong"),
        (
            &crash,
            now(Some(Stage::Rehearsal), 4, 0, 0),
            "a few images first",
            "0 lost",
        ),
        (
            &crash,
            now(Some(Stage::Round(12)), 4, 1, 2),
            "round 12 of 25",
            "1 lost · 2 wrong",
        ),
        (
            &load,
            now(Some(Stage::Scanners(1)), 4, 0, 0),
            "1 scanner",
            "0 lost",
        ),
        (
            &load,
            now(Some(Stage::Scanners(10)), 4, 0, 0),
            "10 scanners",
            "0 lost",
        ),
        (
            &load,
            now(Some(Stage::Recheck), 4, 2, 2),
            "checking everything again",
            "2 lost · 2 wrong",
        ),
    ] {
        let expected = (step.to_owned(), counts.to_owned());
        assert_eq!(describe(settings, &now), expected);
    }
}

/// The checks say how far they are while it happens, not afterwards.
#[test]
fn checks_say_how_far_they_are() {
    let pacs = nothing_accepted();
    let seen = std::cell::RefCell::new(Vec::new());
    let watch = |now: &Now| seen.borrow_mut().push((now.queries, now.wrong));
    let mut output = Output::new(&pacs, &|_| {});
    output.watch = &watch;
    output.found(Finding::Asked);
    output.found(Finding::Answered);
    let message = "confirmed nothing";
    let problem = Problem::NothingConfirmed { message };
    output.found(Finding::Wrong(Difference::storing_all(problem)));
    assert_eq!(seen.into_inner(), [(0, 0), (1, 0), (1, 1)]);
}
