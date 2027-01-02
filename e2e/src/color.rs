//! Colors the output. The rules are in docs/dev/terminal-output.md.

use std::{
    backtrace::{Backtrace, BacktraceStatus},
    env, io,
    panic::PanicHookInfo,
};

use anstream::{AutoStream, stream::RawStream};
use anstyle::{AnsiColor, Style};
use clap::ColorChoice;

use crate::report::harmless;

pub const PLAIN: Style = Style::new();
pub const GOOD: Style = AnsiColor::Green.on_default();
pub const BAD: Style = AnsiColor::Red.on_default();
/// For what nobody knows, as nothing checked it to the end.
pub const UNKNOWN: Style = AnsiColor::Yellow.on_default();
/// For what matters less than the rest.
pub const LESS: Style = Style::new().dimmed();

/// Makes the text harmless and then colors it, so that the only codes are our own. The
/// streams of [`Colors`] take them out again where they don't belong.
pub fn paint(style: Style, text: &str) -> String {
    // Errors can have several lines, and can end with an empty one.
    let lines = text.split('\n').map(|line| match line {
        "" => String::new(),
        line => format!("{style}{}{style:#}", harmless(line)),
    });
    Vec::from_iter(lines).join("\n")
}

/// Which of our streams get colors.
#[derive(Debug, Clone, Copy)]
pub struct Colors {
    stdout: anstream::ColorChoice,
    stderr: anstream::ColorChoice,
}

impl Colors {
    pub fn new(asked: ColorChoice) -> Self {
        Self {
            stdout: choose(asked, &io::stdout()),
            stderr: choose(asked, &io::stderr()),
        }
    }

    pub fn stdout(self) -> AutoStream<io::Stdout> {
        AutoStream::new(io::stdout(), self.stdout)
    }

    pub fn stderr(self) -> AutoStream<io::Stderr> {
        AutoStream::new(io::stderr(), self.stderr)
    }
}

fn choose<S: RawStream>(asked: ColorChoice, stream: &S) -> anstream::ColorChoice {
    match asked {
        ColorChoice::Always => anstream::ColorChoice::Always,
        ColorChoice::Never => anstream::ColorChoice::Never,
        // With `CI` or `CLICOLOR`, anstream colors even a dumb terminal.
        ColorChoice::Auto if is_dumb() && !is_forced() => anstream::ColorChoice::Never,
        ColorChoice::Auto => AutoStream::choice(stream),
    }
}

fn is_dumb() -> bool {
    env::var_os("TERM").is_some_and(|term| term == "dumb")
}

fn is_forced() -> bool {
    env::var_os("CLICOLOR_FORCE").is_some_and(|value| !value.is_empty())
}

/// What to say about a panic. A library can panic with a value from the PACS, and Rust
/// would print that as it is.
pub fn describe_panic(panic: &PanicHookInfo) -> String {
    let backtrace = Backtrace::capture();
    let text = match backtrace.status() {
        BacktraceStatus::Captured => format!("{panic}\n{backtrace}"),
        _ => panic.to_string(),
    };
    paint(BAD, &text)
}
