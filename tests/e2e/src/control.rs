//! Starts, kills and deletes PACSs.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use snafu::{ResultExt, ensure};

use crate::{
    error::{
        CommandFailedSnafu, DockerSnafu, Error, OldBuildSnafu, ReadSetupSnafu, RunCommandSnafu,
        RunDockerSnafu,
    },
    pacs::{Pacs, PacsName},
    receive::Receiver,
    setup,
};

pub trait Control: Sync {
    /// Returns once the PACS is dead.
    fn kill(&self) -> Result<(), Error>;

    /// May return before the PACS is ready.
    fn start(&self) -> Result<(), Error>;
}

/// A PACS that is there for the harness alone.
pub trait Deploy: Control {
    fn pacs(&self) -> Pacs;

    /// Whether anything of it is there, running or not, or only its data.
    fn exists(&self) -> Result<bool, Error>;

    /// Starts it without any data, if there is nothing of it. Returns once it's ready.
    fn create(&self) -> Result<(), Error>;

    /// Stops it, and deletes it with all of its data.
    fn delete(&self) -> Result<(), Error>;

    fn listen(&self, addr: &str) -> Result<Receiver, Error> {
        Receiver::listen(&self.pacs(), addr)
    }
}

/// Shell commands.
pub struct Commands {
    pub kill: String,
    pub start: String,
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

/// The PACS as it runs from `tests/e2e/other-pacs`.
#[derive(Clone)]
pub struct Compose {
    pacs: PacsName,
    /// The program.
    docker: PathBuf,
    /// `tests/e2e/other-pacs`.
    dir: PathBuf,
}

impl Compose {
    pub fn new(pacs: PacsName) -> Self {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/other-pacs");
        Self::with(pacs, Path::new("docker"), Path::new(dir))
    }

    pub fn with(pacs: PacsName, docker: &Path, dir: &Path) -> Self {
        Self {
            pacs,
            docker: docker.to_owned(),
            dir: dir.join(pacs.to_string()),
        }
    }

    fn project(&self) -> String {
        format!("damsel-{}", self.pacs)
    }

    /// Runs docker, and returns what it prints. `doing` is for the error.
    fn docker(&self, doing: &str, command: &mut Command) -> Result<String, Error> {
        let doing = format!("{doing} {}", self.project());
        let output = command
            .stdin(Stdio::null())
            .output()
            .context(RunDockerSnafu { doing: &doing })?;
        let said = String::from_utf8_lossy(&output.stderr);
        let reason = match said.trim() {
            // Such as after Ctrl-C.
            "" => output.status.to_string(),
            said => said.to_owned(),
        };
        ensure!(output.status.success(), DockerSnafu { doing, reason });
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    fn compose(&self, doing: &str, args: &[&str]) -> Result<(), Error> {
        let mut command = Command::new(&self.docker);
        command
            .args(["compose", "--progress", "quiet"])
            // The environment could name another project, and this counts for more.
            .args(["--project-name", &self.project(), "--file"])
            .arg(self.dir.join("compose.yaml"))
            .args(args);
        self.docker(doing, &mut command).map(drop)
    }

    /// Fails if the files in `tests/e2e/other-pacs` aren't those that the harness was built
    /// with. Others could delete what isn't ours, and run what the results don't tell.
    fn check_files(&self) -> Result<(), Error> {
        let (_, files) = setup::files(self.pacs);
        for (name, content) in files {
            let path = self.dir.join(name);
            let found = fs::read(&path).context(ReadSetupSnafu { path: &path })?;
            ensure!(found == content.as_bytes(), OldBuildSnafu { path });
        }
        Ok(())
    }
}

impl Control for Compose {
    /// Kills all of its containers, so the database as well.
    fn kill(&self) -> Result<(), Error> {
        self.compose("kill", &["kill"])
    }

    fn start(&self) -> Result<(), Error> {
        self.compose("start", &["up", "--detach", "--wait"])
    }
}

impl Deploy for Compose {
    fn pacs(&self) -> Pacs {
        Pacs::profile(self.pacs)
    }

    /// Whoever started it, from whichever copy of this repository.
    fn exists(&self) -> Result<bool, Error> {
        let label = format!("label=com.docker.compose.project={}", self.project());
        for args in [&["ps", "--all"][..], &["volume", "ls"]] {
            let mut command = Command::new(&self.docker);
            command.args(args).args(["--quiet", "--filter", &label]);
            if !self.docker("look for", &mut command)?.trim().is_empty() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn create(&self) -> Result<(), Error> {
        self.check_files()?;
        // There can be an image of an older Dockerfile.
        self.compose("start", &["up", "--detach", "--wait", "--build"])
    }

    fn delete(&self) -> Result<(), Error> {
        self.check_files()?;
        self.compose("delete", &["down", "--volumes"])
    }
}
