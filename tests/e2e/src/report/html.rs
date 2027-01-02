//! The report as a web page: a single file that loads nothing, so that it can be sent to
//! anyone.
//!
//! `html!` escapes every value. Only our own style sheet may go around that.

use clap::{CommandFactory, ValueEnum};
use maud::{DOCTYPE, Html, html};

use super::{
    Accepted, Kind, Report, Row, Run, Status, and,
    charts::{Block, Line, Mark, chart},
    count, date,
    groups::{Group, Value, Varying},
    harmless, list, rounded,
    speeds::{Conditions, Series, Speeds},
};
use crate::{
    Args, NOT_TESTED, crash, load,
    results::{Case, Check, Harness, Load, Machine, Settings},
    scan::image_bytes,
};

/// How many values to show of what varies in a group: at once, and after opening the rest.
/// Any others are only counted.
const VALUES: usize = 5;
const MORE_VALUES: usize = 100;
/// How many messages of a group to show.
const EXAMPLES: usize = 5;

pub fn page(report: &Report) -> String {
    let checks = report.rows.iter().flat_map(|row| &row.runs);
    let started = report.results.iter().map(|results| results.started);
    // One file can have checks that ran long after each other.
    let started = started.chain(checks.map(|run| run.check.started));
    let (first, last) = (started.clone().min().map(date), started.max().map(date));
    let dates = match (first, last) {
        (Some(first), Some(last)) if first != last => format!("{first} to {last}"),
        (Some(first), _) => first,
        _ => String::new(),
    };
    let page = html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                // Nothing may load or run, even if an escape were missing somewhere.
                meta http-equiv="Content-Security-Policy"
                    content="default-src 'none'; style-src 'unsafe-inline'";
                meta name="viewport" content="width=device-width, initial-scale=1";
                meta name="color-scheme" content="light dark";
                title { "PACS test report, " (dates) }
                style { (Html::from_already_escaped_const(include_str!("report.css"))) }
            }
            body {
                header {
                    h1 { "PACS test report" }
                    p class="dates" { (dates) }
                    p class={ "verdict " (class(report.worst())) } {
                        (icon(report.worst())) " " (report.verdict()) "."
                    }
                }
                main {
                    (overview(report))
                    nav aria-label="Sections" {
                        a href="#problems" { "Problems" }
                        a href="#speed" { "Speed" }
                        a href="#protocol" { "Protocol" }
                        a href="#accepted" { "Accepted differences" }
                        a href="#not-tested" { "Not tested" }
                        a href="#tested" { "What was tested" }
                    }
                    (problems(report))
                    (speed(report))
                    (protocol(report))
                    (accepted(report))
                    (not_tested(report))
                    (tested(report))
                }
            }
        }
    };
    // Lines may still end.
    let page = page.into_string();
    let lines = page.split('\n').map(harmless);
    Vec::from_iter(lines).join("\n")
}

fn class(status: Status) -> &'static str {
    match status {
        Status::Passed => "passed",
        Status::Failed => "failed",
        Status::CouldNotFinish | Status::CouldNotRun => "stopped",
        Status::NotRun => "not-run",
    }
}

/// So that the color isn't the only sign. The words next to it say the same.
fn icon(status: Status) -> Html {
    let icon = match status {
        Status::Passed => "✓",
        Status::Failed => "✗",
        Status::CouldNotFinish | Status::CouldNotRun => "!",
        Status::NotRun => "–",
    };
    html! { span class="icon" aria-hidden="true" { (icon) } }
}

fn label(status: Status) -> Html {
    html! {
        span class={ "status " (class(status)) } {
            (icon(status)) " " (status.to_string().to_lowercase())
        }
    }
}

fn run_id(row: usize, kind: Kind, run: usize) -> String {
    format!("run-{row}-{kind}-{run}")
}

/// A table that scrolls by itself if it is too wide, also with the keyboard.
fn table(name: &str, content: Html) -> Html {
    html! {
        div class="wide" role="region" aria-label=(name) tabindex="0" {
            table { (content) }
        }
    }
}

fn overview(report: &Report) -> Html {
    let kinds = Kind::value_variants();
    let about = |kind: &Kind| {
        let command = Args::command();
        let about = command
            .find_subcommand(kind.to_string())
            .and_then(|it| it.get_about());
        about.map(ToString::to_string).unwrap_or_default()
    };
    html! {
        section aria-label="Overview" {
            (table("PACSs and checks", html! {
                thead {
                    tr {
                        th scope="col" { "PACS" }
                        @for kind in kinds { th scope="col" { (kind) } }
                    }
                }
                tbody {
                    @for (number, row) in report.rows.iter().enumerate() {
                        tr {
                            th scope="row" { (row.name) }
                            @for &kind in kinds { td { (cell(row, number, kind)) } }
                        }
                    }
                }
            }))
            details {
                summary { "What each check does" }
                dl {
                    @for kind in kinds {
                        dt { (kind) }
                        dd { (about(kind)) "." }
                    }
                }
            }
        }
    }
}

fn cell(row: &Row, number: usize, kind: Kind) -> Html {
    html! {
        @if row.runs(kind).next().is_none() { (label(Status::NotRun)) }
        @for (index, run) in row.runs(kind).enumerate() {
            @if run.status == Status::Passed {
                (label(run.status))
            } @else {
                a href={ "#" (run_id(number, kind, index)) } { (label(run.status)) }
            }
        }
    }
}

fn problems(report: &Report) -> Html {
    let rows = || report.rows.iter().enumerate();
    let is_passed = |run: &Run| run.status == Status::Passed;
    html! {
        section id="problems" aria-labelledby="problems-title" {
            h2 id="problems-title" { "Problems" }
            @if rows().all(|(_, row)| row.runs.iter().all(is_passed)) {
                p { "None in the checks that were run." }
            }
            @for (number, row) in rows() {
                @for &kind in Kind::value_variants() {
                    @for (index, run) in row.runs(kind).enumerate() {
                        @if !is_passed(run) {
                            (failure(row, run, &run_id(number, kind, index)))
                        }
                    }
                }
            }
        }
    }
}

fn failure(row: &Row, run: &Run, id: &str) -> Html {
    let problems = run.check.problems.len();
    html! {
        article id=(id) class=(class(run.status)) {
            h3 { (row.name) " " (run.kind) " " (label(run.status)) }
            @if let Some(error) = run.error() { p class="message" { (error) } }
            p {
                (date(run.check.started)) ". "
                @if run.status == Status::CouldNotRun {
                    "So this says nothing about the PACS."
                } @else if problems == 0 {
                    "It had found no problems by then."
                } @else {
                    (count(problems, "problem")) ", of " (count(run.groups.len(), "kind"))
                    ". All of them are in the file with the results."
                }
            }
            @for group in &run.groups { (group_of(group)) }
        }
    }
}

fn group_of(group: &Group) -> Html {
    let problems = group.problems.len();
    let examples = group.examples(EXAMPLES);
    let shown = examples.len();
    html! {
        section class="group" {
            h4 { (group.title()) " " span class="times" { (count(problems, "time")) } }
            dl {
                @for Varying { what, values } in group.varying() {
                    dt { (what) }
                    dd { (values_of(&values)) }
                }
            }
            details open[problems == 1] {
                summary {
                    @if shown == problems { (count(shown, "message")) }
                    @else { (shown) " of the " (problems) " messages" }
                }
                ul class="messages" {
                    @for example in examples { li class="message" { (example.message) } }
                }
            }
        }
    }
}

fn values_of(values: &[Value]) -> Html {
    let (first, more) = values.split_at(values.len().min(VALUES));
    // One more line to open would take as much room as the value.
    let (first, more) = if more.len() == 1 {
        (values, &[][..])
    } else {
        (first, more)
    };
    // Right-to-left text would otherwise change the order of what is next to it.
    let list = |values: &[Value]| {
        html! {
            ul {
                @for Value { text, expected, times } in values {
                    li {
                        bdi { (text) }
                        @if let Some(expected) = expected { " instead of " bdi { (expected) } }
                        @if let Some(times) = times { " (" (times) ")" }
                    }
                }
            }
        }
    };
    html! {
        (list(first))
        @if !more.is_empty() {
            details {
                summary { (more.len()) " more" }
                (list(&more[..more.len().min(MORE_VALUES)]))
                @if more.len() > MORE_VALUES {
                    "And " (more.len() - MORE_VALUES) " others, in the file with the results."
                }
            }
        }
    }
}

fn speed(report: &Report) -> Html {
    let all = Speeds::of(report);
    html! {
        section id="speed" aria-labelledby="speed-title" {
            h2 id="speed-title" { "Speed under load" }
            @if all.is_empty() {
                p { "No load check measured anything." }
            } @else {
                p {
                    "No speed is wrong. A delay lasts from the start of an image to its \
                     confirmation. It leaves out how long a scanner waits for a connection, so a \
                     PACS that serves one scanner after the other has short delays, but confirms \
                     fewer images per second."
                }
            }
            @if all.len() > 1 {
                p class="note" {
                    "These speeds are in " (all.len()) " separate parts, because they don't \
                     compare: they come from different " (and(&different(&all))) "."
                }
            }
            @for speeds in &all { (speeds_of(speeds)) }
        }
    }
}

/// What keeps the speeds from being compared.
fn different(all: &[Speeds]) -> Vec<String> {
    let first = &all[0].conditions;
    let is_any = |is_different: fn(&Conditions, &Conditions) -> bool| {
        all.iter().any(|it| is_different(&it.conditions, first))
    };
    let reasons = [
        // Two that are unknown may be the same, but we can't tell.
        (is_any(|a, b| !a.is_same_machine(b)), "machines"),
        (
            is_any(|a, b| a.is_release_build != b.is_release_build),
            "builds of the harness",
        ),
        (is_any(|a, b| a.image_bytes != b.image_bytes), "image sizes"),
        (
            is_any(|a, b| a.images_per_scanner != b.images_per_scanner),
            "numbers of images",
        ),
    ];
    let reasons = reasons.into_iter().filter(|(is_reason, _)| *is_reason);
    reasons.map(|(_, reason)| reason.to_owned()).collect()
}

fn speeds_of(speeds: &Speeds) -> Html {
    let Conditions {
        machine,
        image_bytes,
        images_per_scanner,
        is_release_build,
        ..
    } = speeds.conditions;
    let scanners = speeds.scanners();
    let blocks = |mark: fn(&Load) -> Mark| {
        let block = |&number: &usize| Block {
            heading: count(number, "scanner"),
            lines: speeds
                .series
                .iter()
                .flat_map(|it| lines(it, number, mark))
                .collect(),
        };
        Vec::from_iter(scanners.iter().map(block))
    };
    let per_second = blocks(|load| match &load.speed {
        Some(speed) => Mark::Bar(speed.images_per_second),
        None => Mark::Nothing("confirmed nothing"),
    });
    let delays = blocks(|load| match &load.speed {
        Some(speed) => Mark::Range(speed.median_ms, speed.within_95_ms),
        None => Mark::Nothing("confirmed nothing"),
    });
    let loads = || {
        speeds
            .series
            .iter()
            .flat_map(|it| it.loads.iter().map(move |load| (it, *load)))
    };
    let is_sound = loads().all(|(_, load)| Series::is_sound(load));
    html! {
        article class="speeds" {
            h3 { (machine_name(machine)) }
            p {
                "Images of " (bytes(image_bytes as u64)) ", " (images_per_scanner)
                " from each scanner. " (build(is_release_build))
            }
            div class="charts" {
                figure {
                    figcaption { strong { "Images per second" } " More is better." }
                    (chart("Images per second, by number of scanners. The table below has the \
                            numbers.", &per_second))
                }
                figure {
                    figcaption {
                        strong { "Delay per image, in milliseconds" }
                        " Less is better. ● half of the images, ○ 95% of them took at most this."
                    }
                    (chart("Delay per image in milliseconds, by number of scanners. The table \
                            below has the numbers.", &delays))
                }
            }
            @if !is_sound {
                p class="note" {
                    "* The PACS didn't confirm all of these images, or didn't keep them, or we \
                     don't know. Skipping work can make it look fast."
                }
            }
            (table("Speeds", html! {
                thead {
                    tr {
                        th scope="col" { "Scanners" }
                        th scope="col" { "PACS" }
                        th scope="col" { "Images per second" }
                        th scope="col" { "Half within, ms" }
                        th scope="col" { "95% within, ms" }
                        th scope="col" { "Slowest, ms" }
                        th scope="col" { "Confirmed" }
                        th scope="col" { "Lost" }
                        th scope="col" { "Changed" }
                    }
                }
                tbody {
                    @for number in &scanners {
                        @for (series, load) in loads().filter(|(_, load)| load.scanners == *number) {
                            tr {
                                td { (number) }
                                th scope="row" { (marked(series, load)) }
                                (speed_cells(load))
                            }
                        }
                    }
                }
            }))
        }
    }
}

fn speed_cells(load: &Load) -> Html {
    let speed = load.speed.as_ref();
    let speeds = [
        speed.map(|speed| speed.images_per_second),
        speed.map(|speed| speed.median_ms),
        speed.map(|speed| speed.within_95_ms),
        speed.map(|speed| speed.worst_ms),
    ];
    html! {
        @for number in speeds { td { (number.map_or("–".to_owned(), rounded)) } }
        td {
            (load.confirmed) " of " (load.images)
            @if load.turned_away > 0 {
                ", " (count(load.turned_away, "scanner")) " told to try again later"
            }
        }
        @for number in [load.lost, load.changed] { td { (known(number)) } }
    }
}

/// The name, with an asterisk if the speed is doubtful.
fn marked(series: &Series, load: &Load) -> String {
    let mark = if Series::is_sound(load) { "" } else { "*" };
    format!("{}{mark}", series.name)
}

/// A line of a chart for each load with that many scanners, or one that says that there is
/// none.
fn lines(series: &Series, scanners: usize, mark: fn(&Load) -> Mark) -> Vec<Line> {
    let color = ["pacs-0", "pacs-1", "pacs-2"]
        .get(series.pacs)
        .copied()
        .unwrap_or("pacs-other");
    let loads = series.loads.iter().filter(|load| load.scanners == scanners);
    let line = |load: &&Load| {
        let about = format!("{}, {}", series.name, count(scanners, "scanner"));
        Line {
            label: marked(series, load),
            color,
            tooltip: format!("{about}: {load}"),
            mark: mark(load),
        }
    };
    let lines = Vec::from_iter(loads.map(line));
    match lines.is_empty() {
        false => lines,
        true => vec![Line {
            label: series.name.clone(),
            color,
            tooltip: String::new(),
            mark: Mark::Nothing(match series.status {
                Status::Passed => "not measured",
                _ => "stopped before this",
            }),
        }],
    }
}

/// How each PACS took the cases of the protocol check, next to each other.
fn protocol(report: &Report) -> Html {
    let runs = report.rows.iter().flat_map(|row| {
        let runs = row.runs(Kind::Protocol);
        runs.map(move |run| (&row.name, &run.check.numbers.cases))
    });
    let runs = Vec::from_iter(runs.filter(|(_, cases)| !cases.is_empty()));
    let mut all = Vec::<&Case>::new();
    for case in runs.iter().flat_map(|(_, cases)| *cases) {
        if !all.iter().any(|it| it.name == case.name) {
            all.push(case);
        }
    }
    let ended = |cases: &[Case], case: &Case| {
        let it = cases.iter().find(|it| it.name == case.name);
        it.map_or("–".to_owned(), |it| match it.ended == it.expected {
            true => "✓".to_owned(),
            false => it.ended.clone(),
        })
    };
    html! {
        section id="protocol" aria-labelledby="protocol-title" {
            h2 id="protocol-title" { "Protocol" }
            @if all.is_empty() {
                p { "No protocol check tried anything." }
            } @else {
                p {
                    "How each PACS took what we sent. ✓ is what Damsel's specification says. \
                     Anything else is a problem or an accepted difference, and is listed there."
                }
                (table("Cases of the protocol check", html! {
                    thead {
                        tr {
                            th scope="col" { "Case" }
                            th scope="col" { "Expected" }
                            @for (name, _) in &runs { th scope="col" { (name) } }
                            th scope="col" { "Requirements" }
                        }
                    }
                    tbody {
                        @for case in all {
                            tr {
                                th scope="row" { (case.name) }
                                td { (case.expected) }
                                @for (_, cases) in &runs { td { (ended(cases, case)) } }
                                td { (case.requirements.join(", ")) }
                            }
                        }
                    }
                }))
            }
        }
    }
}

fn accepted(report: &Report) -> Html {
    html! {
        section id="accepted" aria-labelledby="accepted-title" {
            h2 id="accepted-title" { "Accepted differences" }
            p { "What the PACSs do differently from what we expect, and why we accept it." }
            @for row in &report.rows {
                h3 { (row.name) }
                @let all = row.accepted();
                @if all.is_empty() { p { "None came up." } }
                dl class="accepted" {
                    @for Accepted { kind, why, where_ } in all {
                        dt { (kind.what()) }
                        dd {
                            p { (why) }
                            ul {
                                @for (what, times, kinds) in where_ {
                                    li {
                                        @if !what.is_empty() { (what) ": " }
                                        (count(times, "time")) " in " (list(&kinds))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn not_tested(report: &Report) -> Html {
    let gaps = report.gaps();
    let mut names = Vec::from_iter(gaps.iter().map(|gap| &gap.about));
    names.dedup();
    html! {
        section id="not-tested" aria-labelledby="not-tested-title" {
            h2 id="not-tested-title" { "What was not tested" }
            h3 { "Left out this time" }
            @if gaps.is_empty() { p { "Nothing." } }
            dl {
                @for name in names {
                    dt { (name) }
                    dd {
                        ul {
                            @for gap in gaps.iter().filter(|gap| gap.about == *name) {
                                li { (gap.what) }
                            }
                        }
                    }
                }
            }
            h3 { "Never tested by this harness" }
            ul {
                @for what in [NOT_TESTED, crash::NOT_TESTED, load::NOT_TESTED].concat() {
                    li { (what) }
                }
            }
        }
    }
}

fn tested(report: &Report) -> Html {
    let mut settings = Vec::new();
    for results in report.results {
        let setting = (&results.machine, &results.harness);
        if !settings.contains(&setting) {
            settings.push(setting);
        }
    }
    html! {
        section id="tested" aria-labelledby="tested-title" {
            h2 id="tested-title" { "What was tested" }
            @for row in &report.rows { (pacs(row)) }
            h3 { "Runs" }
            @for (machine, harness) in settings {
                p {
                    (machine_name(machine)) ". " (build(harness.is_release_build)) " Its version is "
                    (harness.version) "."
                }
                (runs(report, |run| is_in(run, (machine, harness))))
            }
        }
    }
}

fn is_in(run: &Run, (machine, harness): (&Machine, &Harness)) -> bool {
    (&run.results.machine, &run.results.harness) == (machine, harness)
}

fn runs(report: &Report, is_shown: impl Fn(&Run) -> bool) -> Html {
    let content = html! {
        thead {
            tr {
                @for name in [
                    "PACS", "Check", "Result", "Started", "Took", "Images confirmed",
                    "With a warning", "Searches and moves answered", "Lost", "Changed", "Settings",
                ] {
                    th scope="col" { (name) }
                }
            }
        }
        tbody {
            @for row in &report.rows {
                @for run in row.runs.iter().filter(|run| is_shown(run)) { (run_cells(row, run)) }
            }
        }
    };
    html! { div class="runs" { (table("Runs", content)) } }
}

fn pacs(row: &Row) -> Html {
    let setup = row.pacs.setup.as_ref();
    let (version, itself) = row.identity();
    html! {
        h3 { (row.name) }
        dl {
            dt { "Version we set up" }
            dd { (version) }
            dt { "What it calls itself" }
            dd { (itself) ". This can be the library that it is made with." }
            dt { "Address" }
            dd { (row.pacs.called_ae) " at " (row.pacs.addr) ", called by " (row.pacs.calling_ae) }
        }
        @if let Some(setup) = setup {
            @for (name, content) in &setup.files {
                details {
                    summary { "Settings in " (name) }
                    pre tabindex="0" { (content) }
                }
            }
        }
    }
}

fn run_cells(row: &Row, run: &Run) -> Html {
    let Check {
        started,
        seconds,
        numbers,
        settings,
        ..
    } = run.check;
    let statuses = numbers
        .with_warning
        .iter()
        .map(|warned| warned.status.clone());
    let mut statuses = Vec::from_iter(statuses);
    statuses.sort();
    statuses.dedup();
    html! {
        tr {
            th scope="row" { (row.name) }
            td { (run.kind) }
            td class="short" { (label(run.status)) }
            td class="short" { (date(*started)) }
            td class="short" { (rounded(*seconds)) " s" }
            td.short { (numbers.confirmed) " of " (numbers.images) }
            td {
                (numbers.with_warning.len())
                @if !statuses.is_empty() { " (" (statuses.join(", ")) ")" }
            }
            td.short { (numbers.queries_answered) " of " (numbers.queries) }
            @for number in [numbers.lost, numbers.changed] { td { (known(number)) } }
            td { (describe(settings)) }
        }
    }
}

fn describe(settings: &Settings) -> String {
    let images = |real_images| match real_images {
        true => "with real images",
        false => "without real images",
    };
    match settings {
        Settings::Store { real_images } | Settings::Find { real_images } => {
            images(*real_images).to_owned()
        }
        Settings::Move {
            real_images,
            listen,
        } => {
            format!("{}, sent to {listen}", images(*real_images))
        }
        Settings::Protocol { listen } => format!("sent to {listen}"),
        Settings::Crash {
            rounds,
            own_commands,
            listen,
        } => {
            let commands = match own_commands {
                true => "own commands",
                false => "the commands for tests/e2e/other-pacs",
            };
            format!("crashes: {rounds}, with {commands}, sent to {listen}")
        }
        Settings::Load {
            scanners,
            images_per_scanner,
            image_size,
            listen,
        } => {
            let scanners = Vec::from_iter(scanners.iter().map(u16::to_string));
            format!(
                "{images_per_scanner} images of {} from each of {} scanners, sent to {listen}",
                bytes(image_bytes(*image_size) as u64),
                and(&scanners)
            )
        }
    }
}

/// What a check doesn't look at is a dash.
fn known(number: Option<usize>) -> String {
    number.map_or("–".to_owned(), |number| number.to_string())
}

fn build(is_release_build: bool) -> &'static str {
    match is_release_build {
        true => "Release build of the harness.",
        false => "Debug build of the harness, which is slow, and makes the PACS look slow too.",
    }
}

fn machine_name(machine: &Machine) -> String {
    let Machine {
        cpu,
        cores,
        memory_bytes,
        os,
    } = machine;
    let parts = [
        cpu.clone().unwrap_or("Unknown processor".to_owned()),
        cores.map_or("unknown number of cores".to_owned(), |cores| {
            count(cores, "core")
        }),
        memory_bytes.map_or("unknown memory".to_owned(), bytes),
        os.clone().unwrap_or("unknown system".to_owned()),
    ];
    parts.join(", ")
}

fn bytes(bytes: u64) -> String {
    let units = [(1 << 30, "GiB"), (1 << 20, "MiB"), (1 << 10, "KiB")];
    let unit = units.into_iter().find(|(size, _)| bytes >= *size);
    let (size, unit) = unit.unwrap_or((1, "bytes"));
    match bytes % size {
        0 => format!("{} {unit}", bytes / size),
        _ => format!("{} {unit}", rounded(bytes as f64 / size as f64)),
    }
}
