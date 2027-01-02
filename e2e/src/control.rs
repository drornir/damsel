//! Kills the PACS, and starts it again.

use std::process::{Command, Stdio};

use snafu::{ResultExt, ensure};

use crate::{
    error::{CommandFailedSnafu, Error, RunCommandSnafu},
    pacs::PacsName,
};

pub trait Control: Sync {
    /// Returns once the PACS is dead.
    fn kill(&self) -> Result<(), Error>;

    /// May return before the PACS is ready.
    fn start(&self) -> Result<(), Error>;
}

/// Shell commands.
pub struct Commands {
    pub kill: String,
    pub start: String,
}

impl Commands {
    /// For the PACS as it runs from `e2e/pacs`. Kills all of its containers, so the
    /// database as well.
    pub fn compose(pacs: PacsName) -> Self {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/pacs");
        let compose = format!("docker compose --progress quiet -f '{dir}/{pacs}/compose.yaml'");
        Self {
            kill: format!("{compose} kill"),
            start: format!("{compose} up -d --wait"),
        }
    }
}

impl Control for Commands {
    fn kill(&self) -> Result<(), Error> {
        run(&self.kill)
    }

    fn start(&self) -> Result<(), Error> {
        run(&self.start)
    }
}

/// What the command prints goes to our own output. Reading it here would wait for a PACS
/// that the command leaves running in the background.
fn run(command: &str) -> Result<(), Error> {
    let status = Command::new("sh")
        .args(["-c", command])
        .stdin(Stdio::null())
        .status()
        .context(RunCommandSnafu { command })?;
    ensure!(status.success(), CommandFailedSnafu { command, status });
    Ok(())
}
