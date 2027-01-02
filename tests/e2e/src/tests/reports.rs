//! What the views make of saved results.

use std::cell::RefCell;

use super::{
    liar::Fault,
    saved::{Dir, results_of, run_liar},
    *,
};
use report::{
    charts::{Block, Line, Mark, chart},
    groups::groups,
    harmless,
};
use results::{
    Accepted, Implementation, Load, Machine, NotAccepted, Outcome, Results, Round, Speed, Stage,
};

/// A value that does harm wherever it isn't escaped.
const ODD: &str = "</title></style></svg>\"'><script>alert(1)</script>&lt;\u{1b}[2J\r\u{202e}\0";

/// What the command line and the page say about the files.
fn views(files: &[Results], options: &[&str]) -> (Vec<String>, String) {
    let dir = Dir::new();
    let mut args = vec!["damsel-e2e".to_owned(), "report".to_owned()];
    args.extend(options.iter().map(ToString::to_string));
    for (number, results) in files.iter().enumerate() {
        let path = dir.0.join(format!("{number}.json"));
        results.save(&path).unwrap();
        args.push(path.to_str().unwrap().to_owned());
    }
    let page = dir.0.join("new/report.html");
    args.extend(["--html".to_owned(), page.to_str().unwrap().to_owned()]);
    let lines = RefCell::new(Vec::new());
    let args = parse(args.into_iter().map(OsString::from)).unwrap();
    execute(args, &|line| lines.borrow_mut().push(plain(&line))).unwrap();
    (lines.into_inner(), fs::read_to_string(page).unwrap())
}

fn private(text: &str) -> private::Text {
    Private::new().text(text)
}

fn store() -> Settings {
    Settings::Store { real_images: true }
}

fn problems(differences: Vec<Difference>) -> Vec<results::Problem> {
    let differences = differences.iter();
    let problem = |difference| results::Problem::new(difference, None, &Private::new());
    differences.map(problem).collect()
}

fn check(settings: Settings, outcome: Outcome, problems: Vec<results::Problem>) -> results::Check {
    results::Check {
        outcome,
        problems,
        ..results::Check::unfinished(settings, &Private::new())
    }
}

fn passed(settings: Settings) -> results::Check {
    check(settings, Outcome::Passed, Vec::new())
}

/// A check of each kind that left nothing out.
fn all_passed() -> Vec<results::Check> {
    let listen = || private("127.0.0.1:0");
    let mut checks = Vec::from_iter(
        [
            store(),
            Settings::Find { real_images: true },
            Settings::Move {
                real_images: true,
                listen: listen(),
            },
            Settings::Crash {
                rounds: 20,
                own_commands: false,
                listen: listen(),
            },
            Settings::Load {
                scanners: vec![1, 10],
                images_per_scanner: 20,
                image_size: 512,
                listen: listen(),
            },
            Settings::Protocol { listen: listen() },
        ]
        .map(passed),
    );
    let round = |round| Round {
        round,
        image: 2,
        percent: 3,
        waited: true,
        last_percent: 4,
        confirmed: 5,
    };
    checks[3].numbers.rounds = (1..=20).map(round).collect();
    checks[4].numbers.loads = vec![load(1, 80.0), load(10, 250.0)];
    checks
}

fn load(scanners: usize, images_per_second: f64) -> Load {
    Load {
        scanners,
        images: scanners * 20,
        image_bytes: 1 << 19,
        confirmed: scanners * 20,
        turned_away: 0,
        lost: Some(0),
        changed: Some(0),
        speed: Some(Speed {
            seconds: 1.0,
            images_per_second,
            median_ms: 2000.0 / images_per_second,
            within_95_ms: 3000.0 / images_per_second,
            worst_ms: 9000.0 / images_per_second,
        }),
    }
}

fn finding(what: &str, problem: Problem) -> Difference {
    let doing = compare::Doing {
        action: compare::Action::Finding,
        what: what.to_owned(),
    };
    Difference { doing, problem }
}

fn name(level: Level) -> find::Name {
    find::Name {
        level,
        uid: Some(new_uid()),
        kind: None,
    }
}

fn value(tag: Tag, got: &str, expected: &str) -> Problem {
    Problem::Value {
        object: name(Level::Study),
        tag,
        got: Some(got.to_owned()),
        expected: expected.to_owned(),
    }
}

/// The lines of a run that once drowned another problem: a PACS that loses every Hebrew
/// character, and one wrong study ID in the middle.
fn many_and_one() -> Vec<results::Problem> {
    let tags = [
        tags::PATIENT_NAME,
        tags::STUDY_DESCRIPTION,
        tags::SERIES_DESCRIPTION,
    ];
    let garbled = |number: usize| {
        let search = match number % 2 {
            0 => format!("all studies of the patient of study {}", new_uid()),
            _ => format!("study {}", new_uid()),
        };
        let expected = format!("CT חזה {number}");
        let got = format!("CT ??? {number}");
        finding(&search, value(tags[number % 3], &got, &expected))
    };
    let mut all = Vec::from_iter((0..266).map(garbled));
    let other = value(tags::STUDY_ID, "3", "2");
    all.insert(140, finding(&format!("study {}", new_uid()), other));
    problems(all)
}

#[test]
fn groups_many_lines_of_one_fault() {
    let problems = many_and_one();
    let check = check(store(), Outcome::Failed, problems);
    let files = [results_of(vec![check])];
    let (lines, page) = views(&files, &[]);
    let text = lines.join("\n");
    for line in [
        "orthanc store: FAILED, 267 problems of 2 kinds",
        "  266x Lost the non-ASCII characters of text",
        "     Attribute: PatientName (89), StudyDescription (89), SeriesDescription (88)",
        "     In: 266 studies",
        "     When: finding all studies of the patient of study … (133), finding study … (133)",
        "  1x Returned a wrong StudyID for studies",
        "     When: finding study …",
        r#"     Value: "3" instead of "2""#,
    ] {
        assert!(lines.iter().any(|it| it == line), "{line}\n{text}");
    }
    assert_eq!(text.matches("Such as finding ").count(), 2, "{text}");
    assert!(lines.len() < 40, "{text}");
    assert!(text.contains(r#", and 173 more"#), "{text}");

    for part in [
        "267 problems, of 2 kinds",
        r#"Lost the non-ASCII characters of text <span class="times">266 times"#,
        r#"Returned a wrong StudyID for studies <span class="times">1 time<"#,
        "<bdi>PatientName</bdi> (89)",
        "<bdi>SeriesDescription</bdi> (88)",
        r#"<bdi>&quot;3&quot;</bdi> instead of <bdi>&quot;2&quot;</bdi>"#,
        "5 of the 266 messages",
        "<summary>172 more</summary>",
        "And 72 others, in the file with the results.",
    ] {
        assert!(page.contains(part), "{part}\n{page}");
    }

    // Each of them is still there.
    let (lines, _) = views(&files, &["--all"]);
    for problem in &files[0].pacs[0].checks[0].problems {
        let message = format!("     {}", problem.message);
        assert!(lines.contains(&message), "{message}");
    }
}

/// The same, as a PACS does it.
#[test]
fn groups_what_a_pacs_gets_wrong() {
    let run = run_liar(
        Fault::Answers(|query, answers| {
            for answer in answers.iter_mut() {
                for tag in [
                    tags::PATIENT_NAME,
                    tags::STUDY_DESCRIPTION,
                    tags::SERIES_DESCRIPTION,
                ] {
                    if let Some(value) = text(answer, tag) {
                        let value = value.replace(|char: char| !char.is_ascii(), "");
                        answer.put(element(tag, &value));
                    }
                }
            }
            if text(query, tags::STUDY_ID).as_deref() == Some("2") {
                answers[0].put(element(tags::ACCESSION_NUMBER, "7"));
                answers.pop();
            }
        }),
        &["find"],
    );
    let problems = &run.results.pacs[0].checks[0].problems;
    assert!(problems.len() > 200, "{}", problems.len());
    let groups = groups(problems);
    let titles = groups.iter().map(|it| (it.title(), it.problems.len()));
    assert_eq!(
        Vec::from_iter(titles),
        [
            (
                "Lost the non-ASCII characters of text".to_owned(),
                problems.len() - 2
            ),
            ("Returned a wrong AccessionNumber for studies".to_owned(), 1),
            (
                "Left out studies when finding studies with StudyID 2".to_owned(),
                1
            ),
        ]
    );
    // Of all those times, in the 4 patients of the known set that have such names.
    let varying = groups[0].varying();
    let objects = varying.iter().find(|it| it.what == "In").unwrap();
    let objects = objects.values.iter().map(ToString::to_string);
    assert_eq!(
        Vec::from_iter(objects),
        ["4 patients", "12 studies", "28 series"]
    );
}

#[test]
fn keeps_different_problems_apart() {
    let refused = |status, is_again| Problem::Refused {
        image: name(Level::Image),
        status,
        is_again,
    };
    let missing = |level| Problem::Missing {
        object: name(level),
    };
    let attribute = |tag, wrong| Problem::Attribute {
        object: name(Level::Image),
        tag,
        wrong,
    };
    let bytes = |from, length| compare::Wrong::Bytes {
        from,
        expected_length: 9,
        length,
    };
    let failed = |reason: &str| Problem::Failed {
        error: Error::Protocol {
            called_ae: "FAKE".to_owned(),
            doing: format!("finding study {}", new_uid()),
            problem: if reason.is_empty() { "one" } else { "other" },
        },
    };
    let counts = |is_final, completed| Problem::Counts {
        counts: compare::Counts {
            remaining: 0,
            completed,
            failed: 0,
            warning: 0,
        },
        is_final,
        arrived: 5,
    };
    let nothing = |message| Problem::NothingConfirmed { message };
    let find = |problem| finding(&format!("study {}", new_uid()), problem);
    let moving = |problem| {
        let mut difference = find(problem);
        difference.doing.action = compare::Action::Moving;
        difference
    };
    let id = tags::STUDY_ID;
    let time = tags::STUDY_TIME;
    let person = tags::PATIENT_NAME;
    // Two problems, and whether they are the same one.
    let cases = [
        (
            find(refused(0xA700, false)),
            find(refused(0xA700, false)),
            true,
        ),
        (
            find(refused(0xA700, false)),
            find(refused(0xA900, false)),
            false,
        ),
        (
            find(refused(0xA700, false)),
            find(refused(0xA700, true)),
            false,
        ),
        (
            find(missing(Level::Study)),
            find(missing(Level::Study)),
            true,
        ),
        (
            find(missing(Level::Study)),
            find(missing(Level::Image)),
            false,
        ),
        (
            find(missing(Level::Study)),
            moving(missing(Level::Study)),
            false,
        ),
        (
            find(missing(Level::Study)),
            finding("studies with StudyID 2", missing(Level::Study)),
            false,
        ),
        (
            finding("studies with StudyDate 20211201-", missing(Level::Study)),
            finding("studies with StudyDate -20211129", missing(Level::Study)),
            false,
        ),
        (
            find(missing(Level::Study)),
            find(Problem::Extra {
                object: name(Level::Study),
            }),
            false,
        ),
        (
            find(value(id, "1", "2")),
            find(value(id, "a\" b", "3")),
            true,
        ),
        // Whatever it was asked for, and however many answers it gave.
        (
            find(Problem::HiddenUnsupportedKey { answers: 1, of: 2 }),
            finding(
                "all studies",
                Problem::HiddenUnsupportedKey { answers: 3, of: 3 },
            ),
            true,
        ),
        // Wherever it is found.
        (
            find(value(id, "1", "2")),
            finding("all studies", value(id, "1", "2")),
            true,
        ),
        (
            find(value(id, "1", "2")),
            find(value(time, "1", "2")),
            false,
        ),
        (find(value(id, "1", "2")), find(value(id, "", "2")), false),
        (find(value(id, "1", "אב")), find(value(id, "?", "אב")), true),
        (
            find(value(id, "?", "אב")),
            find(value(time, "?", "架空")),
            true,
        ),
        (
            find(value(id, "?", "אב")),
            find(value(id, "בא", "אב")),
            false,
        ),
        // Those without values in the results.
        (
            find(value(person, "?", "אב")),
            find(value(id, "?", "אב")),
            true,
        ),
        (
            find(value(person, "", "אב")),
            find(value(person, "?", "אב")),
            false,
        ),
        (
            find(value(person, "x", "ab")),
            find(value(person, "ax", "ab")),
            false,
        ),
        (
            find(value(person, "xb", "ab")),
            find(value(person, "ax", "ab")),
            true,
        ),
        (
            find(attribute(id, compare::Wrong::Missing)),
            find(attribute(id, compare::Wrong::Added)),
            false,
        ),
        (
            find(attribute(tags::PIXEL_DATA, bytes(1, 9))),
            find(attribute(tags::PIXEL_DATA, bytes(5, 9))),
            true,
        ),
        (
            find(attribute(tags::PIXEL_DATA, bytes(1, 9))),
            find(attribute(tags::PIXEL_DATA, bytes(1, 8))),
            false,
        ),
        (
            moving(Problem::Status { status: 0xA700 }),
            moving(Problem::Status { status: 0xC000 }),
            false,
        ),
        (find(failed("")), find(failed("")), true),
        (find(failed("")), find(failed("other")), false),
        (moving(counts(true, 1)), moving(counts(true, 2)), true),
        (moving(counts(true, 1)), moving(counts(false, 1)), false),
        (find(nothing("one")), find(nothing("other")), false),
    ];
    for (one, other, are_same) in cases {
        let problems = problems(vec![one, other]);
        let number = groups(&problems).len();
        assert_eq!(number == 1, are_same, "{problems:#?}");
    }
}

#[test]
fn keeps_parts_of_a_check_apart() {
    let message = "confirmed nothing";
    let at = |stage| {
        let difference = Difference::storing_all(Problem::NothingConfirmed { message });
        results::Problem::new(&difference, Some(stage), &Private::new())
    };
    let problems = [
        Stage::Rehearsal,
        Stage::Round(2),
        Stage::Round(7),
        Stage::Round(7),
        Stage::Recheck,
    ]
    .map(at);
    let groups = groups(&problems);
    let parts = groups.iter().map(|group| {
        let values = group.varying().remove(0).values;
        let values = values.iter().map(ToString::to_string);
        Vec::from_iter(values).join(", ")
    });
    assert_eq!(
        Vec::from_iter(parts),
        [
            "a few images at the start",
            "crash 7 (2), crash 2 (1)",
            "everything again at the end"
        ]
    );
    let counts = groups.iter().map(|group| group.problems.len());
    assert_eq!(Vec::from_iter(counts), [1, 3, 1]);
}

/// Which real images are wrong can be the whole story.
#[test]
fn says_which_real_images() {
    let missing = |kind| {
        let object = find::Name {
            kind,
            ..name(Level::Image)
        };
        finding(&object.to_string(), Problem::Missing { object })
    };
    let kinds = [Some("ct"), None, Some("sr-dose"), Some("ct")];
    let problems = problems(kinds.map(missing).into());
    let groups = groups(&problems);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].title(), "Left out images when finding image …");
    let varying = groups[0].varying();
    let values = |number: usize| {
        let values = varying[number].values.iter();
        Vec::from_iter(values.map(ToString::to_string))
    };
    assert_eq!(values(0), ["4 images"]);
    assert_eq!(
        values(1),
        [
            "real image ct (2)",
            "fake images (1)",
            "real image sr-dose (1)"
        ]
    );
}

/// The cells of the table in the page, without markup.
fn cells(page: &str) -> Vec<String> {
    let table = page.split("<tbody>").nth(1).unwrap();
    let table = table.split("</tbody>").next().unwrap();
    let cells = table.split("<td>").skip(1);
    cells
        .map(|cell| {
            let parts = cell.split('<').map(|part| match part.split_once('>') {
                Some((_, text)) => text,
                None => part,
            });
            parts.collect::<String>()
        })
        .collect()
}

#[test]
fn says_how_each_check_ended() {
    let error = || vec![private("could not connect"), private("refused")];
    let mut checks = all_passed();
    checks.remove(0);
    checks[0].outcome = Outcome::Failed;
    checks[0].problems = problems(vec![finding("it", value(tags::STUDY_ID, "1", "2"))]);
    checks[1].outcome = Outcome::CouldNotFinish { error: error() };
    checks[2].outcome = Outcome::CouldNotRun { error: error() };
    let (lines, page) = views(&[results_of(checks)], &[]);
    let text = lines.join("\n");
    assert_eq!(
        lines[..4],
        [
            "         store    find    move              crash          load    protocol",
            "orthanc  not run  FAILED  could not finish  could not run  passed  passed",
            "",
            "Of 6 checks, 1 failed, 1 could not finish, 1 could not run, 1 was not run and 2 passed.",
        ]
    );
    for line in [
        "orthanc find: FAILED, 1 problem of 1 kind",
        "orthanc move: could not finish",
        "orthanc crash: could not run",
        "  could not connect: refused",
        "    store: Not run.",
        "    move: Stopped halfway, so the rest is unknown.",
        "    crash: Could not run, so it says nothing.",
    ] {
        assert!(lines.iter().any(|it| it == line), "{line}\n{text}");
    }
    assert_eq!(
        cells(&page),
        [
            "– not run",
            "✗ failed",
            "! could not finish",
            "! could not run",
            "✓ passed",
            "✓ passed"
        ]
    );
    for (status, class) in [
        ("not run", "not-run"),
        ("failed", "failed"),
        ("could not finish", "stopped"),
        ("could not run", "stopped"),
        ("passed", "passed"),
    ] {
        let statuses = page.split(r#"<span class="status "#).skip(1);
        let of_it = statuses.filter(|it| it.contains(&format!("</span> {status}</span>")));
        let of_it = Vec::from_iter(of_it);
        assert!(!of_it.is_empty(), "{status}");
        assert!(of_it.iter().all(|it| it.starts_with(class)), "{of_it:?}");
    }
    assert!(page.contains(r#"<p class="verdict failed"><span class="icon" aria-hidden="true">✗<"#));

    // Every link has a target.
    for link in page.split(r##"href="#"##).skip(1) {
        let id = link.split('"').next().unwrap();
        assert!(page.contains(&format!(r#"id="{id}""#)), "{id}");
    }
}

#[test]
fn passes_only_if_everything_did() {
    let verdict = |checks| views(&[results_of(checks)], &[]).0[3].clone();
    assert_eq!(verdict(all_passed()), "All 6 checks passed.");
    let (_, page) = views(&[results_of(all_passed())], &[]);
    assert!(page.contains(r#"<p class="verdict passed"><span class="icon" aria-hidden="true">✓<"#));
    assert!(page.contains("None in the checks that were run."));

    let mut checks = all_passed();
    checks.remove(4);
    assert_eq!(verdict(checks), "Of 6 checks, 1 was not run and 5 passed.");

    // Whatever the file says about itself.
    let mut checks = all_passed();
    checks[0].problems = problems(vec![finding("it", value(tags::STUDY_ID, "1", "2"))]);
    assert_eq!(verdict(checks), "Of 6 checks, 1 failed and 5 passed.");

    let mut nothing = results_of(Vec::new());
    nothing.pacs.clear();
    let (lines, page) = views(&[nothing], &[]);
    assert!(lines.contains(&"There are no results.".to_owned()));
    assert!(page.contains(r#"<p class="verdict not-run">"#));
}

/// Red for what is wrong, green for what is good, and yellow for what nobody knows.
#[test]
fn colors_how_each_check_ended() {
    let mut checks = all_passed();
    checks[1].outcome = Outcome::Failed;
    checks[1].problems = problems(vec![finding("it", value(tags::STUDY_ID, "1", "2"))]);
    checks.remove(4);
    let lines = RefCell::new(Vec::new());
    let say = |line| lines.borrow_mut().push(line);
    report::sum_up(&results_of(checks), &say);
    let lines = lines.into_inner();
    let [red, green, yellow] =
        [31, 32, 33].map(|color| move |text: &str| format!("\u{1b}[{color}m{text}\u{1b}[0m"));
    let (failed, passed) = (red("FAILED"), green("passed"));
    let not_run = yellow("not run");
    let expected = [
        "         store   find    move    crash   load     protocol".to_owned(),
        format!("orthanc  {passed}  {failed}  {passed}  {passed}  {not_run}  {passed}"),
        String::new(),
        red("Of 6 checks, 1 failed, 1 was not run and 4 passed."),
        String::new(),
        format!("orthanc find: {failed}, 1 problem of 1 kind"),
    ];
    assert_eq!(lines[..6], expected);
    assert!(lines[6].starts_with("\u{1b}[31m  1x "), "{}", lines[6]);
    let others = lines[7..].iter();
    assert!(others.clone().count() > 3 && others.clone().all(|line| *line == plain(line)));
}

/// Puts the same text wherever a file may have any.
fn fill(results: &Results, text: &str) -> Results {
    fn strings<'a>(value: &'a mut serde_json::Value, all: &mut Vec<&'a mut String>) {
        match value {
            serde_json::Value::String(string) => all.push(string),
            serde_json::Value::Array(values) => {
                values.iter_mut().for_each(|value| strings(value, all));
            }
            serde_json::Value::Object(values) => {
                values.values_mut().for_each(|value| strings(value, all));
            }
            _ => {}
        }
    }
    let mut json = serde_json::to_value(results).unwrap();
    let count = {
        let mut all = Vec::new();
        strings(&mut json, &mut all);
        all.len()
    };
    let mut filled = 0;
    for number in 0..count {
        let before = json.clone();
        let mut all = Vec::new();
        strings(&mut json, &mut all);
        *all[number] = text.to_owned();
        // The others are times, and names that we know.
        match serde_json::from_value::<Results>(json.clone()) {
            Ok(_) => filled += 1,
            Err(_) => json = before,
        }
    }
    assert!(filled > 30, "{filled}");
    serde_json::from_value(json).unwrap()
}

/// Results with something in every field.
fn full() -> Results {
    let mut checks = all_passed();
    let refused = Problem::Refused {
        image: find::Name {
            kind: Some("ct"),
            ..name(Level::Image)
        },
        status: 0xA700,
        is_again: false,
    };
    let failed = Problem::Failed {
        error: Error::NoCacheDir,
    };
    checks[1].outcome = Outcome::Failed;
    checks[1].problems = problems(vec![
        finding("one", value(tags::STUDY_ID, "1", "2")),
        finding("two", failed),
        finding("three", refused),
    ]);
    checks[2].outcome = Outcome::CouldNotFinish {
        error: vec![private("one"), private("two")],
    };
    checks[2].numbers.not_accepted = vec![NotAccepted {
        what: private("something"),
        images: 3,
    }];
    checks[2].numbers.with_warning = vec![results::Warned {
        image: results::Object::new(&name(Level::Image), &Private::new()),
        status: "0xB000".to_owned(),
    }];
    let added = pacs::Accepted {
        kind: AcceptedKind::AddedAttribute,
        level: Some(Level::Image),
        tag: Some(tags::ISSUER_OF_PATIENT_ID),
        what: None,
    };
    checks[2].accepted = vec![Accepted::new(&added, 7)];
    let mut results = results_of(checks);
    results.pacs[0].setup = Some(Setup::of(PacsName::Dcmqrscp));
    results.pacs[0].implementation = Some(Implementation {
        class_uid: Some(private("1.2.3")),
        version_name: Some(private("FAKE_1")),
    });
    results
}

/// Everything between `<` and `>`.
fn markup(page: &str) -> Vec<&str> {
    let tags = page.split('<').skip(1);
    tags.map(|tag| tag.split_once('>').expect("an end").0)
        .collect()
}

#[test]
fn escapes_everything_in_the_page() {
    let (_, plain) = views(&[fill(&full(), "x")], &[]);
    let (_, page) = views(&[fill(&full(), ODD)], &[]);
    // The same elements and attributes, whatever the values are.
    assert_eq!(markup(&page), markup(&plain));
    let escaped = "&lt;script&gt;alert(1)&lt;/script&gt;&amp;lt;";
    assert!(page.matches(escaped).count() > 30);
    let is_harmless = |char: char| char == '\n' || !char.is_control() && char != '\u{202e}';
    assert!(page.chars().all(is_harmless));
    assert!(page.contains(r"\u{1b}[2J\u{d}\u{202e}\u{0}"));
}

/// Nothing from a file gets into a chart today, except for numbers.
#[test]
fn escapes_everything_in_a_chart() {
    let draw = |text: &str| {
        let lines = [
            Mark::Bar(1.0),
            Mark::Range(1.0, 2.0),
            Mark::Nothing("nothing"),
        ]
        .map(|mark| Line {
            label: text.to_owned(),
            color: "pacs-0",
            tooltip: text.to_owned(),
            mark,
        });
        let heading = text.to_owned();
        let lines = lines.into();
        chart("name", &[Block { heading, lines }]).into_string()
    };
    let odd = draw(ODD);
    // The label makes no difference to the marks if it is as long.
    let plain = draw(&"x".repeat(ODD.chars().count()));
    assert_eq!(markup(&odd), markup(&plain));
    assert!(
        chart(ODD, &[])
            .into_string()
            .contains("&quot;'&gt;&lt;script&gt;")
    );
}

#[test]
fn no_control_characters_on_the_terminal() {
    let (lines, _) = views(&[fill(&full(), ODD)], &["--all"]);
    for line in &lines {
        let is_harmless = |char: char| !char.is_control() && char != '\u{202e}';
        assert!(line.chars().all(is_harmless), "{line:?}");
    }
    let shown = lines.iter().filter(|line| line.contains(r"\u{1b}[2J"));
    assert!(shown.count() > 5, "{lines:#?}");

    for (text, shown) in [
        ("a\tb\u{7f}\u{9b}", r"a\u{9}b\u{7f}\u{9b}"),
        (
            "\u{200b}\u{2066}\u{feff}\u{2028}",
            r"\u{200b}\u{2066}\u{feff}\u{2028}",
        ),
        ("בדוי 架空 é \"x\" \\", "בדוי 架空 é \"x\" \\"),
    ] {
        assert_eq!(harmless(text), shown);
    }
}

/// The page must open anywhere, and not tell anyone.
#[test]
fn loads_nothing() {
    let (_, page) = views(&[full()], &[]);
    for part in [
        "http",
        "src=",
        "url(",
        "@import",
        "<script",
        "<link",
        "<img",
        "javascript",
    ] {
        let page = page.replace("http-equiv", "");
        // In the settings of dcmqrscp.
        let page = page
            .split("<pre")
            .map(|part| part.split("</pre>").last().unwrap());
        assert!(!page.collect::<String>().contains(part), "{part}");
    }
    assert!(page.contains("default-src 'none'; style-src 'unsafe-inline'"));
}

/// The charts of a page, each with its caption.
fn charts(page: &str) -> Vec<&str> {
    let figures = page.split("<figure>").skip(1);
    figures
        .map(|it| it.split("</figure>").next().unwrap())
        .collect()
}

fn attribute(tag: &str, name: &str) -> f64 {
    let value = tag.split(&format!("{name}=\"")).nth(1).unwrap();
    value.split('"').next().unwrap().parse().unwrap()
}

/// The value that the axis has at a position.
fn on_the_axis(chart: &str, position: f64) -> f64 {
    let grid = chart.split(r#"<g class="grid">"#).nth(1).unwrap();
    let grid = grid.split("</g>").next().unwrap();
    let ticks = grid.split("<text").skip(1).map(|tick| {
        let (_, label) = tick.split_once('>').unwrap();
        let label = label.split('<').next().unwrap();
        (attribute(tick, "x"), label.parse::<f64>().unwrap())
    });
    let ticks = Vec::from_iter(ticks);
    let [(start, zero), .., (end, last)] = ticks[..] else {
        panic!("{ticks:?}")
    };
    assert_eq!(zero, 0.0);
    // And the ones in between are where they belong.
    for (at, value) in ticks {
        assert!((value / last - (at - start) / (end - start)).abs() < 0.01);
    }
    (position - start) / (end - start) * last
}

fn is_close(got: f64, expected: f64) -> bool {
    // A tenth of a pixel, and the whole axis has more than 200.
    (got - expected).abs() <= expected.max(1.0) * 0.02
}

#[test]
fn charts_show_the_right_numbers() {
    let mut checks = all_passed();
    let speeds = [
        (1, [69.1, 9.11, 36.69, 50.2]),
        (10, [193.9, 41.16, 111.2, 205.7]),
    ];
    checks[4].numbers.loads = Vec::from_iter(speeds.map(|(scanners, speed)| {
        let [images_per_second, median_ms, within_95_ms, worst_ms] = speed;
        let speed = Some(Speed {
            seconds: 2.5,
            images_per_second,
            median_ms,
            within_95_ms,
            worst_ms,
        });
        Load {
            speed,
            ..load(scanners, 1.0)
        }
    }));
    let (_, page) = views(&[results_of(checks)], &[]);
    let [per_second, delays] = charts(&page)[..] else {
        panic!("{page}")
    };
    assert!(per_second.contains("<strong>Images per second</strong> More is better."));
    assert!(delays.contains("<strong>Delay per image, in milliseconds</strong> Less is better."));
    let values = |chart: &str| {
        let values = chart.split(r#"<text class="value""#).skip(1);
        let values = values.map(|it| it.split(['>', '<']).nth(1).unwrap().to_owned());
        Vec::from_iter(values)
    };
    assert_eq!(values(per_second), ["69", "194"]);
    assert_eq!(values(delays), ["37", "111"]);
    let headings = per_second.split(r#"<text class="heading""#).skip(1);
    let headings = headings.map(|it| it.split(['>', '<']).nth(1).unwrap());
    assert_eq!(Vec::from_iter(headings), ["1 scanner", "10 scanners"]);

    let bars = per_second.split(r#"<path class="mark" d=""#).skip(1);
    // The bar ends at the last point of its curve.
    let end = |bar: &str| -> f64 {
        let curve = bar.split('Q').nth(1).unwrap();
        curve.split(' ').next().unwrap().parse().unwrap()
    };
    let bars = Vec::from_iter(bars.map(|bar| on_the_axis(per_second, end(bar))));
    assert!(
        is_close(bars[0], 69.1) && is_close(bars[1], 193.9),
        "{bars:?}"
    );
    for (class, expected) in [("mark", [9.11, 41.16]), ("ring", [36.69, 111.2])] {
        let circle = format!(r#"<circle class="{class}""#);
        let dots = delays.split(&circle).skip(1);
        let dots = Vec::from_iter(dots.map(|dot| on_the_axis(delays, attribute(dot, "cx"))));
        let is_right = dots
            .iter()
            .zip(expected)
            .all(|(&dot, it)| is_close(dot, it));
        assert!(dots.len() == 2 && is_right, "{class} {dots:?}");
    }

    // The same in the table.
    let table = page
        .split(r#"role="region" aria-label="Speeds""#)
        .nth(1)
        .unwrap();
    let table = table.split("</table>").next().unwrap();
    let units = [
        "Images per second",
        "Half within, ms",
        "95% within, ms",
        "Slowest, ms",
    ];
    let units = units.map(|unit| table.find(unit).unwrap());
    assert!(units.is_sorted(), "{table}");
    let row = "<td>10</td><th scope=\"row\">orthanc</th><td>194</td><td>41</td><td>111</td>\
               <td>206</td><td>200 of 200</td><td>0</td><td>0</td>";
    assert!(table.contains(row), "{table}");
}

/// A bar goes up to its value on an axis of any size, and no label of the axis is rounded
/// to another number.
#[test]
fn axes_of_any_size() {
    for value in [0.03, 0.9, 1.0, 3.3, 4.0, 99.0, 100.0, 101.0, 2600.0, 1e6] {
        let line = Line {
            label: "x".to_owned(),
            color: "pacs-0",
            tooltip: String::new(),
            mark: Mark::Range(value / 2.0, value),
        };
        let block = Block {
            heading: String::new(),
            lines: vec![line],
        };
        let chart = chart("", &[block]).into_string();
        let ring = chart.split(r#"<circle class="ring""#).nth(1).unwrap();
        let got = on_the_axis(&chart, attribute(ring, "cx"));
        assert!((got / value - 1.0).abs() < 0.02, "{value}: {got}\n{chart}");
    }
}

#[test]
fn compares_speeds_only_under_the_same_conditions() {
    type Change<'a> = &'a dyn Fn(&mut Results);
    let of = |name, change: Change| {
        let mut results = results_of(vec![all_passed().remove(4)]);
        results.pacs[0].name = name;
        results.machine = Machine {
            cpu: Some("Fast 1".to_owned()),
            cores: Some(8),
            memory_bytes: Some(32 << 30),
            os: Some("System 1".to_owned()),
        };
        change(&mut results);
        results
    };
    let orthanc = || of(PacsName::Orthanc, &|_| {});
    let draw = |change: Change| views(&[orthanc(), of(PacsName::Dcmqrscp, change)], &[]).1;
    let together = draw(&|_| {});
    let drawn = charts(&together);
    assert_eq!(drawn.len(), 2);
    for chart in drawn {
        assert!(chart.contains(">orthanc<") && chart.contains(">dcmqrscp<"));
    }
    assert!(!together.contains("separate parts"));
    assert!(together.contains("<h3>Fast 1, 8 cores, 32 GiB, System 1</h3>"));

    let cases: [(&str, Change); 7] = [
        ("machines", &|it| it.machine.cpu = Some("Slow 2".to_owned())),
        ("machines", &|it| it.machine.cores = Some(4)),
        ("machines", &|it| {
            it.machine.os = Some("System 2".to_owned())
        }),
        ("machines", &|it| it.machine.cpu = None),
        ("builds of the harness", &|it| {
            it.harness.is_release_build = !it.harness.is_release_build;
        }),
        ("image sizes", &|it| {
            for load in &mut it.pacs[0].checks[0].numbers.loads {
                load.image_bytes *= 2;
            }
        }),
        ("numbers of images", &|it| {
            let Settings::Load {
                images_per_scanner, ..
            } = &mut it.pacs[0].checks[0].settings
            else {
                panic!()
            };
            *images_per_scanner = 7;
        }),
    ];
    for (reason, change) in cases {
        let page = draw(change);
        let charts = charts(&page);
        assert_eq!(charts.len(), 4, "{reason}");
        for chart in charts {
            let names = [">orthanc<", ">dcmqrscp<"];
            let drawn = names.iter().filter(|name| chart.contains(**name)).count();
            assert_eq!(drawn, 1, "{reason}");
        }
        let note = format!(
            "in 2 separate parts, because they don't compare: they come from different {reason}."
        );
        assert!(page.contains(&note), "{note}\n{page}");
    }

    // Two machines that we know nothing about are not known to be the same.
    let unknown = |it: &mut Results| it.machine.cpu = None;
    let files = [
        of(PacsName::Orthanc, &unknown),
        of(PacsName::Dcmqrscp, &unknown),
    ];
    assert_eq!(charts(&views(&files, &[]).1).len(), 4);
}

/// A PACS that skips work is fast.
#[test]
fn marks_doubtful_speeds() {
    let page = |change: fn(&mut Load)| {
        let mut checks = all_passed();
        change(&mut checks[4].numbers.loads[1]);
        views(&[results_of(checks)], &[]).1
    };
    assert!(!page(|_| {}).contains("orthanc*"));
    let doubtful: [fn(&mut Load); 4] = [
        |load| load.confirmed -= 1,
        |load| load.lost = Some(1),
        |load| load.changed = Some(1),
        |load| load.lost = None,
    ];
    for change in doubtful {
        let page = page(change);
        // In both charts and in the table, and only for 10 scanners.
        assert_eq!(page.matches(">orthanc*<").count(), 3);
        assert!(page.contains("* The PACS didn't confirm all of these images"));
    }
    let page = page(|load| load.speed = None);
    assert_eq!(page.matches(">confirmed nothing<").count(), 2);
}

#[test]
fn says_which_speeds_are_missing() {
    let mut results = results_of(vec![all_passed().remove(4)]);
    let mut other = results_of(vec![all_passed().remove(4)]);
    other.pacs[0].name = PacsName::Dcmqrscp;
    other.pacs[0].checks[0].outcome = Outcome::CouldNotFinish { error: Vec::new() };
    other.pacs[0].checks[0].numbers.loads.pop();
    results.pacs.append(&mut other.pacs);
    let (_, page) = views(&[results], &[]);
    assert_eq!(page.matches(">stopped before this<").count(), 2);
}

#[test]
fn says_what_was_left_out() {
    let gaps = |checks| {
        let (lines, page) = views(&[results_of(checks)], &[]);
        let gaps = lines
            .iter()
            .skip_while(|it| *it != "Not tested in these runs:");
        let gaps = Vec::from_iter(gaps.skip(1).map(|line| line.trim().to_owned()));
        for gap in &gaps {
            assert!(page.contains(gap), "{gap}");
        }
        gaps
    };
    let others = [
        "dcm4chee",
        "Not in these results at all.",
        "dcmqrscp",
        "Not in these results at all.",
    ];
    assert_eq!(gaps(all_passed()), others);

    let mut checks = all_passed();
    checks[0].settings = Settings::Store { real_images: false };
    for check in &mut checks[1..3] {
        check.numbers.not_accepted = vec![NotAccepted {
            what: private("CT in JPEG"),
            images: 3,
        }];
    }
    checks[2].numbers.not_compared = Some(5);
    checks[3].numbers.rounds.truncate(8);
    checks.remove(4);
    let said = gaps(checks);
    assert_eq!(
        said[..6],
        [
            "orthanc",
            "store: No real images, only fake ones.",
            "find, move: 3 images not sent, because the PACS doesn't accept CT in JPEG.",
            "move: 5 images came back in another format, with pixels that could not be compared.",
            "crash: Only 8 crashes, each at another moment. By default there are 20.",
            "load: Not run.",
        ]
    );
    assert_eq!(said[6..], others);

    let (_, page) = views(&[results_of(all_passed())], &[]);
    for never in [
        "A power cut.",
        "Several scanners that send during a crash.",
        "A crash while the PACS sends images",
        "no C-GET",
    ] {
        assert!(page.contains(never), "{never}");
    }
}

#[test]
fn puts_files_together() {
    let of = |name, checks, version: &str| {
        let mut results = results_of(checks);
        let pacs = &mut results.pacs[0];
        pacs.name = name;
        pacs.setup = Some(Setup {
            version: version.to_owned(),
            files: Default::default(),
            is_certain: false,
        });
        results
    };
    let mut passed = all_passed();
    let mut load = passed.remove(4);
    // It was down.
    let error = vec![private("could not connect")];
    load.outcome = Outcome::CouldNotRun { error };
    let mut first = of(PacsName::Orthanc, passed, "1");
    let implementation = |version| {
        Some(Implementation {
            class_uid: None,
            version_name: Some(private(version)),
        })
    };
    first.pacs[0].implementation = implementation("LIB_1");
    let down = || {
        let mut down = of(PacsName::Orthanc, vec![load.clone_by_json()], "1");
        // Still the same PACS.
        down.pacs[0].setup.as_mut().unwrap().is_certain = true;
        down
    };
    let (lines, _) = views(&[down(), first.clone_by_json()], &[]);
    assert_eq!(
        lines[1],
        "orthanc  passed  passed  passed  passed  could not run  passed"
    );
    assert!(!lines[2].starts_with("orthanc"));

    // A file that is there twice counts once, and a check that was run twice counts twice.
    let (lines, _) = views(&[first.clone_by_json(), first.clone_by_json(), down()], &[]);
    assert_eq!(
        lines[1],
        "orthanc  passed  passed  passed  passed  could not run  passed"
    );
    let again = of(PacsName::Orthanc, vec![all_passed().remove(4)], "1");
    let (lines, page) = views(&[again, first.clone_by_json(), down()], &[]);
    assert_eq!(
        lines[1],
        "orthanc  passed  passed  passed  passed  could not run, passed  passed"
    );
    assert_eq!(cells(&page)[4], "! could not run✓ passed");
    let headings = lines
        .iter()
        .filter(|it| it.starts_with("orthanc load at 20"));
    assert_eq!(headings.count(), 1, "{lines:#?}");

    // Another version is another PACS, and so is another implementation.
    let mut other = of(PacsName::Orthanc, all_passed(), "1");
    other.pacs[0].implementation = implementation("LIB_2");
    let dcm4chee = of(PacsName::Dcm4chee, all_passed(), "1");
    let (lines, page) = views(
        &[
            first,
            of(PacsName::Orthanc, all_passed(), "2"),
            other,
            dcm4chee,
        ],
        &[],
    );
    let names = Vec::from_iter(lines[1..5].iter().map(|line| &line[..10]));
    assert_eq!(
        names,
        ["dcm4chee  ", "orthanc #1", "orthanc #2", "orthanc #3"]
    );
    assert_eq!(
        lines[5..8],
        [
            "orthanc #1: 1. Calls itself LIB_1.",
            "orthanc #2: 2. Calls itself nothing.",
            "orthanc #3: 1. Calls itself LIB_2.",
        ]
    );
    for version in ["<dd>2</dd>", "LIB_1", "LIB_2"] {
        assert!(page.contains(version), "{version}");
    }
}

/// Whether the checks are in one file or in several, and in whatever order they ran.
#[test]
fn one_file_is_like_several() {
    let start = jiff::Timestamp::UNIX_EPOCH;
    let mut several = Vec::new();
    for name in [PacsName::Dcmqrscp, PacsName::Orthanc] {
        for mut check in all_passed().into_iter().rev() {
            let hours = i64::try_from(several.len()).unwrap();
            check.started = start + jiff::SignedDuration::from_hours(hours);
            check.outcome = Outcome::Failed;
            let mut results = results_of(vec![check]);
            results.started = results.pacs[0].checks[0].started;
            results.pacs[0].name = name;
            // Linux doesn't always tell, and then it could be another machine in each file.
            results.machine.cpu = Some("Some processor".to_owned());
            several.push(results);
        }
    }
    let mut one = several[0].clone_by_json();
    one.pacs.clear();
    for files in several.chunks(6) {
        let mut pacs = files[0].clone_by_json().pacs.remove(0);
        pacs.checks = files
            .iter()
            .flat_map(|it| it.clone_by_json().pacs.remove(0).checks)
            .collect();
        one.pacs.push(pacs);
    }
    let (lines, page) = views(&several, &[]);
    assert_eq!(views(&[one], &[]), (lines.clone(), page.clone()));
    assert!(page.contains("1970-01-01 00:00 UTC to 1970-01-01 11:00 UTC"));
    let failed = lines
        .iter()
        .filter_map(|line| line.strip_suffix(": FAILED"));
    let expected = ["orthanc", "dcmqrscp"].iter().flat_map(|name| {
        ["store", "find", "move", "crash", "load", "protocol"].map(|it| format!("{name} {it}"))
    });
    assert_eq!(Vec::from_iter(failed), Vec::from_iter(expected));
}

trait CloneByJson {
    fn clone_by_json(&self) -> Self;
}

impl<T: serde::Serialize + serde::de::DeserializeOwned> CloneByJson for T {
    fn clone_by_json(&self) -> Self {
        serde_json::from_value(serde_json::to_value(self).unwrap()).unwrap()
    }
}

#[test]
fn shows_how_each_pacs_took_a_case() {
    let case = |ended: &str| results::Case {
        name: "a release of 5 bytes".to_owned(),
        requirements: vec!["DIMSE-PDU-010".to_owned()],
        expected: "aborted with 2, 6".to_owned(),
        ended: ended.to_owned(),
    };
    let of = |name, ended| {
        let mut checks = all_passed();
        checks[5].numbers.cases = vec![case(ended)];
        let mut results = results_of(checks);
        results.pacs[0].name = name;
        results
    };
    let all = [
        of(PacsName::Dcm4chee, "aborted with 2, 6"),
        of(PacsName::Orthanc, "released as if nothing was wrong"),
    ];
    let (_, page) = views(&all, &[]);
    let row = "<th scope=\"row\">a release of 5 bytes</th><td>aborted with 2, 6</td><td>✓</td>\
               <td>released as if nothing was wrong</td><td>DIMSE-PDU-010</td>";
    assert_eq!(page.matches(row).count(), 1);
    let (_, page) = views(&[results_of(all_passed())], &[]);
    assert!(page.contains("No protocol check tried anything."));
}

#[test]
fn explains_accepted_differences() {
    let mut checks = all_passed();
    let accepted = |tag, times| {
        let accepted = pacs::Accepted {
            kind: AcceptedKind::AddedAttribute,
            level: Some(Level::Image),
            tag: Some(tag),
            what: None,
        };
        Accepted::new(&accepted, times)
    };
    checks[2].accepted = vec![
        accepted(tags::ISSUER_OF_PATIENT_ID, 3),
        accepted(tags::STUDY_ID, 1),
    ];
    checks[4].accepted = vec![accepted(tags::ISSUER_OF_PATIENT_ID, 4)];
    let (lines, page) = views(&[results_of(checks)], &[]);
    assert!(lines.contains(&"All 6 checks passed.".to_owned()));
    assert_eq!(page.matches("Adds an attribute to images").count(), 1);
    assert_eq!(page.matches("PS3.4, B.4.1.3").count(), 1);
    assert!(page.contains("<li>IssuerOfPatientID of images: 7 times in move, load</li>"));
    assert!(page.contains("<li>StudyID of images: 1 time in move</li>"));
}

#[test]
fn says_what_was_tested() {
    let mut results = full();
    results.harness.is_release_build = false;
    let (_, page) = views(&[results], &[]);
    for part in [
        "<dt>Version we set up</dt><dd>dcmtk=3.",
        "<dt>What it calls itself</dt><dd>FAKE_1, 1.2.3. This can be the library",
        "<summary>Settings in dcmqrscp.cfg</summary>",
        "MaxAssociations = 100\n",
        "1 (0xB000)",
        "20 images of 512 KiB from each of 1 and 10 scanners, sent to 127.0.0.1:0",
        "Debug build of the harness, which is slow",
    ] {
        assert!(page.contains(part), "{part}\n{page}");
    }
    let (_, page) = views(&[results_of(all_passed())], &[]);
    for part in [
        "<dd>Unknown version, not the one of tests/e2e/other-pacs</dd>",
        "<dd>nothing. This can be",
    ] {
        assert!(page.contains(part), "{part}");
    }
}

#[test]
fn needs_a_pacs_only_for_a_check() {
    let parse = |args: &str| {
        let args = ["damsel-e2e"].into_iter().chain(args.split(' '));
        parse(args.map(OsString::from))
    };
    for fine in [
        "--pacs orthanc store",
        "--pacs orthanc --listen 127.0.0.1:0 move --results a.json",
        "report a.json",
        "report a.json b.json --html c.html --all",
    ] {
        parse(fine).unwrap();
    }
    for (wrong, kind, message) in [
        ("store", ErrorKind::MissingRequiredArgument, "--pacs <PACS>"),
        ("report", ErrorKind::MissingRequiredArgument, "<RESULTS>"),
        (
            "--pacs orthanc report a",
            ErrorKind::ArgumentConflict,
            "--pacs is for a check",
        ),
        (
            "--called-ae A report a",
            ErrorKind::ArgumentConflict,
            "--called-ae is",
        ),
        (
            "--listen 127.0.0.1:0 report a",
            ErrorKind::ArgumentConflict,
            "--listen is",
        ),
        (
            "report a --results b",
            ErrorKind::ArgumentConflict,
            "--results is",
        ),
        (
            "report a --no-real-images",
            ErrorKind::ArgumentConflict,
            "--no-real-images is",
        ),
        // A forgotten name must not cost the results.
        (
            "report --html a.json b.json",
            ErrorKind::ValueValidation,
            "end in .html",
        ),
    ] {
        let error = parse(wrong).unwrap_err();
        assert_eq!(error.kind(), kind, "{wrong}");
        assert!(error.to_string().contains(message), "{error}");
    }
}

#[test]
fn needs_every_file() {
    let dir = Dir::new();
    let good = dir.0.join("good.json");
    results_of(all_passed()).save(&good).unwrap();
    let report = |args: &[&Path]| {
        let args = args.iter().map(|arg| arg.as_os_str().to_owned());
        let args = ["damsel-e2e", "report"]
            .map(OsString::from)
            .into_iter()
            .chain(args);
        execute(parse(args).unwrap(), &|_| {})
    };
    report(&[&good]).unwrap();
    let error = report(&[&good, &dir.0.join("none.json")]).unwrap_err();
    assert!(matches!(error, Error::ReadResults { .. }), "{error:?}");
    let taken = dir.0.join("taken.html");
    fs::create_dir(&taken).unwrap();
    let error = report(&[&good, Path::new("--html"), &taken]).unwrap_err();
    assert!(matches!(error, Error::SaveReport { .. }), "{error:?}");
}
