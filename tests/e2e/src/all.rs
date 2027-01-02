//! Runs every check on every PACS of `tests/e2e/other-pacs`, and starts and deletes the
//! PACSs for it.

use std::{
    any::Any,
    cell::RefCell,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    process,
    rc::Rc,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use clap::ValueEnum;
use signal_hook::{
    consts::{SIGHUP, SIGINT, SIGTERM},
    iterator::Signals,
};
use snafu::{ResultExt, ensure};

use crate::{
    Check, Crashes, Loads, Options, Single, check_name,
    color::{Colors, PLAIN, paint},
    control::{Compose, Deploy},
    default_path,
    error::{
        AlreadyThereSnafu, Error, LeftBehindSnafu, NotAllPassedSnafu, PanickedSnafu, SignalsSnafu,
        StillThereSnafu,
    },
    implementation,
    output::Output,
    pacs::{Pacs, PacsName},
    perform,
    private::{Private, Text},
    progress::{Now, Progress, describe},
    real_images,
    receive::Receiver,
    report,
    results::{self, Outcome, Results},
    settings,
    setup::Setup,
};

#[derive(Debug, clap::Args)]
pub struct Args {
    #[command(flatten)]
    crashes: Crashes,

    #[command(flatten)]
    loads: Loads,

    /// If a PACS of tests/e2e/other-pacs is there already, running or not, delete it with
    /// all of its images, instead of stopping here
    #[arg(long)]
    pub delete_data: bool,
}

/// Checks the PACSs with these names, or all PACSs if there are none.
pub fn execute(
    names: &[PacsName],
    args: &Args,
    options: &Options,
    path: Option<PathBuf>,
    colors: Colors,
) -> Result<(), Error> {
    let (path, shown_path) = match path {
        Some(path) => (path.clone(), path),
        None => default_path("all"),
    };
    let deploys: Vec<_> = chosen(names).map(Compose::new).collect();
    let run = Arc::new(Run::new(Progress::standard(colors), path, shown_path));
    let stopped = run.clone();
    let mut signals = Signals::new([SIGINT, SIGTERM, SIGHUP]).context(SignalsSnafu)?;
    thread::spawn(move || {
        signals.forever().next();
        stopped.stop();
        process::exit(130);
    });
    run.all(&deploys, &args.commands(), args.delete_data, options)
}

/// Each once, and always in the same order.
pub fn chosen(names: &[PacsName]) -> impl Iterator<Item = PacsName> {
    let all = PacsName::value_variants().iter().copied();
    all.filter(|name| names.is_empty() || names.contains(name))
}

pub struct Run<D> {
    path: PathBuf,
    shown_path: PathBuf,
    /// Locked for as long as a PACS is started or deleted, or the results are saved.
    state: Mutex<State<D>>,
    is_stopped: AtomicBool,
}

struct State<D> {
    progress: Progress,
    /// What this run has to delete.
    started: Option<D>,
}

impl<D: Deploy + Clone> Run<D> {
    pub fn new(progress: Progress, path: PathBuf, shown_path: PathBuf) -> Self {
        Self {
            path,
            shown_path,
            state: Mutex::new(State {
                progress,
                started: None,
            }),
            is_stopped: AtomicBool::new(false),
        }
    }

    /// Never returns once the run is stopped. What a check finds while its PACS is being
    /// deleted must not get into the results.
    fn lock(&self) -> MutexGuard<'_, State<D>> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if self.is_stopped.load(Ordering::SeqCst) {
            drop(state);
            loop {
                thread::park();
            }
        }
        state
    }

    /// Deletes the PACS that is running, for Ctrl-C. The process should end after this.
    pub fn stop(&self) {
        self.is_stopped.store(true, Ordering::SeqCst);
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.progress.leave();
        if let Some(deploy) = &state.started {
            let note = format!("stopped, deleting {}", deploy.pacs().name);
            state.progress.note(&note);
        }
        if let Err(error) = state.delete() {
            state.progress.error(&error);
        }
        state.progress.end();
        let path = self.shown_path.display();
        let note = format!("the results in {path} show which checks didn't end");
        state.progress.note(&note);
    }

    /// Runs the same checks on each PACS. `may_delete` is about what was there before.
    pub fn all(
        &self,
        deploys: &[D],
        commands: &[Single],
        may_delete: bool,
        options: &Options,
    ) -> Result<(), Error> {
        if !may_delete {
            // Before anything else, and not when it's their turn, which can take an hour.
            // If this fails, starting them says why.
            let there = deploys.iter().filter(|it| matches!(it.exists(), Ok(true)));
            let there = Vec::from_iter(there.map(|it| it.pacs().name.to_string()));
            let pacs = there.join(", ");
            ensure!(there.is_empty(), AlreadyThereSnafu { pacs });
        }
        let private = Private::new();
        let unfinished = |command, pacs: &Pacs| {
            let settings = settings(command, pacs, options, &private);
            results::Check::unfinished(settings, &private)
        };
        let planned = deploys.iter().map(|deploy| {
            let pacs = deploy.pacs();
            results::Pacs {
                name: pacs.name,
                addr: private.text(&pacs.addr),
                called_ae: private.text(&pacs.called_ae),
                calling_ae: private.text(&pacs.calling_ae),
                implementation: None,
                setup: Some(Setup::of(pacs.name)),
                checks: commands.iter().map(|it| unfinished(it, &pacs)).collect(),
            }
        });
        let mut results = Results::new(planned.collect());
        results.save(&self.path)?;
        if !options.no_real_images {
            // Downloads them before there is a progress line to write over. If this fails,
            // the checks say why.
            let _ = real_images::load();
        }

        let mut ended = Ok(());
        for (number, deploy) in deploys.iter().enumerate() {
            self.check_pacs(deploy, number, commands, may_delete, options, &mut results);
            let mut state = self.lock();
            let deleted = state.delete();
            if let Err(error) = &deleted {
                state.progress.error(error);
            }
            ended = ended.and(deleted);
        }
        let saved = self.save(&results);

        self.lock().progress.end();
        let say = |line: String| self.lock().progress.result(&line);
        say(String::new());
        report::sum_up(&results, &say);
        if saved.is_ok() {
            let note = format!("saved the results in {}", self.shown_path.display());
            self.lock().progress.note(&note);
        }
        let checks = || results.pacs.iter().flat_map(|pacs| &pacs.checks);
        let count = checks().filter(|check| !is_passed(check)).count();
        let total = checks().count();
        ensure!(count == 0, NotAllPassedSnafu { count, total });
        ended.and(saved)
    }

    /// The results have the checks already, as unfinished. This replaces each as it ends.
    fn check_pacs(
        &self,
        deploy: &D,
        number: usize,
        commands: &[Single],
        may_delete: bool,
        options: &Options,
        results: &mut Results,
    ) {
        let pacs = deploy.pacs();
        // For as long as the PACS runs, as it may keep its connection to us.
        let receiver = RefCell::new(None);
        let listen = || {
            let mut receiver = receiver.borrow_mut();
            if let Some(receiver) = &*receiver {
                return Ok(Rc::clone(receiver));
            }
            let new = Rc::new(deploy.listen(options.listen(&pacs))?);
            Ok(receiver.insert(new).clone())
        };
        let mut is_ready = false;
        for (index, command) in commands.iter().enumerate() {
            if !is_ready {
                receiver.take();
                let started = self.start(deploy, may_delete);
                let results_of_pacs = &mut results.pacs[number];
                if started.is_err() {
                    let left = &mut results_of_pacs.checks[index..];
                    self.could_not_start(&pacs, left, &started);
                    let _ = self.save(results);
                    return;
                }
                if let Some(setup) = &mut results_of_pacs.setup {
                    setup.is_certain = true;
                }
                if results_of_pacs.implementation.is_none() {
                    results_of_pacs.implementation = implementation(&pacs, &Private::new());
                }
            }
            let check = self.check(deploy, &pacs, command.clone(), options, listen);
            is_ready = is_passed(&check);
            results.pacs[number].checks[index] = check;
            // If this fails, it may work the next time.
            let _ = self.save(results);
        }
    }

    /// Starts the PACS without any data.
    fn start(&self, deploy: &D, may_delete: bool) -> Result<(), Error> {
        let pacs = deploy.pacs().name;
        let mut state = self.lock();
        state.progress.show(&[&pacs.to_string(), "starting"], "");
        if deploy.exists()? {
            let started = state.started.as_ref();
            let is_ours = started.is_some_and(|started| started.pacs().name == pacs);
            let pacs = pacs.to_string();
            ensure!(may_delete || is_ours, AlreadyThereSnafu { pacs });
            delete(deploy)?;
        }
        state.started = Some(deploy.clone());
        deploy.create()
    }

    fn could_not_start(
        &self,
        pacs: &Pacs,
        checks: &mut [results::Check],
        started: &Result<(), Error>,
    ) {
        let mut names = Vec::new();
        let mut why = String::new();
        for check in checks {
            let output = Output::new(pacs, &|_| {});
            *check = output.into_check(check.settings.clone(), started);
            names.push(check_name(&check.settings));
            why = outcome(check);
        }
        let names = names.join(", ");
        let line = format!("{}: {names}: {why}", pacs.name);
        self.lock().progress.result(&line);
    }

    fn check(
        &self,
        deploy: &D,
        pacs: &Pacs,
        command: Single,
        options: &Options,
        listen: impl Fn() -> Result<Rc<Receiver>, Error>,
    ) -> results::Check {
        let settings = settings(&command, pacs, options, &Private::new());
        let name = check_name(&settings);
        let heading = format!("{}: {name}", pacs.name);
        let say = |line: String| self.lock().progress.result(&line);
        let watch = |now: &Now| {
            let (step, counts) = describe(&settings, now);
            let step = [&pacs.name.to_string(), name, &step];
            self.lock().progress.show(&step, &counts);
        };
        if matches!(command, Single::KnownSet(_)) {
            // The others have steps, and say so at once.
            watch(&Now::default());
        }
        let mut output = Output::new(pacs, &say);
        output.heading.clone_from(&heading);
        output.watch = &watch;
        let perform = || perform(pacs, command, options, deploy, listen, &mut output);
        // What a PACS sends must not end the run for the others.
        let result = catch_unwind(AssertUnwindSafe(perform)).unwrap_or_else(|panic| {
            let message = message(&*panic);
            PanickedSnafu { message }.fail()
        });
        let check = output.into_check(settings.clone(), &result);
        say(format!("{heading}: {}", outcome(&check)));
        check
    }

    /// Says so if it fails.
    fn save(&self, results: &Results) -> Result<(), Error> {
        let mut state = self.lock();
        results.save(&self.path).inspect_err(|error| {
            state.progress.error(error);
        })
    }
}

impl<D: Deploy> State<D> {
    /// Deletes what this run started.
    fn delete(&mut self) -> Result<(), Error> {
        if let Some(deploy) = &self.started {
            let pacs = deploy.pacs().name;
            self.progress.show(&[&pacs.to_string(), "deleting"], "");
            delete(deploy).context(LeftBehindSnafu { pacs })?;
        }
        self.started = None;
        Ok(())
    }
}

fn delete(deploy: &impl Deploy) -> Result<(), Error> {
    deploy.delete()?;
    let pacs = deploy.pacs().name;
    ensure!(!deploy.exists()?, StillThereSnafu { pacs });
    Ok(())
}

impl Args {
    pub fn commands(&self) -> Vec<Single> {
        vec![
            Single::KnownSet(Check::Store),
            Single::KnownSet(Check::Find),
            Single::KnownSet(Check::Move),
            Single::Crash {
                crashes: self.crashes.clone(),
                kill: None,
                start: None,
            },
            Single::Load(self.loads.clone()),
            Single::Protocol,
        ]
    }
}

fn is_passed(check: &results::Check) -> bool {
    check.outcome == Outcome::Passed
}

/// For the terminal.
fn outcome(check: &results::Check) -> String {
    let (what, more) = match &check.outcome {
        Outcome::Passed => ("passed", format!(" in {:.0} s", check.seconds)),
        Outcome::Failed => {
            let problems = check.problems.len();
            let more = format!(" in {:.0} s, problems: {problems}", check.seconds);
            ("failed", more)
        }
        Outcome::CouldNotFinish { error } => ("could not finish", because(error)),
        Outcome::CouldNotRun { error } => ("could not run", because(error)),
    };
    let what = paint(report::Status::of(check).style(), what);
    format!("{what}{}", paint(PLAIN, &more))
}

fn because(error: &[Text]) -> String {
    let error = Vec::from_iter(error.iter().map(ToString::to_string));
    format!(": {}", error.join(": "))
}

fn message(panic: &(dyn Any + Send)) -> String {
    let text = panic.downcast_ref::<&str>().map(ToString::to_string);
    let text = text.or_else(|| panic.downcast_ref::<String>().cloned());
    text.unwrap_or_default()
}
