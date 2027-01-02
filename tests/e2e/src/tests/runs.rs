//! Runs of all checks on PACSs that only seem to be started and deleted.

use std::{
    path::PathBuf,
    sync::{
        Mutex,
        atomic::AtomicBool,
        mpsc::{self, Sender},
    },
    time::Duration,
};

use super::{
    archive::{Faults, File, NO_FAULTS, Shared, Stored},
    lines::Buffer,
    *,
};
use all::{Run, chosen};
use control::Deploy;
use progress::Progress;
use results::Outcome;
use setup::Setup;

const ALL: [PacsName; 3] = [PacsName::Dcm4chee, PacsName::Orthanc, PacsName::Dcmqrscp];

/// What goes wrong around a PACS.
#[derive(Clone, Copy)]
struct Troubles {
    faults: Faults,
    /// Whether something of it is there before the run.
    is_there: bool,
    /// Whether someone starts it while the run is busy with something else.
    appears: bool,
    start_fails: bool,
    delete_fails: bool,
    /// Whether it still has its images after it was deleted.
    keeps_images: bool,
    /// Whether the harness panics as soon as it has to listen for images.
    panics: bool,
}

const NO_TROUBLES: Troubles = Troubles {
    faults: NO_FAULTS,
    is_there: false,
    appears: false,
    start_fails: false,
    delete_fails: false,
    keeps_images: false,
    panics: false,
};

#[derive(Clone)]
struct Fake(Arc<Parts>);

struct Parts {
    pacs: Pacs,
    archive: Arc<Shared>,
    troubles: Troubles,
    is_there: AtomicBool,
    /// How often someone asked whether it's there.
    asked: AtomicUsize,
    world: Arc<World>,
}

/// What all PACSs of a run share.
struct World {
    dir: Dir,
    /// How many checks each PACS gets.
    checks: usize,
    /// What was done to the PACSs, and how many checks the results had at that time.
    log: Mutex<Vec<String>>,
    /// Hears of every kill.
    killed: Mutex<Option<Sender<()>>>,
}

impl World {
    fn path(&self) -> PathBuf {
        self.dir.0.join("results.json")
    }

    fn log(&self, what: String) {
        let ended = Results::read(&self.path()).map_or(0, |results| {
            let checks = results.pacs.iter().flat_map(|pacs| &pacs.checks);
            assert_eq!(checks.clone().count(), self.checks * results.pacs.len());
            checks.filter(|check| !is_unfinished(check)).count()
        });
        let line = format!("{what}, {ended} checks done");
        self.log.lock().unwrap().push(line);
    }
}

fn is_unfinished(check: &results::Check) -> bool {
    let why = "the harness was stopped before the check ended";
    matches!(&check.outcome, Outcome::CouldNotFinish { error } if error[0].to_string() == why)
}

impl Fake {
    fn new(name: PacsName, troubles: Troubles, world: &Arc<World>) -> Self {
        let nowhere = "127.0.0.1:1".parse().unwrap();
        let (pacs, archive) = Shared::start(troubles.faults, nowhere);
        archive.switch(false);
        Self(Arc::new(Parts {
            pacs: Pacs {
                name,
                listen: Pacs::profile(name).listen,
                ..pacs
            },
            archive,
            troubles,
            is_there: AtomicBool::new(troubles.is_there),
            asked: AtomicUsize::new(0),
            world: world.clone(),
        }))
    }

    fn log(&self, what: &str) {
        self.0.world.log(format!("{}: {what}", self.0.pacs.name));
    }
}

/// As `docker compose` says it.
fn docker_fails(doing: &str, reason: &str) -> Result<(), Error> {
    let (doing, reason) = (doing.to_owned(), reason.to_owned());
    Err(Error::Docker { doing, reason })
}

impl control::Control for Fake {
    fn kill(&self) -> Result<(), Error> {
        self.log("kill");
        if let Some(killed) = &*self.0.world.killed.lock().unwrap() {
            killed.send(()).unwrap();
        }
        self.0.archive.kill()
    }

    fn start(&self) -> Result<(), Error> {
        self.0.archive.start_again();
        Ok(())
    }
}

impl Deploy for Fake {
    fn pacs(&self) -> Pacs {
        self.0.pacs.clone()
    }

    fn exists(&self) -> Result<bool, Error> {
        let asked = self.0.asked.fetch_add(1, Ordering::SeqCst);
        Ok(self.0.is_there.load(Ordering::SeqCst)
            || self.0.archive.len() > 0
            || self.0.troubles.appears && asked > 0)
    }

    fn create(&self) -> Result<(), Error> {
        let images = self.0.archive.len();
        self.log(&format!("create with {images} images"));
        // Docker leaves the containers there if they can't start.
        self.0.is_there.store(true, Ordering::SeqCst);
        if self.0.troubles.start_fails {
            return docker_fails("start it", "port is already allocated");
        }
        self.0.archive.switch(true);
        Ok(())
    }

    fn delete(&self) -> Result<(), Error> {
        self.log("delete");
        if self.0.troubles.delete_fails {
            return docker_fails("delete it", "no answer");
        }
        self.0.archive.switch(false);
        self.0.is_there.store(false, Ordering::SeqCst);
        if !self.0.troubles.keeps_images {
            self.0.archive.clear();
        }
        Ok(())
    }

    /// Lets the system pick a port, and tells the PACS.
    fn listen(&self, addr: &str) -> Result<Receiver, Error> {
        assert_eq!(addr, self.0.pacs.listen);
        assert!(!self.0.troubles.panics, "on purpose");
        self.log("listen");
        let receiver = Receiver::listen(&self.0.pacs, "127.0.0.1:0")?;
        self.0.archive.send_to(receiver.addr);
        Ok(receiver)
    }
}

struct Ran {
    /// Without how many checks were done.
    log: Vec<String>,
    full_log: Vec<String>,
    lines: Vec<String>,
    progress: Vec<String>,
    /// `None` if there is no file.
    results: Option<Results>,
    result: Result<(), Error>,
}

impl Ran {
    fn checks(&self, pacs: PacsName) -> &[results::Check] {
        let mut all = self.results.as_ref().unwrap().pacs.iter();
        &all.find(|it| it.name == pacs).unwrap().checks
    }

    /// The names of the checks with such an outcome.
    fn with(&self, pacs: PacsName, is_it: fn(&Outcome) -> bool) -> Vec<&str> {
        let checks = self.checks(pacs).iter();
        let checks = checks.filter(|check| is_it(&check.outcome));
        checks.map(|check| check_name(&check.settings)).collect()
    }

    fn passed(&self, pacs: PacsName) -> Vec<&str> {
        self.with(pacs, |outcome| *outcome == Outcome::Passed)
    }

    /// Why none of the checks could run.
    fn why_not_run(&self, pacs: PacsName) -> String {
        let could_not_run = |it: &Outcome| matches!(it, Outcome::CouldNotRun { .. });
        assert_eq!(self.with(pacs, could_not_run), FEW);
        let Outcome::CouldNotRun { error } = &self.checks(pacs)[0].outcome else {
            unreachable!()
        };
        error[0].to_string()
    }
}

/// All but `protocol`, which needs a PACS that can do more than these. `protocols.rs` has one.
const CHECKS: [&str; 5] = ["store", "find", "move", "crash", "load"];

/// For when it doesn't matter which checks run. `find` and `move` make hundreds of
/// connections, and the system can run out of ports.
const FEW: [&str; 3] = ["store", "crash", "load"];

fn world(checks: usize) -> Arc<World> {
    Arc::new(World {
        dir: Dir::new(),
        checks,
        log: Mutex::default(),
        killed: Mutex::default(),
    })
}

fn parse(args: &[&str]) -> Result<Args, clap::Error> {
    let args = ["damsel-e2e"].iter().chain(args);
    super::parse(args.map(OsString::from))
}

/// These checks, with little to do in each.
fn small(names: &[&str]) -> (Vec<Single>, Options) {
    let args = ["--no-real-images", "all", "--rounds", "1"];
    let args = args
        .iter()
        .chain(&["--scanners", "2", "--images", "3", "--size", "129"]);
    let args = parse(&Vec::from_iter(args.copied())).unwrap();
    let Command::All(how) = args.command else {
        panic!("{args:?}")
    };
    let pacs = Pacs::profile(ALL[0]);
    let name = |it: &Single| check_name(&settings(it, &pacs, &args.options, &Private::new()));
    let mut commands = how.commands();
    commands.retain(|command| names.contains(&name(command)));
    assert_eq!(commands.len(), names.len());
    (commands, args.options)
}

fn run_all(pacss: &[(PacsName, Troubles)], names: &[&str], may_delete: bool) -> Ran {
    let world = world(names.len());
    let fakes = pacss.iter().map(|&(name, it)| Fake::new(name, it, &world));
    let fakes = Vec::from_iter(fakes);
    let (lines, progress) = (Buffer::default(), Buffer::default());
    let screen = Progress::new(lines.clone(), progress.clone(), false);
    let shown = PathBuf::from("shown.json");
    let run = Run::new(screen, world.path(), shown);
    let (commands, options) = small(names);
    let result = run.all(&fakes, &commands, may_delete, &options);
    let split = |buffer: Buffer| buffer.text().lines().map(str::to_owned).collect();
    let full_log = world.log.lock().unwrap().clone();
    let log = full_log.iter().map(|it| it.split_once(", ").unwrap().0);
    Ran {
        log: log.map(str::to_owned).collect(),
        full_log,
        lines: split(lines),
        progress: split(progress),
        results: Results::read(&world.path()).ok(),
        result,
    }
}

#[test]
fn checks_every_pacs() {
    let ran = run_all(&ALL.map(|name| (name, NO_TROUBLES)), &CHECKS, false);
    ran.result.as_ref().unwrap();
    // Every PACS is gone before the next one starts, and every check is saved at once.
    let expected = ALL.iter().zip([0, 5, 10]).flat_map(|(name, done)| {
        [
            format!("{name}: create with 0 images, {done} checks done"),
            // Only once, as a PACS may keep its connection to us.
            format!("{name}: listen, {} checks done", done + 2),
            format!("{name}: kill, {} checks done", done + 3),
            format!("{name}: delete, {} checks done", done + 5),
        ]
    });
    assert_eq!(ran.full_log, Vec::from_iter(expected));

    let results = ran.results.as_ref().unwrap();
    let names = Vec::from_iter(results.pacs.iter().map(|pacs| pacs.name));
    assert_eq!(names, ALL);
    for pacs in &results.pacs {
        assert_eq!(ran.passed(pacs.name), CHECKS);
        let setup = pacs.setup.as_ref().unwrap();
        let is_certain = true;
        let expected = Setup {
            is_certain,
            ..Setup::of(pacs.name)
        };
        assert_eq!(*setup, expected);
        assert!(pacs.implementation.is_some());
        // What it was asked to do.
        let listen = Private::new().text(&Pacs::profile(pacs.name).listen);
        let crash = Settings::Crash {
            rounds: 1,
            own_commands: false,
            listen: listen.clone(),
        };
        let load = Settings::Load {
            scanners: vec![2],
            images_per_scanner: 3,
            image_size: 129,
            listen,
        };
        assert_eq!(pacs.checks[3].settings, crash);
        assert_eq!(pacs.checks[4].settings, load);
        assert_eq!(pacs.checks[3].numbers.rounds.len(), 1);
        assert_eq!(pacs.checks[4].numbers.loads[0].images, 6);
        assert_eq!(pacs.checks[4].numbers.loads[0].image_bytes, 129 * 129 * 2);

        let said = ran.lines.iter();
        let said = said.filter_map(|line| line.strip_prefix(&format!("{}: ", pacs.name)));
        let said = Vec::from_iter(said);
        assert_eq!(
            said[..2],
            [
                "store: confirmed 75 of 75 images",
                "store: answered 75 queries"
            ]
        );
        let ends = said.iter().filter(|line| line.contains(": passed in "));
        let ends = Vec::from_iter(ends.map(|line| line.split(':').next().unwrap()));
        assert_eq!(ends, CHECKS);
    }
    assert!(ran.lines.iter().all(|line| !line.contains(" · ")));
    // The summary comes last.
    let after = ran
        .lines
        .iter()
        .rposition(|line| line.ends_with(" s"))
        .unwrap();
    let summary = [
        "",
        "          store   find    move    crash   load    protocol",
    ];
    assert_eq!(ran.lines[after + 1..][..2], summary);
    for (name, line) in ALL.iter().zip(&ran.lines[after + 3..]) {
        let passed = ["passed"; 5].join("  ");
        assert_eq!(*line, format!("{:8}  {passed}  not run", name.to_string()));
    }

    let steps = [
        "starting",
        "store",
        "find",
        "move",
        "crash · a few images first · 0 lost",
        "crash · round 1 of 1 · 0 lost",
        "crash · checking everything again · 0 lost",
        "load · a few images first · 0 lost",
        "load · 2 scanners · 0 lost",
        "load · checking everything again · 0 lost",
        "deleting",
    ];
    let steps = ALL
        .iter()
        .flat_map(|name| steps.map(|step| format!("{name} · {step}")));
    let end = "saved the results in shown.json".to_owned();
    assert_eq!(ran.progress, Vec::from_iter(steps.chain([end])));
}

#[test]
fn a_pacs_does_not_start() {
    let broken = Troubles {
        start_fails: true,
        ..NO_TROUBLES
    };
    let [first, second, third] = ALL;
    let pacss = [(first, NO_TROUBLES), (second, broken), (third, NO_TROUBLES)];
    let ran = run_all(&pacss, &FEW, false);
    assert!(
        matches!(ran.result, Err(Error::NotAllPassed { count: 3, total: 9 })),
        "{:?}",
        ran.result
    );
    assert_eq!(ran.passed(first), FEW);
    assert_eq!(ran.passed(third), FEW);
    let why = "docker could not start it: port is already allocated";
    assert_eq!(ran.why_not_run(second), why);
    let pacs = &ran.results.as_ref().unwrap().pacs[1];
    // Nothing ran.
    assert!(!pacs.setup.as_ref().unwrap().is_certain);
    let line = format!("orthanc: store, crash, load: could not run: {why}");
    assert!(ran.lines.contains(&line), "{:?}", ran.lines);
    // Docker can leave something there.
    assert!(
        ran.log.contains(&"orthanc: delete".to_owned()),
        "{:?}",
        ran.log
    );
}

/// The next check gets a PACS that the failure didn't touch.
#[test]
fn a_check_fails() {
    let loses = Troubles {
        faults: Faults {
            crash: |images: &mut Vec<Stored>| images.last_mut().unwrap().file = File::Gone,
            ..NO_FAULTS
        },
        ..NO_TROUBLES
    };
    let pacss = [
        (PacsName::Orthanc, loses),
        (PacsName::Dcmqrscp, NO_TROUBLES),
    ];
    let ran = run_all(&pacss, &FEW, false);
    assert!(
        matches!(ran.result, Err(Error::NotAllPassed { count: 1, total: 6 })),
        "{:?}",
        ran.result
    );
    let failed = ran.with(PacsName::Orthanc, |outcome| *outcome == Outcome::Failed);
    assert_eq!(failed, ["crash"]);
    assert_eq!(ran.passed(PacsName::Orthanc), ["store", "load"]);
    assert_eq!(ran.passed(PacsName::Dcmqrscp), FEW);
    assert_eq!(
        ran.log[..7],
        [
            "orthanc: create with 0 images",
            "orthanc: listen",
            "orthanc: kill",
            "orthanc: delete",
            "orthanc: create with 0 images",
            "orthanc: listen",
            "orthanc: delete",
        ]
    );
    let end = ran.lines.iter().find(|it| it.contains("crash: failed"));
    let problems = ran.checks(PacsName::Orthanc)[1].problems.len();
    let problems = format!(", problems: {problems}");
    assert!(end.unwrap().ends_with(&problems), "{end:?}");
}

/// A check that stops halfway with an error ends as well, and so does a panic.
#[test]
fn a_check_does_not_finish() {
    let breaks = Troubles {
        faults: Faults {
            store: |_, _| None,
            ..NO_FAULTS
        },
        ..NO_TROUBLES
    };
    let panics = Troubles {
        panics: true,
        ..NO_TROUBLES
    };
    let pacss = [(PacsName::Orthanc, breaks), (PacsName::Dcmqrscp, panics)];
    let ran = run_all(&pacss, &FEW, false);
    assert!(
        matches!(ran.result, Err(Error::NotAllPassed { count: 5, total: 6 })),
        "{:?}",
        ran.result
    );
    let why = ran.why_not_run(PacsName::Orthanc);
    assert!(why.contains("aborted the association"), "{why}");
    assert_eq!(ran.passed(PacsName::Dcmqrscp), ["store"]);
    for check in &ran.checks(PacsName::Dcmqrscp)[1..] {
        let Outcome::CouldNotRun { error } = &check.outcome else {
            panic!("{check:?}")
        };
        assert_eq!(error[0].to_string(), "the harness panicked: on purpose");
    }
    assert_eq!(ran.log.last().unwrap(), "dcmqrscp: delete");
}

/// Someone may still use it.
#[test]
fn a_pacs_is_there_already() {
    let there = Troubles {
        is_there: true,
        ..NO_TROUBLES
    };
    let pacss = [
        (PacsName::Orthanc, NO_TROUBLES),
        (PacsName::Dcmqrscp, there),
    ];
    let ran = run_all(&pacss, &FEW, false);
    let error = ran.result.unwrap_err();
    assert!(matches!(error, Error::AlreadyThere { .. }), "{error:?}");
    let error = error.to_string();
    assert!(
        error.starts_with("already there, running or not: dcmqrscp."),
        "{error}"
    );
    assert!(ran.log.is_empty(), "{:?}", ran.log);
    assert!(ran.results.is_none());

    let ran = run_all(&pacss[1..], &FEW, true);
    ran.result.unwrap();
    let expected = [
        "dcmqrscp: delete",
        "dcmqrscp: create with 0 images",
        "dcmqrscp: listen",
        "dcmqrscp: kill",
        "dcmqrscp: delete",
    ];
    assert_eq!(ran.log, expected);
}

/// While the run was busy with another one.
#[test]
fn a_pacs_appears_during_the_run() {
    let appears = Troubles {
        appears: true,
        ..NO_TROUBLES
    };
    let pacss = [
        (PacsName::Orthanc, appears),
        (PacsName::Dcmqrscp, NO_TROUBLES),
    ];
    let ran = run_all(&pacss, &FEW, false);
    let why = ran.why_not_run(PacsName::Orthanc);
    assert!(
        why.starts_with("already there, running or not: orthanc."),
        "{why}"
    );
    let touched = ran.log.iter().any(|what| what.starts_with("orthanc"));
    assert!(!touched, "{:?}", ran.log);
    assert_eq!(ran.passed(PacsName::Dcmqrscp), FEW);
}

#[test]
fn a_pacs_is_not_clean() {
    let keeps = Troubles {
        is_there: true,
        keeps_images: true,
        ..NO_TROUBLES
    };
    // It has no images yet, so only the second run finds some.
    let world = world(FEW.len());
    let fake = Fake::new(PacsName::Orthanc, keeps, &world);
    let (commands, options) = small(&FEW);
    let run = || {
        let screen = Progress::new(Buffer::default(), Buffer::default(), false);
        let run = Run::new(screen, world.path(), world.path());
        run.all(std::slice::from_ref(&fake), &commands, true, &options)
    };
    let error = run().unwrap_err();
    let Error::LeftBehind { ref source, .. } = error else {
        panic!("{error:?}")
    };
    assert!(matches!(**source, Error::StillThere { .. }), "{error:?}");
    world.log.lock().unwrap().clear();
    let error = run().unwrap_err();
    assert!(
        matches!(error, Error::NotAllPassed { count: 3, .. }),
        "{error:?}"
    );
    let log = world.log.lock().unwrap().join("\n");
    assert!(!log.contains("create"), "{log}");
}

/// The checks are fine, but the user has to know.
#[test]
fn a_pacs_is_not_deleted() {
    let stays = Troubles {
        delete_fails: true,
        ..NO_TROUBLES
    };
    let pacss = [
        (PacsName::Orthanc, stays),
        (PacsName::Dcmqrscp, NO_TROUBLES),
    ];
    let ran = run_all(&pacss, &FEW, false);
    assert!(
        matches!(ran.result, Err(Error::LeftBehind { .. })),
        "{:?}",
        ran.result
    );
    assert_eq!(ran.passed(PacsName::Orthanc), FEW);
    assert_eq!(ran.passed(PacsName::Dcmqrscp), FEW);
    let said = ran.progress.join("\n");
    assert!(
        said.contains("could not delete orthanc, so it may still be running"),
        "{said}"
    );
    assert!(said.contains("no answer"), "{said}");
}

/// The PACS dies during a check then, which says nothing about the PACS.
#[test]
fn stopped_halfway() {
    let world = world(FEW.len());
    let fakes = ALL.map(|name| Fake::new(name, NO_TROUBLES, &world));
    let (killed, is_killed) = mpsc::channel();
    *world.killed.lock().unwrap() = Some(killed);
    let (lines, progress) = (Buffer::default(), Buffer::default());
    let screen = Progress::new(lines.clone(), progress.clone(), false);
    let run = Arc::new(Run::new(screen, world.path(), PathBuf::from("shown.json")));
    let running = run.clone();
    thread::spawn(move || {
        let (commands, options) = small(&FEW);
        running.all(&fakes, &commands, false, &options)
    });
    is_killed.recv_timeout(Duration::from_secs(30)).unwrap();
    run.stop();
    let said = (lines.text(), progress.text());
    // Time for the check to notice, and to go on with the next one.
    thread::sleep(Duration::from_secs(3));

    assert_eq!((lines.text(), progress.text()), said);
    let end = "stopped, deleting dcm4chee\ndcm4chee · deleting\nthe results in shown.json show \
               which checks didn't end\n";
    assert!(said.1.ends_with(end), "{}", said.1);
    let log = world.log.lock().unwrap().clone();
    let expected = [
        "dcm4chee: create with 0 images, 0 checks done",
        "dcm4chee: listen, 1 checks done",
        "dcm4chee: kill, 1 checks done",
        "dcm4chee: delete, 1 checks done",
    ];
    assert_eq!(log, expected);
    let results = Results::read(&world.path()).unwrap();
    let checks = results.pacs.iter().flat_map(|pacs| &pacs.checks);
    let checks = Vec::from_iter(checks.map(is_unfinished));
    assert_eq!(checks, [vec![false; 1], vec![true; 8]].concat());
}

#[test]
fn only_takes_our_own() {
    for option in ["--addr", "--called-ae", "--calling-ae"] {
        let error = parse(&["--pacs", "orthanc", option, "127.0.0.1:4242", "all"]).unwrap_err();
        assert_eq!(error.kind(), clap::error::ErrorKind::ArgumentConflict);
        assert!(error.to_string().contains(option), "{error}");
        // A single check deletes nothing.
        parse(&["--pacs", "orthanc", option, "127.0.0.1:4242", "store"]).unwrap();
    }
}

#[test]
fn chooses_pacss() {
    let chosen = |args: &[&str]| Vec::from_iter(chosen(&parse(args).unwrap().pacs));
    assert_eq!(chosen(&["all"]), ALL);
    let two = [PacsName::Dcm4chee, PacsName::Dcmqrscp];
    for args in [
        ["--pacs", "dcmqrscp,dcm4chee", "all"],
        ["all", "--pacs", "dcmqrscp,dcm4chee,dcmqrscp"],
    ] {
        assert_eq!(chosen(&args), two);
    }
    // Other checks need exactly one.
    for args in [&["store"][..], &["--pacs", "dcmqrscp,dcm4chee", "store"]] {
        let error = parse(args).unwrap_err();
        assert_eq!(
            error.kind(),
            clap::error::ErrorKind::MissingRequiredArgument
        );
    }
}

#[test]
fn every_pacs_sends_to_a_port_of_its_own() {
    for name in ALL {
        let files = Setup::of(name).files;
        for other in ALL {
            let listen = Pacs::profile(other).listen;
            let (_, port) = listen.rsplit_once(':').unwrap();
            let sends_there = files.values().any(|file| file.contains(port));
            assert_eq!(sends_there, name == other, "{name}, {port}");
        }
    }
}

#[test]
fn listens_elsewhere_only_when_asked() {
    for name in ALL {
        let pacs = Pacs::profile(name);
        let listen = |args| parse(args).unwrap().options.listen(&pacs).to_owned();
        assert_eq!(listen(&["all"]), pacs.listen);
        assert_eq!(listen(&["--listen", "here:1", "all"]), "here:1");
    }
}

#[test]
fn deletes_old_data_only_when_asked() {
    for (args, expected) in [(&["all"][..], false), (&["all", "--delete-data"], true)] {
        let Command::All(how) = parse(args).unwrap().command else {
            unreachable!()
        };
        assert_eq!(how.delete_data, expected);
    }
}
