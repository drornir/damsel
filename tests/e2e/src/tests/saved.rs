//! What is in the file with the results.

use std::{
    cell::RefCell,
    env,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

use super::{
    liar::{Fault, liar, nothing_accepted},
    *,
};
use find::Name;
use private::Text;
use results::{Accepted, Object, Outcome, ProblemKind, Stage};

/// A directory that goes away with the test.
pub struct Dir(pub PathBuf);

impl Dir {
    pub fn new() -> Self {
        let dir = env::temp_dir().join(format!("damsel-e2e-{}", new_uid()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn files(&self) -> Vec<String> {
        let files = fs::read_dir(&self.0).unwrap();
        files
            .map(|file| file.unwrap().file_name().into_string().unwrap())
            .collect()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The results of a check after a trip through a file, as a view gets them.
pub fn save_check(
    output: Output,
    settings: Settings,
    result: &Result<(), Error>,
) -> results::Check {
    let dir = Dir::new();
    let path = dir.0.join("results.json");
    let mut results = results_of(vec![output.into_check(settings, result)]);
    results.save(&path).unwrap();
    let mut read = Results::read(&path).unwrap();
    assert_eq!(read, results);
    results.pacs.clear();
    read.pacs.remove(0).checks.remove(0)
}

/// The results of these checks on a made-up PACS.
pub fn results_of(checks: Vec<results::Check>) -> Results {
    let text = |text| Private::new().text(text);
    Results::new(vec![results::Pacs {
        name: PacsName::Orthanc,
        addr: text("127.0.0.1:1"),
        called_ae: text("FAKE"),
        calling_ae: text("DAMSEL_E2E"),
        implementation: None,
        setup: None,
        checks,
    }])
}

pub struct Run {
    lines: Vec<String>,
    json: String,
    pub results: Results,
    result: Result<(), Error>,
}

impl Run {
    fn check(&self) -> &results::Check {
        let [pacs] = &self.results.pacs[..] else {
            panic!("{:?}", self.results)
        };
        assert_eq!(pacs.checks.len(), 1);
        &pacs.checks[0]
    }

    /// What the check says went wrong, if it couldn't run.
    fn why_not_run(&self) -> Vec<String> {
        match &self.check().outcome {
            Outcome::CouldNotRun { error } => error.iter().map(ToString::to_string).collect(),
            outcome => panic!("{outcome:?}"),
        }
    }
}

/// Runs the harness as from the command line.
fn run_harness(addr: &str, args: &[&str]) -> Run {
    let dir = Dir::new();
    let path = dir.0.join("new/results.json");
    let lines = RefCell::new(Vec::new());
    let common = ["damsel-e2e", "--pacs", "orthanc", "--no-real-images"];
    let common = common.into_iter().chain(["--addr", addr, "--results"]);
    // Never the default port, where a real PACS may be sending images to another run.
    let listen = ["--listen", "127.0.0.1:0"];
    let listen = listen.iter().filter(|_| !args.contains(&"--listen"));
    let common = common.chain([path.to_str().unwrap()]);
    let common = common.chain(listen.copied());
    let args = Args::parse_from(common.chain(args.iter().copied()));
    let result = execute(args, &|line| {
        // As long as it isn't done, the file says so.
        let results = Results::read(&path).unwrap();
        let outcome = &results.pacs[0].checks[0].outcome;
        assert!(
            matches!(outcome, Outcome::CouldNotFinish { .. }),
            "{outcome:?}"
        );
        lines.borrow_mut().push(plain(&line));
    });
    Run {
        lines: lines.into_inner(),
        json: fs::read_to_string(&path).unwrap(),
        results: Results::read(&path).unwrap(),
        result,
    }
}

pub fn run_liar(fault: Fault, args: &[&str]) -> Run {
    run_harness(&liar(fault, nothing_accepted()).addr, args)
}

/// An address where nothing listens.
fn closed_addr() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().to_string()
}

#[test]
fn passed() {
    let before = Timestamp::now();
    let run = run_liar(Fault::Nothing, &["store"]);
    run.result.as_ref().unwrap();
    assert_eq!(
        run.lines,
        [
            "orthanc: confirmed 75 of 75 images",
            "orthanc: answered 75 queries"
        ]
    );
    let check = run.check();
    assert_eq!(check.outcome, Outcome::Passed);
    assert_eq!(check.settings, Settings::Store { real_images: false });
    assert!(check.problems.is_empty() && check.accepted.is_empty());
    let numbers = &check.numbers;
    assert_eq!(
        [
            numbers.images,
            numbers.confirmed,
            numbers.queries,
            numbers.queries_answered
        ],
        [75; 4]
    );
    // `store` doesn't look at these, so they aren't 0.
    let others = [numbers.decompressed, numbers.lost, numbers.changed];
    assert_eq!(others, [None; 3]);
    assert!(before <= check.started && check.started <= Timestamp::now());
    let since = Timestamp::now().duration_since(before).as_secs_f64();
    assert!(check.seconds > 0.0 && check.seconds <= since);

    let pacs = &run.results.pacs[0];
    assert_eq!(pacs.name, PacsName::Orthanc);
    assert_eq!(pacs.called_ae.to_string(), "ORTHANC");
    // The fake PACS is made with dicom-rs. It isn't the one of tests/e2e/other-pacs.
    let implementation = pacs.implementation.as_ref().unwrap();
    let text = |text: &Option<Text>| text.as_ref().unwrap().to_string();
    assert_eq!(
        text(&implementation.class_uid),
        dicom_ul::IMPLEMENTATION_CLASS_UID
    );
    assert_eq!(
        text(&implementation.version_name),
        dicom_ul::IMPLEMENTATION_VERSION_NAME
    );
    assert!(pacs.setup.is_none());
    assert!(run.json.contains(r#""setup": null"#), "{}", run.json);
    assert!(run.results.machine.cores.unwrap() > 0);
    assert!(run.results.machine.memory_bytes.unwrap() > 1 << 20);
    assert!(run.results.machine.os.is_some());
}

#[test]
fn failed() {
    let run = run_liar(
        Fault::Replies(|number| match number {
            3 => 0xB000,
            4 => 0xA700,
            _ => 0,
        }),
        &["store"],
    );
    assert!(matches!(
        run.result,
        Err(Error::Differences { count: 2, .. })
    ));
    let check = run.check();
    assert_eq!(check.outcome, Outcome::Failed);
    assert_eq!((check.numbers.images, check.numbers.confirmed), (75, 74));
    let [refused, missing] = &check.problems[..] else {
        panic!("{check:?}")
    };
    assert_eq!(refused.kind, ProblemKind::Refused);
    assert_eq!(refused.status.as_deref(), Some("0xA700"));
    assert!(refused.message.to_string().ends_with("with status 0xA700"));
    // The fake PACS doesn't keep what it doesn't fully accept.
    assert_eq!(missing.kind, ProblemKind::Missing);
    let [warned] = &check.numbers.with_warning[..] else {
        panic!("{check:?}")
    };
    assert_eq!(warned.status, "0xB000");
    assert_eq!(Some(&warned.image), missing.object.as_ref());
}

#[test]
fn could_not_finish() {
    let run = run_liar(
        Fault::Replies(|number| if number == 1 { 0xA700 } else { 0 }),
        &["store"],
    );
    assert_eq!(run.check().outcome, Outcome::Failed);

    let run = run_liar(Fault::HangsUp(2), &["store"]);
    assert!(matches!(run.result, Err(Error::Association { .. })));
    let check = run.check();
    let Outcome::CouldNotFinish { error } = &check.outcome else {
        panic!("{check:?}")
    };
    // The whole chain, as on the command line.
    assert!(error.len() > 1, "{error:?}");
    let first = error[0].to_string();
    assert!(
        first.contains("failed while storing image 2.25."),
        "{first}"
    );
    assert_eq!((check.numbers.images, check.numbers.confirmed), (75, 2));
    assert_eq!(check.numbers.queries, 0);
}

/// Refuses an image, and then hangs up.
#[test]
fn keeps_what_it_found_before_an_error() {
    let mut number = 0;
    let pacs = fake_pacs(move |mut association| {
        while let Some((request, _)) = receive(&mut association) {
            number += 1;
            match number {
                1 => send(&mut association, reply(&request, 0, None)),
                2 => send(&mut association, reply(&request, 0xA700, None)),
                _ => return,
            }
        }
    });
    let run = run_harness(&pacs.addr, &["store"]);
    let check = run.check();
    assert!(matches!(check.outcome, Outcome::CouldNotFinish { .. }));
    let kinds = Vec::from_iter(check.problems.iter().map(|problem| problem.kind));
    assert_eq!(kinds, [ProblemKind::Refused]);
}

#[test]
fn counts_failed_queries_apart() {
    let mut number = 0;
    let pacs = fake_pacs(move |mut association| {
        number += 1;
        let (request, _) = receive(&mut association).unwrap();
        if number == 2 {
            return association.abort().unwrap();
        }
        send(&mut association, reply(&request, 0, None));
        assert!(receive(&mut association).is_none());
    });
    let set = confirmed_set();
    let queries = queries::presence(&set.images[..3]);
    let mut output = Output::new(&pacs, &|_| {});
    check(&pacs, &queries, [].iter(), &mut |it| output.found(it)).unwrap();
    let result = output.finish();
    let check = save_check(output, Settings::Store { real_images: true }, &result);
    let numbers = &check.numbers;
    assert_eq!((numbers.queries, numbers.queries_answered), (3, 2));
    assert_eq!(check.problems.len(), 1);
}

#[test]
fn could_not_run() {
    let run = run_harness(&closed_addr(), &["store"]);
    assert!(matches!(run.result, Err(Error::Connect { .. })));
    let why = run.why_not_run();
    assert!(
        why[0].starts_with("could not connect to ORTHANC at "),
        "{why:?}"
    );
    assert!(why.len() > 1, "{why:?}");
    assert!(run.results.pacs[0].implementation.is_none());

    // The port is taken, so the PACS never gets to do anything wrong.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let taken = listener.local_addr().unwrap().to_string();
    for check in ["move", "crash", "load"] {
        let pacs = liar(Fault::Nothing, nothing_accepted());
        let run = run_harness(&pacs.addr, &["--listen", &taken, check]);
        assert!(matches!(run.result, Err(Error::Listen { .. })));
        let why = run.why_not_run();
        assert!(
            why[0].starts_with(&format!("could not listen on {taken}")),
            "{why:?}"
        );
        assert!(run.check().numbers.images == 0);
        // It was asked before, so this is known.
        assert!(run.results.pacs[0].implementation.is_some());
    }
}

/// Problems have all their parts, and not only a message.
#[test]
fn structured_problems() {
    let run = run_liar(
        Fault::Answers(|query, answers| {
            if text(query, tags::STUDY_ID).as_deref() == Some("2") {
                answers[0].put(element(tags::ACCESSION_NUMBER, "7"));
                answers[1].put(element(tags::STUDY_DESCRIPTION, ""));
                answers[2].remove_element(tags::STUDY_TIME);
                answers[3].put(element(tags::PATIENT_NAME, "SECRET"));
            }
        }),
        &["find"],
    );
    let check = run.check();
    let of = |name: &str| {
        let mut problems = check.problems.iter();
        let is_it = |it: &&results::Problem| it.attribute.as_ref().unwrap().name == name;
        problems.find(is_it).unwrap()
    };
    let value = |value: &Option<Text>| value.as_ref().map(ToString::to_string);
    assert_eq!(check.problems.len(), 4);

    let problem = of("AccessionNumber");
    assert_eq!(problem.kind, ProblemKind::WrongValue);
    assert_eq!(problem.doing.action, compare::Action::Finding);
    assert_eq!(problem.doing.what.to_string(), "studies with StudyID 2");
    let Object {
        level,
        uid,
        real_image,
    } = problem.object.as_ref().unwrap();
    let uid = uid.as_ref().unwrap().to_string();
    assert_eq!((*level, real_image), (Level::Study, &None));
    assert!(uid.starts_with("2.25."), "{uid}");
    assert_eq!(problem.attribute.as_ref().unwrap().tag, "(0008,0050)");
    let expected = value(&problem.expected).unwrap();
    assert_eq!(value(&problem.received).as_deref(), Some("7"));
    assert!(!problem.is_private);
    assert_eq!(
        problem.message.to_string(),
        format!(
            "finding studies with StudyID 2: study {uid}: AccessionNumber should be \
             {expected:?}, but is \"7\""
        )
    );

    let problem = of("StudyDescription");
    assert_eq!(problem.kind, ProblemKind::WrongValue);
    assert!(value(&problem.expected).unwrap().starts_with("MR "));
    assert_eq!(value(&problem.received).as_deref(), Some(""));

    let problem = of("StudyTime");
    assert_eq!(problem.kind, ProblemKind::MissingAttribute);
    assert_eq!(value(&problem.expected).as_deref(), Some("000000"));
    assert_eq!(problem.received, None);

    let problem = of("PatientName");
    assert_eq!(problem.kind, ProblemKind::WrongValue);
    assert!(problem.is_private);
    assert_eq!((&problem.expected, &problem.received), (&None, &None));
    assert!(!run.json.contains("SECRET"), "{}", run.json);
}

/// Our messages never mention a patient, but the PACS can put one where it doesn't belong.
#[test]
fn hides_misplaced_patients() {
    let run = run_liar(
        Fault::Answers(|query, answers| {
            if text(query, tags::STUDY_ID).as_deref() == Some("2") {
                for (answer, tag) in answers
                    .iter_mut()
                    .zip([tags::PATIENT_NAME, tags::PATIENT_ID])
                {
                    let value = text(answer, tag).unwrap();
                    answer.put(element(tags::STUDY_DESCRIPTION, &format!("x{value}x")));
                }
            }
        }),
        &["find"],
    );
    let problems = &run.check().problems;
    assert_eq!(problems.len(), 2, "{problems:?}");
    for problem in problems {
        let received = problem.received.as_ref().unwrap().to_string();
        assert_eq!(received, "x[patient]x");
    }
    for output in run.lines.iter().chain([&run.json]) {
        assert!(!output.contains("FAKE"), "{output}");
    }
}

/// An ID in a clinical trial identifies a patient too.
#[test]
fn hides_trial_ids() {
    let pacs = nothing_accepted();
    let mut image = KnownSet::new().images.remove(0);
    let mut got = image.dataset.clone();
    let tag = tags::CLINICAL_TRIAL_SUBJECT_ID;
    image.dataset.put(element(tag, "SECRET-1"));
    got.put(element(tag, "SECRET-2"));
    let problem = retrieve::wrong_attributes(&image.name(), &image.dataset, &got).remove(0);
    let doing = compare::Doing {
        action: compare::Action::Moving,
        what: "it".to_owned(),
    };
    let lines = RefCell::new(Vec::new());
    let say = |line: String| lines.borrow_mut().push(plain(&line));
    let mut output = Output::new(&pacs, &say);
    output.wrong(vec![Difference { doing, problem }]);
    let result = output.finish();
    let check = save_check(output, Settings::Store { real_images: true }, &result);
    let json = serde_json::to_string(&check).unwrap();
    assert!(json.contains("ClinicalTrialSubjectID"), "{json}");
    assert!(!json.contains("SECRET"), "{json}");
    assert!(!lines.into_inner()[0].contains("SECRET"));
}

#[test]
fn hides_who_ran_it_and_where() {
    let private = Private::new();
    let home = env::home_dir().unwrap();
    let home = home.to_str().unwrap();
    let user = Path::new(home).file_name().unwrap().to_str().unwrap();
    let host = sysinfo::System::host_name().unwrap();
    let text = |text: String| private.text(&text).to_string();
    for (given, expected) in [
        (
            format!("could not read or write {home}/.cache/a.dcm"),
            "could not read or write ~/.cache/a.dcm",
        ),
        (
            format!(
                "'{}/other-pacs/orthanc/compose.yaml'",
                env!("CARGO_MANIFEST_DIR")
            ),
            "'tests/e2e/other-pacs/orthanc/compose.yaml'",
        ),
        (format!("/tmp/{user}/a"), "/tmp/[user]/a"),
        (format!("x{user}x"), &format!("x{user}x")),
        (format!("FAKE at {host}:104"), "FAKE at [host]:104"),
        (
            format!("FAKE at {}:104", host.to_uppercase()),
            "FAKE at [host]:104",
        ),
    ] {
        assert_eq!(text(given), expected);
    }

    // The same through the whole harness, in the settings and in the error.
    let listen = format!("{home}/{host}");
    let pacs = liar(Fault::Nothing, nothing_accepted());
    let run = run_harness(&pacs.addr, &["--listen", &listen, "move"]);
    let Settings::Move { listen, .. } = &run.check().settings else {
        panic!("{:?}", run.check())
    };
    assert_eq!(listen.to_string(), "~/[host]");
    assert!(run.why_not_run()[0].contains("listen on ~/[host],"));
    for private in [home, user, &host] {
        assert!(!run.json.contains(private), "{}", run.json);
    }

    let commands = ["--kill", "false PASS", "--start", "true PASS"];
    let run = run_harness(&closed_addr(), &[&["crash"][..], &commands].concat());
    assert!(!run.json.contains("PASS"), "{}", run.json);
    assert!(run.json.contains(r#""own_commands": true"#));
}

/// Of the commands that we were given, not even an error may say anything.
#[test]
fn hides_commands_in_errors() {
    let pacs = nothing_accepted();
    let mut output = Output::new(&pacs, &|_| {});
    for command in ["PW='se\"cret' true", "exit 3 # secret"] {
        output.private.add_command(command);
        let commands = Commands {
            kill: format!("{command}; exit 3"),
            start: String::new(),
        };
        let error = control::Control::kill(&commands).unwrap_err();
        let error = results::chain(&error, &output.private);
        let error = error[0].to_string();
        assert!(!error.contains("cret"), "{error}");
        assert!(error.contains("[command]"), "{error}");
    }
}

/// Whatever the PACS sends, the file is valid and says the same.
#[test]
fn keeps_odd_strings() {
    const ODD: &str = "\"},\\ \n\r\t\u{1b}[31m\u{7f}\u{2028}\u{feff}\u{202e}😀<script>";
    let run = run_liar(
        Fault::Answers(|query, answers| {
            if text(query, tags::STUDY_ID).as_deref() == Some("2") {
                // A single value may not have backslashes.
                let odd = ODD.replace('\\', "");
                answers[0].put(element(tags::STUDY_DESCRIPTION, &odd));
                let mut extra = answers[1].clone();
                let odd = odd.replace(|char: char| !char.is_ascii(), "");
                extra.put(element(tags::STUDY_INSTANCE_UID, &odd));
                answers.push(extra);
            }
        }),
        &["find"],
    );
    let [value, extra] = &run.check().problems[..] else {
        panic!("{:?}", run.check())
    };
    let odd = ODD.replace('\\', "");
    assert_eq!(value.received.as_ref().unwrap().to_string(), odd);
    let uid = extra.object.as_ref().unwrap().uid.as_ref().unwrap();
    let ascii = odd.replace(|char: char| !char.is_ascii(), "");
    assert_eq!(uid.to_string(), ascii);

    let mut results = results_of(Vec::new());
    results.pacs[0].called_ae = Private::new().text(&format!("{ODD}\0"));
    let dir = Dir::new();
    let path = dir.0.join("results.json");
    results.save(&path).unwrap();
    assert_eq!(Results::read(&path).unwrap(), results);
}

#[test]
fn replaces_the_file_as_a_whole() {
    let dir = Dir::new();
    let path = dir.0.join("results.json");
    let mut results = results_of(Vec::new());
    results.save(&path).unwrap();
    let before = fs::read_to_string(&path).unwrap();

    // Who has the old file open still sees all of it.
    let mut old = File::open(&path).unwrap();
    results.pacs.clear();
    results.save(&path).unwrap();
    let mut content = String::new();
    old.read_to_string(&mut content).unwrap();
    assert_eq!(content, before);
    assert_eq!(Results::read(&path).unwrap(), results);
    assert_eq!(dir.files(), ["results.json"]);

    // A directory can't be replaced, and nothing is left behind.
    let taken = dir.0.join("taken");
    fs::create_dir(&taken).unwrap();
    let error = results.save(&taken).unwrap_err();
    assert!(matches!(error, Error::SaveResults { .. }), "{error:?}");
    assert_eq!(dir.files().len(), 2);
}

/// Nothing goes to the PACS then.
#[test]
fn can_not_save() {
    let dir = Dir::new();
    let (pacs, thread) = fake_pacs_once(|_| panic!("connected"));
    let path = dir.0.to_str().unwrap();
    let args = ["damsel-e2e", "--pacs", "orthanc", "--addr", &pacs.addr];
    let args = args.into_iter().chain(["--results", path, "store"]);
    let error = execute(Args::parse_from(args), &|_| {}).unwrap_err();
    assert!(matches!(error, Error::SaveResults { .. }), "{error:?}");
    assert!(!thread.is_finished());
}

/// When the file can't be written anymore at the end, the harness doesn't pass.
#[test]
fn can_not_save_the_end() {
    let refuse = Fault::Replies(|number| if number == 0 { 0xA700 } else { 0 });
    for (fault, is_wrong) in [(Fault::Nothing, false), (refuse, true)] {
        let dir = Dir::new();
        let path = dir.0.join("results.json");
        let addr = liar(fault, nothing_accepted()).addr;
        let args = ["damsel-e2e", "--pacs", "orthanc", "--no-real-images"];
        let args = args.into_iter().chain(["--addr", &addr, "--results"]);
        let args = args.chain([path.to_str().unwrap(), "store"]);
        let error = execute(Args::parse_from(args), &|_| {
            let _ = fs::remove_file(&path);
            let _ = fs::create_dir(&path);
        });
        match error.unwrap_err() {
            Error::Differences { .. } => assert!(is_wrong),
            Error::SaveResults { .. } => assert!(!is_wrong),
            error => panic!("{error:?}"),
        }
    }
}

#[test]
fn reads_only_what_it_knows() {
    let dir = Dir::new();
    let path = dir.0.join("results.json");
    results_of(Vec::new()).save(&path).unwrap();
    let json = fs::read_to_string(&path).unwrap();
    assert!(json.contains(r#""format": 1,"#), "{json}");
    let read = |json: &str| {
        fs::write(&path, json).unwrap();
        Results::read(&path).unwrap_err()
    };
    for other in [
        json.replace(r#""format": 1,"#, r#""format": 2,"#),
        r#"{"format": 2, "pacs": "in another way"}"#.to_owned(),
    ] {
        let error = read(&other);
        assert!(
            matches!(error, Error::UnknownFormat { format: 2, .. }),
            "{error:?}"
        );
        assert!(error.to_string().contains("only knows format 1"));
    }
    for broken in [&json[..json.len() / 2], "{}", ""] {
        let error = read(broken);
        assert!(matches!(error, Error::ReadResults { .. }), "{error:?}");
    }
}

/// From before the harness could start a PACS.
#[test]
fn reads_old_files() {
    let dir = Dir::new();
    let path = dir.0.join("results.json");
    let mut results = results_of(Vec::new());
    results.pacs[0].setup = Some(Setup::of(PacsName::Orthanc));
    results.save(&path).unwrap();
    let json = fs::read_to_string(&path).unwrap();
    let old = json.replace(",\n        \"is_certain\": false", "");
    assert!(json != old && !old.contains("is_certain"), "{json}");
    fs::write(&path, old).unwrap();
    assert_eq!(Results::read(&path).unwrap(), results);

    // All images had the same size.
    let load = |image_size| Settings::Load {
        scanners: vec![1],
        images_per_scanner: 2,
        image_size,
        listen: Private::new().text(""),
    };
    let json = serde_json::to_string(&load(4096)).unwrap();
    let old = json.replace(r#""image_size":4096,"#, "");
    assert_ne!(json, old);
    assert_eq!(serde_json::from_str::<Settings>(&old).unwrap(), load(512));
}

#[test]
fn knows_the_setup_only_where_it_is_ours() {
    let store = Settings::Store { real_images: true };
    let crash = |own_commands| Settings::Crash {
        rounds: 1,
        own_commands,
        listen: Private::new().text(""),
    };
    for (name, version) in [
        (PacsName::Dcm4chee, "dcm4che/dcm4chee-arc-psql:"),
        (PacsName::Orthanc, "orthancteam/orthanc:"),
        (PacsName::Dcmqrscp, "dcmtk="),
    ] {
        let pacs = Pacs::profile(name);
        let setup = known_setup(&pacs, &store).unwrap();
        assert!(!setup.is_certain);
        let number = setup.version.strip_prefix(version).unwrap();
        assert!(
            number.starts_with(|it: char| it.is_ascii_digit()),
            "{number}"
        );
        assert_eq!(known_setup(&pacs, &crash(false)), Some(setup));

        assert_eq!(known_setup(&pacs, &crash(true)), None);
        let addr = "127.0.0.1:104".to_owned();
        let other = Pacs {
            addr,
            ..pacs.clone()
        };
        assert_eq!(known_setup(&other, &store), None);
        let called_ae = "OTHER".to_owned();
        let other = Pacs { called_ae, ..pacs };
        assert_eq!(known_setup(&other, &store), None);
    }
}

#[test]
fn has_our_settings_without_passwords() {
    let files = |name| Setup::of(name).files;
    let orthanc = &files(PacsName::Orthanc)["compose.yaml"];
    for setting in [
        "ORTHANC__DEFAULT_ENCODING: Utf8",
        r#""SELF": ["ORTHANC", "localhost", 4242]"#,
        "- 127.0.0.1:4242:4242\n",
    ] {
        assert!(orthanc.contains(setting), "{orthanc}");
    }
    let dcmqrscp = files(PacsName::Dcmqrscp);
    assert!(dcmqrscp["compose.yaml"].contains("command: [dcmqrscp, --single-process]"));
    assert!(dcmqrscp["dcmqrscp.cfg"].contains("MaxAssociations = 100"));
    assert!(files(PacsName::Dcm4chee)["compose.yaml"].contains("POSTGRES_USER: pacs"));
    for name in [PacsName::Dcm4chee, PacsName::Orthanc, PacsName::Dcmqrscp] {
        for file in files(name).values() {
            let lowercase = file.to_lowercase();
            for not_wanted in ["password", "secret", "healthcheck", "interval"] {
                assert!(!lowercase.contains(not_wanted), "{file}");
            }
            let is_comment = |line: &str| line.trim_start().starts_with('#');
            assert!(!file.lines().any(is_comment), "{file}");
        }
    }
}

#[test]
fn says_why_differences_are_accepted() {
    let pacs = nothing_accepted();
    let mut output = Output::new(&pacs, &|_| {});
    let added = |tag| pacs::Accepted {
        kind: AcceptedKind::AddedAttribute,
        level: Some(Level::Image),
        tag: Some(tag),
        what: None,
    };
    for tag in [
        tags::ISSUER_OF_PATIENT_ID,
        tags::STUDY_ID,
        tags::ISSUER_OF_PATIENT_ID,
    ] {
        output.found(Finding::Accepted(added(tag)));
    }
    let check = save_check(output, Settings::Store { real_images: true }, &Ok(()));
    // They aren't problems.
    assert_eq!(check.outcome, Outcome::Passed);
    let times = |it: &Accepted| (it.attribute.as_ref().unwrap().name.clone(), it.times);
    let times = Vec::from_iter(check.accepted.iter().map(times));
    assert_eq!(
        times,
        [
            ("IssuerOfPatientID".to_owned(), 2),
            ("StudyID".to_owned(), 1)
        ]
    );
    assert!(check.accepted[0].why.contains("PS3.4, B.4.1.3"));
}

#[test]
fn says_what_was_not_accepted() {
    let pacs = liar(Fault::Nothing, nothing_accepted());
    let mut output = Output::new(&pacs, &|_| {});
    let mut set = KnownSet::new();
    for image in &mut set.images[..3] {
        image.sop_class = uids::CT_IMAGE_STORAGE.to_owned();
    }
    run(&pacs, Check::Store, None, set, &mut output).unwrap();
    let name = |number: usize| Name {
        level: Level::Image,
        uid: Some(number.to_string()),
        kind: Some("ct"),
    };
    // Several queries can find the same image.
    for number in [1, 2, 1] {
        output.found(Finding::Decompressed(name(number)));
    }
    let settings = Settings::Move {
        real_images: true,
        listen: output.private.text(""),
    };
    let numbers = save_check(output, settings, &Ok(())).numbers;
    assert_eq!(numbers.decompressed, Some(2));
    let [not_accepted] = &numbers.not_accepted[..] else {
        panic!("{numbers:?}")
    };
    assert_eq!(
        not_accepted.what.to_string(),
        "CT Image Storage in Implicit VR Little Endian"
    );
    assert_eq!(not_accepted.images, 3);
    assert_eq!((numbers.images, numbers.confirmed), (75, 72));
}

/// Every problem has a kind of its own, and the values that go with it.
#[test]
fn kinds_of_problems() {
    let name = || KnownSet::new().images[0].name();
    let error = || Error::NoCacheDir;
    let attribute = |wrong| Problem::Attribute {
        object: name(),
        tag: tags::ROWS,
        wrong,
    };
    let value = |got: Option<&str>| Problem::Value {
        object: name(),
        tag: tags::ROWS,
        got: got.map(str::to_owned),
        expected: "64".to_owned(),
    };
    let refused = Problem::Refused {
        image: name(),
        status: 0xA700,
        is_again: false,
    };
    let bytes = compare::Wrong::Bytes {
        from: 1,
        expected_length: 2,
        length: 3,
    };
    let counts = Problem::Counts {
        counts: compare::Counts {
            remaining: 1,
            completed: 2,
            failed: 3,
            warning: 4,
        },
        is_final: true,
        arrived: 5,
    };
    let never_connected = Problem::NeverConnected {
        receiver: "us".to_owned(),
        images: 6,
    };
    let unreadable = Problem::Unreadable {
        object: name(),
        error: error(),
    };
    let message = "confirmed nothing";
    let received = "2 completed, 3 failed, 4 with a warning and 1 remaining";
    let none = ["", "", "", "", ""];
    // With the status, the number of images, what was expected and received, and the error.
    let no_home = "could not find the home directory, to keep the real images in";
    let cases = [
        (refused, ProblemKind::Refused, ["0xA700", "", "", "", ""]),
        (
            Problem::NothingConfirmed { message },
            ProblemKind::NothingConfirmed,
            none,
        ),
        (
            Problem::BrokeOff { error: error() },
            ProblemKind::BrokeOff,
            ["", "", "", "", no_home],
        ),
        (
            Problem::Failed { error: error() },
            ProblemKind::QueryFailed,
            ["", "", "", "", no_home],
        ),
        (
            Problem::Status { status: 0xC000 },
            ProblemKind::FailureStatus,
            ["0xC000", "", "", "", ""],
        ),
        (
            Problem::HiddenUnsupportedKey { answers: 8, of: 9 },
            ProblemKind::HiddenUnsupportedKey,
            ["0xFF00", "", "", "", ""],
        ),
        (
            Problem::Missing { object: name() },
            ProblemKind::Missing,
            none,
        ),
        (Problem::Extra { object: name() }, ProblemKind::Extra, none),
        (
            Problem::Repeated { object: name() },
            ProblemKind::Repeated,
            none,
        ),
        (
            unreadable,
            ProblemKind::Unreadable,
            ["", "", "", "", no_home],
        ),
        (
            value(Some("65")),
            ProblemKind::WrongValue,
            ["", "", "64", "65", ""],
        ),
        (
            value(None),
            ProblemKind::MissingAttribute,
            ["", "", "64", "", ""],
        ),
        (
            attribute(compare::Wrong::Missing),
            ProblemKind::MissingAttribute,
            none,
        ),
        (
            attribute(compare::Wrong::Added),
            ProblemKind::AddedAttribute,
            none,
        ),
        (
            attribute(compare::Wrong::Different),
            ProblemKind::WrongContent,
            none,
        ),
        (attribute(bytes), ProblemKind::WrongContent, none),
        (
            counts,
            ProblemKind::WrongCounts,
            ["", "", "5 images", received, ""],
        ),
        (
            Problem::LeftOut { images: 7 },
            ProblemKind::LeftOut,
            ["", "7", "", "", ""],
        ),
        (
            never_connected,
            ProblemKind::NeverConnected,
            ["", "6", "", "", ""],
        ),
    ];
    for (problem, kind, values) in cases {
        let doing = compare::Doing {
            action: compare::Action::Moving,
            what: "it".to_owned(),
        };
        let difference = Difference { doing, problem };
        let saved = results::Problem::new(&difference, None, &Private::new());
        assert_eq!(saved.kind, kind, "{saved:?}");
        let text = |text: Option<&Text>| text.map(ToString::to_string).unwrap_or_default();
        let got = [
            saved.status.clone().unwrap_or_default(),
            saved
                .images
                .map(|images| images.to_string())
                .unwrap_or_default(),
            text(saved.expected.as_ref()),
            text(saved.received.as_ref()),
            text(saved.error.first()),
        ];
        assert_eq!(got, values, "{saved:?}");
    }
}

#[test]
fn a_problem_says_when_it_came_up() {
    let pacs = nothing_accepted();
    let mut output = Output::new(&pacs, &|_| {});
    let problem = || {
        let message = "confirmed nothing";
        Difference::storing_all(Problem::NothingConfirmed { message })
    };
    let stages = [Stage::Rehearsal, Stage::Scanners(4), Stage::Recheck];
    for stage in stages {
        output.stage(stage);
        output.wrong(vec![problem(), problem()]);
    }
    let result = output.finish();
    let check = save_check(output, Settings::Store { real_images: true }, &result);
    let said = Vec::from_iter(check.problems.iter().map(|it| it.stage.unwrap()));
    assert_eq!(said, stages.map(|stage| [stage; 2]).concat());
}

/// Two runs never write to the same file, and nobody's directories are in the output.
#[test]
fn default_paths() {
    let (path, shown) = default_path("orthanc-find");
    assert!(path.ends_with(&shown), "{}", path.display());
    let shown = shown.to_str().unwrap();
    assert!(shown.starts_with("tests/e2e/results/2"), "{shown}");
    assert!(shown.contains("-orthanc-find-") && shown.ends_with(".json"));
    let ignored = include_str!("../../../../.gitignore");
    assert!(ignored.lines().any(|line| line == "/tests/e2e/results/"));
}
