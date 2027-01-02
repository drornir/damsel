//! Test harness that checks a running PACS from the outside.
//!
//! Every check sends images with C-STORE, and then looks at what the PACS makes of them.

#![expect(
    clippy::result_large_err,
    reason = "dicom-rs errors are large, but the first error ends the run"
)]

mod charset;
mod compare;
mod control;
mod crash;
mod dimse;
mod download;
mod error;
mod find;
mod known_set;
mod load;
mod output;
mod pacs;
mod private;
mod queries;
mod real_images;
mod receive;
mod report;
mod results;
mod retrieve;
mod scan;
mod setup;
mod store;
#[cfg(test)]
mod tests;

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};

use clap::{
    CommandFactory, FromArgMatches, Parser, Subcommand, error::ErrorKind, parser::ValueSource,
};
use jiff::Timestamp;
use uuid::Uuid;

use compare::{Difference, Problem};
use control::Commands;
use error::Error;
use known_set::KnownSet;
use output::Output;
use pacs::{Pacs, PacsName};
use private::Private;
use receive::Receiver;
use results::{Implementation, Results, Settings};
use setup::Setup;

/// How long to wait for the PACS at each step: to connect, to take more data, and to
/// send more data.
const TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });

/// What no check looks at, for the reports. What a check leaves out is in its own module.
const NOT_TESTED: &[&str] = &[
    "Anything but C-STORE, C-FIND and C-MOVE: no C-GET, storage commitment, worklists, DICOMweb \
     or web pages.",
    "Encrypted connections, and who may connect.",
    "Deleting or correcting what the PACS has.",
];

/// Check a running PACS from the outside.
///
/// Every run adds fake patients to the PACS, and doesn't remove them. The known set is a
/// few of them, with public real images that are downloaded on the first run.
#[derive(Debug, Parser)]
struct Args {
    /// Which PACS to check. Every check needs it
    #[arg(long)]
    pacs: Option<PacsName>,

    /// Where the PACS takes DICOM connections, as host:port, if not where e2e/pacs
    /// puts it
    #[arg(long)]
    addr: Option<String>,

    /// AE title of the PACS, if not as in e2e/pacs
    #[arg(long)]
    called_ae: Option<String>,

    /// AE title we introduce ourselves with [default: DAMSEL_E2E]
    #[arg(long)]
    calling_ae: Option<String>,

    /// Leave the real images out of the known set, to run offline or faster
    #[arg(long, global = true)]
    no_real_images: bool,

    /// Where we take the images that we ask the PACS to send back, as host:port. The
    /// PACSs in e2e/pacs send them to port 11190
    #[arg(long, default_value = "127.0.0.1:11190")]
    listen: String,

    /// File to save the results in as JSON. Replaces what is there [default: a new one in
    /// e2e/results]
    #[arg(long, global = true)]
    results: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    #[command(flatten)]
    KnownSet(Check),

    /// Kill the PACS while it takes images, start it again, and check that it has every
    /// image it confirmed. Repeat that, each time with the kill at another moment
    ///
    /// This ends the process, not the machine, so it doesn't show whether images would
    /// survive a power cut.
    Crash {
        /// How many times to kill the PACS. Every run goes through the same moments, so
        /// ask for more rounds to try others
        #[arg(long, default_value_t = crash::ROUNDS,
              value_parser = clap::value_parser!(u16).range(1..))]
        rounds: u16,

        /// Shell command that ends the PACS at once, such as `pkill -9 damsel`. By default,
        /// `docker compose kill` with the compose file in e2e/pacs
        #[arg(long, requires = "start")]
        kill: Option<String>,

        /// Shell command that starts the PACS again with the data it had, such as
        /// `damsel >>damsel.log 2>&1 &`. By default, `docker compose up -d --wait`
        #[arg(long, requires = "kill")]
        start: Option<String>,
    },
    /// Send CT-sized images from many scanners at once, and check that the PACS has every
    /// image it confirmed
    ///
    /// The speed depends on the machine, and no speed is wrong. Use a release build, as a
    /// debug build of the harness slows the senders down.
    Load {
        /// How many scanners send at once. Each number is a run of its own
        #[arg(long, value_delimiter = ',', default_value = "1,10,50",
              value_parser = clap::value_parser!(u16).range(1..))]
        scanners: Vec<u16>,

        /// How many images each scanner sends, of 0.5 MB each
        #[arg(long, default_value = "20", value_parser = clap::value_parser!(u16).range(1..))]
        images: u16,
    },
    /// Sum up the results that checks have saved, without running anything
    ///
    /// It succeeds whenever it can read the files, also if the PACS failed.
    Report(report::Args),
}

/// The checks that store the known set.
#[derive(Debug, Clone, Copy, PartialEq, Subcommand)]
enum Check {
    /// Store the known set, and check that C-FIND lists every image
    Store,
    /// Store the known set, and check that C-FIND returns exactly what was sent
    Find,
    /// Store the known set, and check that C-MOVE sends back exactly what was sent
    Move,
}

#[snafu::report]
fn main() -> Result<(), Error> {
    let args = parse(std::env::args_os()).unwrap_or_else(|error| error.exit());
    execute(args, &|line| println!("{line}"))
}

/// Checks what clap can't: that a check has a PACS, and that a report, which only reads
/// files, has nothing that is for a check.
fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Args, clap::Error> {
    let mut command = Args::command();
    let matches = command.try_get_matches_from_mut(args)?;
    let args = Args::from_arg_matches(&matches)?;
    let is_given =
        |id: &&clap::Id| matches.value_source(id.as_str()) == Some(ValueSource::CommandLine);
    let options = command.get_arguments().map(clap::Arg::get_id);
    let given = options
        .filter(|id| !["help", "version"].contains(&id.as_str()))
        .find(is_given);
    let is_report = matches!(args.command, Command::Report(_));
    let (kind, message) = match given {
        Some(id) if is_report => (
            ErrorKind::ArgumentConflict,
            format!(
                "--{} is for a check, not for a report",
                id.as_str().replace('_', "-")
            ),
        ),
        _ if !is_report && args.pacs.is_none() => (
            ErrorKind::MissingRequiredArgument,
            "a check needs to know which PACS to check: --pacs <PACS>".to_owned(),
        ),
        _ => return Ok(args),
    };
    Err(command.error(kind, message))
}

/// `say` gets every line of the output.
fn execute(args: Args, say: &dyn Fn(String)) -> Result<(), Error> {
    if let Command::Report(args) = &args.command {
        return report::run(args, say);
    }
    let mut pacs = Pacs::profile(args.pacs.expect("`parse` asks for it"));
    pacs.addr = args.addr.clone().unwrap_or(pacs.addr);
    pacs.called_ae = args.called_ae.clone().unwrap_or(pacs.called_ae);
    pacs.calling_ae = args.calling_ae.clone().unwrap_or(pacs.calling_ae);

    let private = Private::new();
    let settings = settings(&args, &private);
    let (path, shown_path) = match &args.results {
        Some(path) => (path.clone(), path.clone()),
        None => default_path(pacs.name, &settings),
    };
    let mut results = Results::new(vec![results::Pacs {
        name: pacs.name,
        addr: private.text(&pacs.addr),
        called_ae: private.text(&pacs.called_ae),
        calling_ae: private.text(&pacs.calling_ae),
        implementation: None,
        setup: known_setup(&pacs, &settings),
        checks: vec![results::Check::unfinished(settings.clone(), &private)],
    }]);
    // Before the check, which can take an hour, so that it isn't for nothing if the file
    // can't be written.
    results.save(&path)?;

    // If this fails, the check says why.
    if let Ok(identity) = dimse::identify(&pacs) {
        let text = |text: Option<String>| text.map(|text| private.text(&text));
        results.pacs[0].implementation = Some(Implementation {
            class_uid: text(identity.class_uid),
            version_name: text(identity.version_name),
        });
    }
    let mut output = Output::new(&pacs, say);
    let result = perform(&pacs, args, &mut output);
    results.pacs[0].checks = vec![output.into_check(settings, &result)];
    let saved = results.save(&path);
    if saved.is_ok() {
        eprintln!("saved the results in {}", shown_path.display());
    }
    match (result, saved) {
        (Err(error), Err(not_saved)) => {
            eprintln!("{}", snafu::Report::from_error(not_saved));
            Err(error)
        }
        (result, saved) => result.and(saved),
    }
}

/// How the PACS is set up, or `None` if it isn't where `e2e/pacs` puts it, as it can be
/// anything then.
fn known_setup(pacs: &Pacs, settings: &Settings) -> Option<Setup> {
    let ours = Pacs::profile(pacs.name);
    let has_own_commands = matches!(
        settings,
        Settings::Crash {
            own_commands: true,
            ..
        }
    );
    let is_ours = (&pacs.addr, &pacs.called_ae) == (&ours.addr, &ours.called_ae);
    (is_ours && !has_own_commands).then(|| Setup::of(pacs.name))
}

fn settings(args: &Args, private: &Private) -> Settings {
    let real_images = !args.no_real_images;
    let listen = private.text(&args.listen);
    match &args.command {
        Command::KnownSet(Check::Store) => Settings::Store { real_images },
        Command::KnownSet(Check::Find) => Settings::Find { real_images },
        Command::KnownSet(Check::Move) => Settings::Move {
            real_images,
            listen,
        },
        &Command::Crash {
            rounds, ref kill, ..
        } => Settings::Crash {
            rounds,
            own_commands: kill.is_some(),
            listen,
        },
        Command::Load { scanners, images } => Settings::Load {
            scanners: scanners.clone(),
            images_per_scanner: *images,
            listen,
        },
        Command::Report(_) => unreachable!("not a check"),
    }
}

/// A file that isn't there yet, and how to call it in the output, without the directories
/// of whoever runs this.
fn default_path(pacs: PacsName, settings: &Settings) -> (PathBuf, PathBuf) {
    let check = match settings {
        Settings::Store { .. } => "store",
        Settings::Find { .. } => "find",
        Settings::Move { .. } => "move",
        Settings::Crash { .. } => "crash",
        Settings::Load { .. } => "load",
    };
    let time = Timestamp::now().strftime("%Y%m%dT%H%M%SZ");
    let random = &Uuid::new_v4().simple().to_string()[..4];
    let name = format!("results/{time}-{pacs}-{check}-{random}.json");
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    (dir.join(&name), Path::new("e2e").join(name))
}

fn perform(pacs: &Pacs, args: Args, output: &mut Output) -> Result<(), Error> {
    // First in every check, so that nothing is stored if the port is taken.
    let listen = || Receiver::listen(pacs, &args.listen);
    match args.command {
        Command::KnownSet(check) => {
            let receiver = match check {
                Check::Move => Some(listen()?),
                Check::Store | Check::Find => None,
            };
            let mut set = KnownSet::new();
            if !args.no_real_images {
                set.add_real(real_images::load()?);
            }
            run(pacs, check, receiver.as_ref(), set, output)
        }
        Command::Crash {
            rounds,
            kill,
            start,
        } => {
            let commands = match (kill, start) {
                (Some(kill), Some(start)) => {
                    output.private.add_command(&kill);
                    output.private.add_command(&start);
                    Commands { kill, start }
                }
                _ => Commands::compose(pacs.name),
            };
            crash::run(pacs, &listen()?, &commands, rounds.into(), output)
        }
        Command::Load { scanners, images } => {
            let numbers: Vec<_> = scanners.into_iter().map(usize::from).collect();
            load::run(pacs, &listen()?, &numbers, images.into(), output)
        }
        Command::Report(_) => unreachable!("not a check"),
    }
}

/// Stores the set, and checks what the PACS makes of it.
fn run(
    pacs: &Pacs,
    check: Check,
    receiver: Option<&Receiver>,
    mut set: KnownSet,
    output: &mut Output,
) -> Result<(), Error> {
    for image in &set.images {
        output.private.add_patient(&image.dataset);
    }
    let stored = store::store(pacs, &mut set.images);
    let replies = set.images.iter().filter_map(|image| image.reply);
    output.sent(set.images.len(), replies);
    for image in &set.images {
        match image.reply {
            Some(status) if store::is_warning(status) => output.warned(image, status),
            Some(status) if status != 0 => {
                output.wrong(vec![Difference::refused(image, status, false)]);
            }
            _ => {}
        }
    }
    for (what, count) in store::turned_down(&set.images) {
        output.not_accepted(&what, count);
    }
    let confirmed = || set.images.iter().filter(|image| image.is_confirmed());
    output.say(&format!(
        "confirmed {} of {} images",
        confirmed().count(),
        set.images.len()
    ));
    stored?;
    if confirmed().next().is_none() {
        let message = "stored nothing, so there is nothing to check";
        let problem = Problem::NothingConfirmed { message };
        output.wrong(vec![Difference::storing_all(problem)]);
    }

    let queries = match check {
        Check::Store => queries::presence(confirmed()),
        Check::Find => queries::all(&set),
        Check::Move => queries::moves(confirmed()),
    };
    let mut report = |finding| output.found(finding);
    match receiver {
        Some(receiver) => {
            retrieve::check(pacs, receiver, &queries, confirmed(), &mut report)?;
            let decompressed = output.decompressed();
            if decompressed > 0 {
                output.say(&format!(
                    "decompressed {decompressed} images, so their pixels were not compared"
                ));
            }
        }
        None => compare::check(pacs, &queries, confirmed(), &mut report)?,
    }
    output.say(&format!("answered {} queries", queries.len()));
    output.finish()
}
