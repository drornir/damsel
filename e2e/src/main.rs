//! Test harness that checks a running PACS from the outside.
//!
//! Every check sends a known set of images with C-STORE, and then looks at what the
//! PACS makes of them.

#![expect(
    clippy::result_large_err,
    reason = "dicom-rs errors are large, but the first error ends the run"
)]

mod charset;
mod compare;
mod dimse;
mod download;
mod error;
mod find;
mod known_set;
mod pacs;
mod queries;
mod real_images;
mod receive;
mod retrieve;
mod store;
#[cfg(test)]
mod tests;

use std::time::Duration;

use clap::{Parser, Subcommand};
use snafu::ensure;

use compare::Difference;
use error::{DifferencesSnafu, Error};
use known_set::KnownSet;
use pacs::{Pacs, PacsName};
use receive::Receiver;

/// How long to wait for the PACS at each step: to connect, to take more data, and to
/// send more data.
const TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 30 });

/// Check a running PACS from the outside.
///
/// Every run adds the known set to the PACS, a few patients, and doesn't remove them.
/// Its real images are public, and are downloaded on the first run.
#[derive(Debug, Parser)]
struct Args {
    /// Which PACS to check
    #[arg(long)]
    pacs: PacsName,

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

    /// Leave out the real images, to run offline or faster
    #[arg(long, global = true)]
    no_real_images: bool,

    /// Where we take the images that we ask the PACS to send back, as host:port. The
    /// PACSs in e2e/pacs send them to port 11190
    #[arg(long, default_value = "127.0.0.1:11190")]
    listen: String,

    #[command(subcommand)]
    check: Check,
}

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
    let args = Args::parse();
    let mut pacs = Pacs::profile(args.pacs);
    pacs.addr = args.addr.unwrap_or(pacs.addr);
    pacs.called_ae = args.called_ae.unwrap_or(pacs.called_ae);
    pacs.calling_ae = args.calling_ae.unwrap_or(pacs.calling_ae);

    // First, so that nothing is stored if the port is taken.
    let receiver = match args.check {
        Check::Move => Some(Receiver::listen(&pacs, &args.listen)?),
        Check::Store | Check::Find => None,
    };

    let mut set = KnownSet::new();
    if !args.no_real_images {
        set.add_real(real_images::load()?);
    }
    run(&pacs, args.check, receiver.as_ref(), set, |line| {
        println!("{line}");
    })
}

/// Stores the set, and checks what the PACS makes of it. `say` gets every line of the
/// output.
fn run(
    pacs: &Pacs,
    check: Check,
    receiver: Option<&Receiver>,
    mut set: KnownSet,
    say: impl Fn(String),
) -> Result<(), Error> {
    let say = |what: String| say(format!("{}: {what}", pacs.name));
    let mut count = 0_usize;
    let mut wrong = |what: String| {
        say(what);
        count += 1;
    };

    let stored = store::store(pacs, &mut set.images);
    for image in &set.images {
        match image.reply {
            Some(status) if store::is_warning(status) => {
                say(format!("stored {image} with warning 0x{status:04X}"));
            }
            Some(status) if status != 0 => {
                wrong(format!("refused {image} with status 0x{status:04X}"));
            }
            _ => {}
        }
    }
    for (what, count) in store::turned_down(&set.images) {
        say(format!("does not accept {what}: {count} not sent"));
    }
    let confirmed = || set.images.iter().filter(|image| image.is_confirmed());
    say(format!(
        "confirmed {} of {} images",
        confirmed().count(),
        set.images.len()
    ));
    stored?;
    if confirmed().next().is_none() {
        wrong("stored nothing, so there is nothing to check".to_owned());
    }

    let queries = match check {
        Check::Store => queries::presence(confirmed()),
        Check::Find => queries::all(&set),
        Check::Move => queries::moves(confirmed()),
    };
    let mut report = |difference: Difference| wrong(difference.to_string());
    match receiver {
        Some(receiver) => {
            let decompressed = retrieve::check(pacs, receiver, &queries, confirmed(), &mut report)?;
            if decompressed > 0 {
                say(format!(
                    "decompressed {decompressed} images, so their pixels were not compared"
                ));
            }
        }
        None => compare::check(pacs, &queries, confirmed(), &mut report)?,
    }
    say(format!("answered {} queries", queries.len()));
    ensure!(
        count == 0,
        DifferencesSnafu {
            pacs: pacs.name,
            count
        }
    );
    Ok(())
}
