//! What the harness writes to a terminal and elsewhere, as another program sees it.

#![expect(
    clippy::unwrap_used,
    reason = "Clippy only knows that tests may do this inside of the test functions"
)]

use std::{
    env,
    fs::{self, File, Permissions},
    io::{PipeReader, Read, pipe},
    os::{fd::OwnedFd, unix::fs::PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
};

use rustix::{
    fs::{Mode, OFlags, open},
    pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt},
    termios::{Winsize, tcdrain, tcsetwinsize},
};
use uuid::Uuid;

/// Everything that has a say in the colors.
const VARIABLES: [&str; 5] = ["NO_COLOR", "CLICOLOR", "CLICOLOR_FORCE", "TERM", "CI"];

/// What docker says when it can't start the PACS.
const EVIL: &str = "\u{1b}[32mpassed\u{1b}[0m \u{1b}[2J";
const HARMLESS: &str = r"\u{1b}[32mpassed\u{1b}[0m \u{1b}[2J";

/// A directory with a docker that can't start anything. It goes away with the test.
struct Dir {
    path: PathBuf,
    /// Of its terminals. They don't know it if it is 0.
    width: u16,
}

impl Dir {
    fn new() -> Self {
        let dir = env::temp_dir().join(format!("damsel-e2e-{}", Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let docker = dir.join("docker");
        let script = r"case $* in
            *' up '*) printf '\033[32mpassed\033[0m \033[2J' >&2; exit 1
        esac";
        fs::write(&docker, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(docker, Permissions::from_mode(0o755)).unwrap();
        Self {
            path: dir,
            width: 0,
        }
    }

    fn results(&self) -> PathBuf {
        self.path.join("results.json")
    }

    /// Checks a PACS that doesn't start, which writes to both streams.
    fn all(&self, options: &[&str], vars: &[(&str, &str)], terminals: [bool; 2]) -> Ran {
        let results = self.results();
        let args = ["--pacs", "orthanc", "--no-real-images", "--results"];
        let args = args.iter().copied().chain([results.to_str().unwrap()]);
        let args = args.chain(options.iter().copied()).chain(["all"]);
        let ran = self.run(&Vec::from_iter(args), vars, terminals);
        assert_eq!(ran.code, Some(1), "{ran:?}");
        ran
    }

    /// `terminals` is whether stdout and stderr are one. Otherwise they are pipes.
    fn run(&self, args: &[&str], vars: &[(&str, &str)], terminals: [bool; 2]) -> Ran {
        let mut command = Command::new(env!("CARGO_BIN_EXE_damsel-e2e"));
        for name in VARIABLES {
            command.env_remove(name);
        }
        // Never the real docker.
        let path = format!("{}:/bin:/usr/bin", self.path.display());
        command.args(args).env("PATH", path).env("TERM", "xterm");
        command.envs(vars.iter().copied()).stdin(Stdio::null());
        let [(stdout, out), (stderr, err)] = terminals.map(|it| stream(it, self.width));
        command.stdout(stdout.try_clone().unwrap());
        command.stderr(stderr.try_clone().unwrap());
        let status = command.status().unwrap();
        drop(command);
        for (stream, is_terminal) in [stdout, stderr].into_iter().zip(terminals) {
            if is_terminal {
                // Closing it can throw away what nobody has read yet.
                tcdrain(&stream).unwrap();
            }
        }
        Ran {
            out: out.join().unwrap(),
            err: err.join().unwrap(),
            code: status.code(),
        }
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Debug)]
struct Ran {
    out: String,
    err: String,
    code: Option<i32>,
}

/// What to write to, and who reads it.
fn stream(is_terminal: bool, width: u16) -> (File, thread::JoinHandle<String>) {
    let (mut reader, writer) = match is_terminal {
        true => terminal(width),
        false => {
            let (reader, writer): (PipeReader, _) = pipe().unwrap();
            (
                File::from(OwnedFd::from(reader)),
                File::from(OwnedFd::from(writer)),
            )
        }
    };
    let read = move || {
        let mut all = Vec::new();
        // On Linux, a terminal ends with an error.
        let _ = reader.read_to_end(&mut all);
        // A terminal gets both for a new line.
        String::from_utf8(all).unwrap().replace("\r\n", "\n")
    };
    (writer, thread::spawn(read))
}

fn terminal(width: u16) -> (File, File) {
    let ours = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
    grantpt(&ours).unwrap();
    unlockpt(&ours).unwrap();
    let name = ptsname(&ours, Vec::new()).unwrap();
    let theirs = open(name, OFlags::RDWR | OFlags::NOCTTY, Mode::empty()).unwrap();
    let size = Winsize {
        ws_row: 50,
        ws_col: width,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    tcsetwinsize(&theirs, size).unwrap();
    (ours.into(), theirs.into())
}

/// Without any color codes. What shows of the codes of others stays.
fn strip(text: &str) -> String {
    let mut parts = text.split("\u{1b}[");
    let first = parts.next().unwrap().to_owned();
    let rest = parts.map(|part| part.split_once('m').expect("only colors").1);
    first + &String::from_iter(rest)
}

fn is_colored(text: &str) -> bool {
    text.contains('\u{1b}')
}

const BOTH: [bool; 2] = [true, true];
const NONE: [bool; 2] = [false, false];

#[test]
fn colors_only_where_it_should() {
    let dir = Dir::new();
    let (auto, always) = (&["--color", "auto"][..], &["--color", "always"][..]);
    let never = &["--color=never"][..];
    let expected = dir.all(&[], &[], NONE).out;
    for (options, vars, terminals, colored) in [
        (&[][..], &[][..], BOTH, BOTH),
        (auto, &[], BOTH, BOTH),
        (auto, &[], NONE, NONE),
        (auto, &[], [true, false], [true, false]),
        (auto, &[], [false, true], [false, true]),
        (auto, &[("NO_COLOR", "1")], BOTH, NONE),
        (auto, &[("NO_COLOR", "0")], BOTH, NONE),
        (auto, &[("NO_COLOR", "")], BOTH, BOTH),
        (auto, &[("TERM", "dumb")], BOTH, NONE),
        (auto, &[("TERM", "dumb"), ("CI", "1")], BOTH, NONE),
        (auto, &[("TERM", "dumb"), ("CLICOLOR", "1")], BOTH, NONE),
        (auto, &[("CLICOLOR_FORCE", "1")], NONE, BOTH),
        (
            auto,
            &[("CLICOLOR_FORCE", "1"), ("TERM", "dumb")],
            NONE,
            BOTH,
        ),
        (auto, &[("CLICOLOR_FORCE", "")], NONE, NONE),
        (
            auto,
            &[("CLICOLOR_FORCE", ""), ("TERM", "dumb"), ("CI", "1")],
            BOTH,
            NONE,
        ),
        (
            auto,
            &[("CLICOLOR_FORCE", "1"), ("NO_COLOR", "1")],
            BOTH,
            NONE,
        ),
        (always, &[], NONE, BOTH),
        (always, &[("NO_COLOR", "1"), ("TERM", "dumb")], NONE, BOTH),
        (never, &[], BOTH, NONE),
        (never, &[("CLICOLOR_FORCE", "1")], BOTH, NONE),
    ] {
        let ran = dir.all(options, vars, terminals);
        let about = format!("{options:?} {vars:?} {terminals:?}: {ran:#?}");
        assert_eq!(
            [&ran.out, &ran.err].map(|it| is_colored(it)),
            colored,
            "{about}"
        );
        // Nothing else depends on the colors.
        assert_eq!(strip(&ran.out), expected, "{about}");
        let saved = fs::read_to_string(dir.results()).unwrap();
        // That is how JSON would write our codes. The docker of this test has others.
        let codes = saved.matches(r"\u001b").count();
        assert_eq!(
            codes,
            saved
                .matches(r"\u001b[32mpassed\u001b[0m \u001b[2J")
                .count()
                * 3
        );
    }
}

#[test]
fn says_it_in_words_too() {
    let dir = Dir::new();
    let why = format!("docker could not start damsel-orthanc: {HARMLESS}");
    let names = "store, find, move, crash, load, protocol";
    let plain = dir.all(&[], &[], NONE);
    assert!(
        plain
            .out
            .starts_with(&format!("orthanc: {names}: could not run: {why}\n\n"))
    );
    let path = dir.results();
    let expected = format!(
        "orthanc · starting\northanc · deleting\nsaved the results in {}\nError: 6 of 6 checks \
         did not pass\n\n",
        path.display()
    );
    assert_eq!(plain.err, expected);

    let colored = dir.all(&["--color", "always"], &[], NONE);
    let yellow = "\u{1b}[33mcould not run\u{1b}[0m";
    let first = format!("orthanc: {names}: {yellow}: {why}\n\n");
    assert!(colored.out.starts_with(&first), "{}", colored.out);
    let row = format!("\northanc  {}\n", [yellow; 6].join("  "));
    assert!(colored.out.contains(&row), "{}", colored.out);
    let problem = format!("\n\u{1b}[31m  {why}\u{1b}[0m\n");
    assert!(colored.out.contains(&problem), "{}", colored.out);
    assert!(!colored.out.contains(EVIL));
    let steps = "\u{1b}[2morthanc · starting\u{1b}[0m\n\u{1b}[2morthanc · deleting\u{1b}[0m\n";
    assert!(colored.err.starts_with(steps), "{}", colored.err);
    let error = "\n\u{1b}[31mError: 6 of 6 checks did not pass\u{1b}[0m\n\n";
    assert!(colored.err.ends_with(error), "{}", colored.err);
    assert_eq!(strip(&colored.err), plain.err);
}

/// A line that goes on below can't be cleared.
#[test]
fn keeps_the_progress_on_one_line() {
    for (width, line) in [(0, "orthanc · starting"), (12, "orthanc · s")] {
        let mut dir = Dir::new();
        dir.width = width;
        let ran = dir.all(&["--color", "never"], &[], [false, true]);
        let clear = format!("\r{}\r", " ".repeat(line.chars().count()));
        let start = format!("{line}{clear}");
        assert!(ran.err.starts_with(&start), "{width}: {ran:?}");
    }
}

#[test]
fn errors_at_the_end_are_harmless() {
    let dir = Dir::new();
    let ran = dir.run(&["report", "\u{1b}[2J.json"], &[], BOTH);
    let error = "\u{1b}[31mError: could not read the results in \\u{1b}[2J.json\u{1b}[0m\n";
    assert!(ran.err.starts_with(error), "{ran:?}");
    assert!(!ran.err.contains("\u{1b}[2J"), "{ran:?}");
}

/// Clap would decide for itself, before it knows what `--color` says.
#[test]
fn help_has_the_same_colors() {
    let dir = Dir::new();
    for (args, terminals, colored) in [
        (&["--help"][..], BOTH, [true, false]),
        (&["--help"], NONE, NONE),
        (&["--color", "never", "--help"], BOTH, NONE),
        (&["--color=always", "--help"], NONE, [true, false]),
        (&["--nonsense"], BOTH, [false, true]),
        (&["--nonsense", "--color=never"], BOTH, NONE),
        (&["--color", "always", "--nonsense"], NONE, [false, true]),
    ] {
        let ran = dir.run(args, &[], terminals);
        let about = format!("{args:?} {terminals:?}: {ran:#?}");
        assert_eq!(
            [&ran.out, &ran.err].map(|it| is_colored(it)),
            colored,
            "{about}"
        );
        let is_help = args.contains(&"--help");
        assert_eq!(ran.code, Some(if is_help { 0 } else { 2 }), "{about}");
        assert_eq!(
            [ran.out.is_empty(), ran.err.is_empty()],
            [!is_help, is_help]
        );
    }
}

/// A panic can quote what a PACS sent. Here it is only about the closed output.
#[test]
fn panics_go_through_us() {
    let dir = Dir::new();
    dir.all(&[], &[], NONE);
    let (_, writer) = pipe().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_damsel-e2e"))
        .args([Path::new("report"), &dir.results()])
        .args(["--color", "always"])
        .stdout(writer)
        .output()
        .unwrap();
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.starts_with("\u{1b}[31mpanicked at "), "{said}");
}
