//! Test harness that checks a running PACS from the outside.
//!
//! Every check sends images with C-STORE, and then looks at what the PACS makes of them.

#![expect(
    clippy::result_large_err,
    reason = "dicom-rs errors are large, but the first error ends the run"
)]

mod all;
mod charset;
mod color;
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
mod pixels;
mod private;
mod progress;
mod protocol;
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
    env,
    ffi::OsString,
    io::Write,
    panic,
    path::{Path, PathBuf},
    process::ExitCode,
    rc::Rc,
    time::Duration,
};

use clap::{
    ColorChoice, CommandFactory, FromArgMatches, Parser, Subcommand, ValueEnum, error::ErrorKind,
    parser::ValueSource,
};
use jiff::Timestamp;
use uuid::Uuid;

use color::{BAD, Colors, paint};
use compare::{Difference, Problem};
use control::{Commands, Compose, Control};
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
/// Every check adds fake patients to the PACS, and only `all` removes them. The known set is
/// a few of them, with public real images that are downloaded on the first run.
#[derive(Debug, Parser)]
struct Args {
    /// Which PACS to check. Every check needs it. `all` takes several, as in
    /// `orthanc,dcmqrscp`, and has all of them as the default
    #[arg(long, global = true, value_delimiter = ',')]
    pacs: Vec<PacsName>,

    /// Where the PACS takes DICOM connections, as host:port, if not where tests/e2e/other-pacs
    /// puts it
    #[arg(long)]
    addr: Option<String>,

    /// AE title of the PACS, if not as in tests/e2e/other-pacs
    #[arg(long)]
    called_ae: Option<String>,

    /// AE title we introduce ourselves with [default: DAMSEL_E2E]
    #[arg(long)]
    calling_ae: Option<String>,

    #[command(flatten)]
    options: Options,

    /// File to save the results in as JSON. Replaces what is there [default: a new one in
    /// tests/e2e/results]
    #[arg(long, global = true)]
    results: Option<PathBuf>,

    /// Whether to color the output. `auto` does on a terminal, unless the environment has
    /// NO_COLOR or TERM=dumb. CLICOLOR_FORCE makes it do so everywhere
    #[arg(long, global = true, value_name = "WHEN", default_value = "auto")]
    color: ColorChoice,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, clap::Args)]
struct Options {
    /// Leave the real images out of the known set, to run offline or faster
    #[arg(long, global = true)]
    no_real_images: bool,

    /// Where we take the images that we ask the PACS to send back, as host:port, if not where
    /// tests/e2e/other-pacs has it send them
    #[arg(long)]
    listen: Option<String>,
}

impl Options {
    fn listen<'a>(&'a self, pacs: &'a Pacs) -> &'a str {
        self.listen.as_deref().unwrap_or(&pacs.listen)
    }
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Start each PACS of tests/e2e/other-pacs without any data, run every check on it, and
    /// delete it
    ///
    /// Needs Docker. Each PACS is deleted at the end WITH ALL OF ITS IMAGES, also if a check
    /// fails or you press Ctrl-C. Only the Docker Compose projects damsel-dcm4chee,
    /// damsel-orthanc and damsel-dcmqrscp are ever deleted. If one of them is there when this
    /// starts, nothing runs and nothing is deleted, unless you add --delete-data.
    ///
    /// A PACS that fails or doesn't start doesn't stop the others. The checks share a PACS
    /// for as long as they pass. After one that didn't pass, the next gets a new PACS, so
    /// that one failure doesn't cause another.
    All(all::Args),

    #[command(flatten)]
    Single(Single),

    /// Sum up the results that checks have saved, without running anything
    ///
    /// It succeeds whenever it can read the files, also if the PACS failed.
    Report(report::Args),
}

/// A single check.
#[derive(Debug, Clone, Subcommand)]
enum Single {
    #[command(flatten)]
    KnownSet(Check),

    /// Try what the network protocol allows and what it forbids, byte by byte, and check how
    /// the PACS takes it, and every byte that it sends
    ///
    /// Each case names the requirements of docs/dev/dimse that it is about.
    Protocol,

    /// Kill the PACS while it takes images, start it again, and check that it has every
    /// image it confirmed. Repeat that, each time with the kill at another moment
    ///
    /// This ends the process, not the machine, so it doesn't show whether images would
    /// survive a power cut.
    Crash {
        #[command(flatten)]
        crashes: Crashes,

        /// Shell command that ends the PACS at once, such as `pkill -9 damsel`. By default,
        /// `docker compose kill` with the compose file in tests/e2e/other-pacs
        #[arg(long, requires = "start")]
        kill: Option<String>,

        /// Shell command that starts the PACS again with the data it had, such as
        /// `damsel >>damsel.log 2>&1 &`. By default, `docker compose up -d --wait`
        #[arg(long, requires = "kill")]
        start: Option<String>,
    },
    /// Send images from many scanners at once, and check that the PACS has every
    /// image it confirmed
    ///
    /// The speed depends on the machine, and no speed is wrong. Use a release build, as a
    /// debug build of the harness slows the senders down.
    Load(Loads),
}

// Not doc comments, as clap would show those as the help of the command.
#[derive(Debug, Clone, clap::Args)]
struct Crashes {
    /// How many times to kill the PACS. Every run goes through the same moments, so
    /// ask for more rounds to try others
    #[arg(long, default_value_t = crash::ROUNDS, value_parser = clap::value_parser!(u16).range(1..))]
    rounds: u16,
}

#[derive(Debug, Clone, clap::Args)]
struct Loads {
    /// How many scanners send at once. Each number is a run of its own
    #[arg(long, value_delimiter = ',', default_value = "1,10,50",
          value_parser = clap::value_parser!(u16).range(1..))]
    scanners: Vec<u16>,

    /// How many images each scanner sends
    #[arg(long, default_value = "20", value_parser = clap::value_parser!(u16).range(1..))]
    images: u16,

    /// Width and height of the images in pixels, of 2 bytes each. 512 makes 0.5 MB, as in
    /// most CT images, 4096 makes 34 MB, as in a mammogram, and 16384 makes 0.5 GB. Send
    /// fewer of those, such as `--scanners 1,4 --images 5`, as the PACS has to keep them all
    #[arg(long, default_value_t = scan::SIZE, value_parser = clap::value_parser!(u16).range(1..))]
    size: u16,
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

fn main() -> ExitCode {
    let args = Vec::from_iter(env::args_os());
    let colors = Colors::new(asked_color(&args));
    panic::set_hook(Box::new(move |panic| {
        let _ = writeln!(colors.stderr(), "{}", color::describe_panic(panic));
    }));
    let args = match parse(args) {
        Ok(args) => args,
        // Also if it asks for help.
        Err(error) => {
            let text = error.render().ansi().to_string();
            let _ = match error.use_stderr() {
                true => write!(colors.stderr(), "{text}"),
                false => write!(colors.stdout(), "{text}"),
            };
            return ExitCode::from(u8::try_from(error.exit_code()).unwrap_or(1));
        }
    };
    let say = |line| writeln!(colors.stdout(), "{line}").expect("the output should take a line");
    match execute(args, &say) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let error = format!("Error: {}", snafu::Report::from_error(error));
            let _ = writeln!(colors.stderr(), "{}", paint(BAD, &error));
            ExitCode::FAILURE
        }
    }
}

/// What `--color` says, also if the rest of the command line makes no sense.
fn asked_color(args: &[OsString]) -> ColorChoice {
    let args = Vec::from_iter(args.iter().filter_map(|arg| arg.to_str()));
    let value = |index: usize| match args[index] {
        "--color" => args.get(index + 1).copied(),
        arg => arg.strip_prefix("--color="),
    };
    let value = (0..args.len()).find_map(value);
    let choice = value.and_then(|value| ColorChoice::from_str(value, false).ok());
    choice.unwrap_or_default()
}

/// Checks what clap can't: that a check has a PACS, and that no option is given that is for
/// something else.
fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Args, clap::Error> {
    let mut command = Args::command();
    let matches = command.try_get_matches_from_mut(args)?;
    let args = Args::from_arg_matches(&matches)?;
    let is_given = |id: &str| matches.value_source(id) == Some(ValueSource::CommandLine);
    let (is_refused, why): (fn(&str) -> bool, _) = match args.command {
        Command::All(_) => (
            |id| ["addr", "called_ae", "calling_ae"].contains(&id),
            "can't be used with `all`, which deletes the PACSs it checks, so it only takes those \
             in tests/e2e/other-pacs",
        ),
        Command::Single(_) => (|_| false, ""),
        // It only reads files.
        Command::Report(_) => (
            |id| !["help", "version", "color"].contains(&id),
            "is for a check, not for a report",
        ),
    };
    let refused = command
        .get_arguments()
        .map(|option| option.get_id().to_string())
        .find(|id| is_refused(id) && is_given(id));
    let (kind, message) = match (refused, &args.command) {
        (Some(id), _) => (
            ErrorKind::ArgumentConflict,
            format!("--{} {why}", id.replace('_', "-")),
        ),
        (None, Command::Single(_)) if args.pacs.len() != 1 => (
            ErrorKind::MissingRequiredArgument,
            "a check needs to know which PACS to check: --pacs <PACS>. Only `all` takes several"
                .to_owned(),
        ),
        _ => return Ok(args),
    };
    Err(command.error(kind, message))
}

/// `say` gets every line of the output, except for `all`. They have our color codes.
fn execute(args: Args, say: &dyn Fn(String)) -> Result<(), Error> {
    let colors = Colors::new(args.color);
    let command = match args.command {
        Command::All(how) => {
            return all::execute(&args.pacs, &how, &args.options, args.results, colors);
        }
        Command::Single(command) => command,
        Command::Report(args) => return report::run(&args, say),
    };
    let mut pacs = Pacs::profile(args.pacs[0]);
    pacs.addr = args.addr.clone().unwrap_or(pacs.addr);
    pacs.called_ae = args.called_ae.clone().unwrap_or(pacs.called_ae);
    pacs.calling_ae = args.calling_ae.clone().unwrap_or(pacs.calling_ae);

    let private = Private::new();
    let settings = settings(&command, &pacs, &args.options, &private);
    let (path, shown_path) = match &args.results {
        Some(path) => (path.clone(), path.clone()),
        None => default_path(&format!("{}-{}", pacs.name, check_name(&settings))),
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
    results.pacs[0].implementation = implementation(&pacs, &private);
    let mut output = Output::new(&pacs, say);
    let listen = || Receiver::listen(&pacs, args.options.listen(&pacs)).map(Rc::new);
    let control = Compose::new(pacs.name);
    let result = perform(&pacs, command, &args.options, &control, listen, &mut output);
    results.pacs[0].checks = vec![output.into_check(settings, &result)];
    let saved = results.save(&path);
    if saved.is_ok() {
        eprintln!("saved the results in {}", shown_path.display());
    }
    match (result, saved) {
        (Err(error), Err(not_saved)) => {
            let not_saved = snafu::Report::from_error(not_saved).to_string();
            let _ = writeln!(colors.stderr(), "{}", paint(BAD, &not_saved));
            Err(error)
        }
        (result, saved) => result.and(saved),
    }
}

/// What the PACS says about itself, if it says anything.
fn implementation(pacs: &Pacs, private: &Private) -> Option<Implementation> {
    let identity = dimse::identify(pacs).ok()?;
    let text = |text: Option<String>| text.map(|text| private.text(&text));
    Some(Implementation {
        class_uid: text(identity.class_uid),
        version_name: text(identity.version_name),
    })
}

/// How the PACS is set up, or `None` if it isn't where `tests/e2e/other-pacs` puts it, as it
/// can be anything then.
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

fn settings(command: &Single, pacs: &Pacs, options: &Options, private: &Private) -> Settings {
    let real_images = !options.no_real_images;
    let listen = private.text(options.listen(pacs));
    match command {
        Single::KnownSet(Check::Store) => Settings::Store { real_images },
        Single::KnownSet(Check::Find) => Settings::Find { real_images },
        Single::KnownSet(Check::Move) => Settings::Move {
            real_images,
            listen,
        },
        Single::Protocol => Settings::Protocol { listen },
        Single::Crash { crashes, kill, .. } => Settings::Crash {
            rounds: crashes.rounds,
            own_commands: kill.is_some(),
            listen,
        },
        Single::Load(Loads {
            scanners,
            images,
            size,
        }) => Settings::Load {
            scanners: scanners.clone(),
            images_per_scanner: *images,
            image_size: *size,
            listen,
        },
    }
}

fn check_name(settings: &Settings) -> &'static str {
    match settings {
        Settings::Store { .. } => "store",
        Settings::Find { .. } => "find",
        Settings::Move { .. } => "move",
        Settings::Protocol { .. } => "protocol",
        Settings::Crash { .. } => "crash",
        Settings::Load { .. } => "load",
    }
}

/// A file that isn't there yet, and how to call it in the output, without the directories
/// of whoever runs this.
fn default_path(run: &str) -> (PathBuf, PathBuf) {
    let time = Timestamp::now().strftime("%Y%m%dT%H%M%SZ");
    let random = &Uuid::new_v4().simple().to_string()[..4];
    let name = format!("results/{time}-{run}-{random}.json");
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    (dir.join(&name), Path::new("tests/e2e").join(name))
}

/// `control` kills and starts the PACS, if the command doesn't say how. Every check calls
/// `listen` first, so that nothing is stored if the port is taken.
fn perform(
    pacs: &Pacs,
    command: Single,
    options: &Options,
    control: &impl Control,
    listen: impl Fn() -> Result<Rc<Receiver>, Error>,
    output: &mut Output,
) -> Result<(), Error> {
    match command {
        Single::KnownSet(check) => {
            let receiver = match check {
                Check::Move => Some(listen()?),
                Check::Store | Check::Find => None,
            };
            let mut set = KnownSet::new();
            if !options.no_real_images {
                set.add_real(real_images::load()?);
            }
            run(pacs, check, receiver.as_deref(), set, output)
        }
        Single::Protocol => protocol::check(pacs, &*listen()?, output),
        Single::Crash {
            crashes: Crashes { rounds },
            kill,
            start,
        } => match (kill, start) {
            (Some(kill), Some(start)) => {
                output.private.add_command(&kill);
                output.private.add_command(&start);
                let commands = Commands { kill, start };
                crash::run(pacs, &*listen()?, &commands, rounds.into(), output)
            }
            _ => crash::run(pacs, &*listen()?, control, rounds.into(), output),
        },
        Single::Load(Loads {
            scanners,
            images,
            size,
        }) => {
            let numbers: Vec<_> = scanners.into_iter().map(usize::from).collect();
            load::run(pacs, &*listen()?, &numbers, images.into(), size, output)
        }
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
            let not_compared = output.not_compared();
            if not_compared > 0 {
                output.say(&format!(
                    "could not compare the pixels of {}, which came back in another format",
                    report::count(not_compared, "image")
                ));
            }
        }
        None => compare::check(pacs, &queries, confirmed(), &mut report)?,
    }
    output.say(&format!("answered {} queries", queries.len()));
    output.finish()
}
