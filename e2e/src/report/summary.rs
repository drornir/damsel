//! The report on the command line.

use clap::ValueEnum;

use super::{
    Kind, Report, Row, Run, Status, count, date,
    groups::{Group, Value, Varying},
};

/// How many values to show of what varies in a group.
const VALUES: usize = 4;

/// Every line goes through `say`, which makes it harmless.
pub fn print(report: &Report, all: bool, say: &dyn Fn(String)) {
    for line in table(report) {
        say(line);
    }
    for row in report.rows.iter().filter(|row| row.has_number()) {
        let (version, itself) = row.identity();
        say(format!("{}: {version}. Calls itself {itself}.", row.name));
    }
    say(String::new());
    say(format!("{}.", report.verdict()));

    for row in &report.rows {
        for run in row.runs.iter().filter(|run| run.status != Status::Passed) {
            say(String::new());
            say(heading(row, run));
            if let Some(error) = run.error() {
                say(format!("  {error}"));
            }
            for group in &run.groups {
                print_group(group, all, say);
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
                say(format!("  {about}"));
            }
            say(format!("    {}", gap.what));
        }
    }
}

fn table(report: &Report) -> Vec<String> {
    let kinds = Kind::value_variants();
    let header = kinds.iter().map(Kind::to_string);
    let mut lines = vec![Vec::from_iter([String::new()].into_iter().chain(header))];
    lines.extend(report.rows.iter().map(|row| {
        let cell = |&kind| {
            let statuses = row.statuses(kind);
            Vec::from_iter(statuses.iter().map(Status::to_string)).join(", ")
        };
        let cells = kinds.iter().map(cell);
        Vec::from_iter([row.name.clone()].into_iter().chain(cells))
    }));
    let widths = (0..=kinds.len()).map(|column| {
        let cells = lines.iter().map(|line| line[column].chars().count());
        cells.max().unwrap_or(0)
    });
    let widths = Vec::from_iter(widths);
    let pad = |line: &Vec<String>| {
        let cells = line.iter().zip(&widths);
        let cells = Vec::from_iter(cells.map(|(cell, &width)| format!("{cell:width$}")));
        cells.join("  ").trim_end().to_owned()
    };
    lines.iter().map(pad).collect()
}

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
    format!("{name} {kind}{when}: {status}{problems}")
}

fn print_group(group: &Group, all: bool, say: &dyn Fn(String)) {
    say(format!("  {}x {}", group.problems.len(), group.title()));
    for Varying { what, values } in group.varying() {
        let more = match values.len().saturating_sub(VALUES) {
            0 => String::new(),
            more => format!(", and {more} more"),
        };
        let values = values.iter().take(VALUES).map(Value::to_string);
        let values = Vec::from_iter(values).join(", ");
        say(format!("     {what}: {values}{more}"));
    }
    let (word, examples) = match all {
        true => ("", group.problems.clone()),
        false => ("Such as ", group.examples(1)),
    };
    for example in examples {
        say(format!("     {word}{}", example.message));
    }
}
