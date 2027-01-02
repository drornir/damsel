//! The report on the command line.

use anstyle::Style;
use clap::ValueEnum;

use super::{
    Kind, Report, Row, Run, Status, count, date,
    groups::{Group, Value, Varying},
    one_line,
};
use crate::color::{BAD, PLAIN, paint};

/// How many values to show of what varies in a group.
const VALUES: usize = 4;

/// Text from a file only gets to `say` through `paint`, which makes it harmless.
pub fn print(report: &Report, all: bool, say: &dyn Fn(String)) {
    let say_in = |style, line: String| say(paint(style, &one_line(&line)));
    for line in table(report) {
        say(line);
    }
    for row in report.rows.iter().filter(|row| row.has_number()) {
        let (version, itself) = row.identity();
        let line = format!("{}: {version}. Calls itself {itself}.", row.name);
        say_in(PLAIN, line);
    }
    say(String::new());
    say_in(report.worst().style(), format!("{}.", report.verdict()));

    for row in &report.rows {
        for run in row.runs.iter().filter(|run| run.status != Status::Passed) {
            say(String::new());
            say(heading(row, run));
            if let Some(error) = run.error() {
                say_in(BAD, format!("  {error}"));
            }
            for group in &run.groups {
                print_group(group, all, &say_in);
            }
        }
    }

    let gaps = report.gaps();
    if !gaps.is_empty() {
        say(String::new());
        say("Not tested in these runs:".to_owned());
        let mut about = "";
        for gap in &gaps {
            if gap.about != about {
                about = &gap.about;
                say_in(PLAIN, format!("  {about}"));
            }
            say_in(PLAIN, format!("    {}", gap.what));
        }
    }
}

/// Has nothing but our own words, so it is harmless already.
fn table(report: &Report) -> Vec<String> {
    type Cell = Vec<(Style, String)>;
    let kinds = Kind::value_variants();
    let plain = |text: String| vec![(PLAIN, text)];
    let header = kinds.iter().map(|kind| plain(kind.to_string()));
    let mut lines = vec![Vec::from_iter([Cell::new()].into_iter().chain(header))];
    lines.extend(report.rows.iter().map(|row| {
        let cell = |&kind| {
            let mut cell = Cell::new();
            for status in row.statuses(kind) {
                if !cell.is_empty() {
                    cell.push((PLAIN, ", ".to_owned()));
                }
                cell.push((status.style(), status.to_string()));
            }
            cell
        };
        let cells = kinds.iter().map(cell);
        Vec::from_iter([plain(row.name.clone())].into_iter().chain(cells))
    }));
    // Of what shows. The color codes don't.
    let width = |cell: &Cell| -> usize { cell.iter().map(|(_, text)| text.chars().count()).sum() };
    let widths = (0..=kinds.len()).map(|column| {
        let cells = lines.iter().map(|line| width(&line[column]));
        cells.max().unwrap_or(0)
    });
    let widths = Vec::from_iter(widths);
    let pad = |line: &Vec<Cell>| {
        let cells = line.iter().zip(&widths).map(|(cell, &column)| {
            let shown = String::from_iter(cell.iter().map(|(style, text)| paint(*style, text)));
            shown + &" ".repeat(column - width(cell))
        });
        Vec::from_iter(cells).join("  ").trim_end().to_owned()
    };
    lines.iter().map(pad).collect()
}

/// Has nothing but our own words too.
fn heading(row: &Row, run: &Run) -> String {
    let Row { name, .. } = row;
    let Run { kind, status, .. } = run;
    // Otherwise it is clear which one it is.
    let when = match row.runs(*kind).count() {
        1 => String::new(),
        _ => format!(" at {}", date(run.check.started)),
    };
    let problems = match run.check.problems.len() {
        0 => String::new(),
        number => format!(
            ", {} of {}",
            count(number, "problem"),
            count(run.groups.len(), "kind")
        ),
    };
    let status = paint(status.style(), &status.to_string());
    format!("{name} {kind}{when}: {status}{problems}")
}

fn print_group(group: &Group, all: bool, say: &dyn Fn(Style, String)) {
    say(
        BAD,
        format!("  {}x {}", group.problems.len(), group.title()),
    );
    for Varying { what, values } in group.varying() {
        let more = match values.len().saturating_sub(VALUES) {
            0 => String::new(),
            more => format!(", and {more} more"),
        };
        let values = values.iter().take(VALUES).map(Value::to_string);
        let values = Vec::from_iter(values).join(", ");
        say(PLAIN, format!("     {what}: {values}{more}"));
    }
    let (word, examples) = match all {
        true => ("", group.problems.clone()),
        false => ("Such as ", group.examples(1)),
    };
    for example in examples {
        say(PLAIN, format!("     {word}{}", example.message));
    }
}
