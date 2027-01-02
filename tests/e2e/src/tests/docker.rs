//! Which commands docker gets. The program is a fake one that writes them down.

use std::{os::unix::fs::PermissionsExt, path::Path};

use super::*;
use control::{Control, Deploy};

const PACSS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/other-pacs");

struct Docker {
    dir: Dir,
}

impl Docker {
    /// Also runs `script`.
    fn new(script: &str) -> Self {
        let dir = Dir::new();
        let program = dir.0.join("docker");
        let log = dir.0.join("log");
        let script = format!("#!/bin/sh\necho \"$*\" >>'{}'\n{script}", log.display());
        fs::write(&program, script).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        Self { dir }
    }

    fn compose(&self, pacs: PacsName, dir: &Path) -> Compose {
        Compose::with(pacs, &self.dir.0.join("docker"), dir)
    }

    /// The commands since the last time.
    fn take(&self) -> Vec<String> {
        let log = self.dir.0.join("log");
        let commands = fs::read_to_string(&log).unwrap_or_default();
        let _ = fs::remove_file(log);
        commands.lines().map(str::to_owned).collect()
    }
}

/// With `COMPOSE_PROJECT_NAME`, docker would otherwise take a project that isn't ours.
#[test]
fn touches_only_our_projects() {
    let docker = Docker::new("");
    for name in ["dcm4chee", "orthanc", "dcmqrscp"] {
        let pacs = clap::ValueEnum::from_str(name, false).unwrap();
        let compose = docker.compose(pacs, Path::new(PACSS));
        compose.create().unwrap();
        compose.kill().unwrap();
        compose.start().unwrap();
        compose.delete().unwrap();
        let project = format!(
            "compose --progress quiet --project-name damsel-{name} --file \
             {PACSS}/{name}/compose.yaml"
        );
        let expected = [
            "up --detach --wait --build",
            "kill",
            "up --detach --wait",
            "down --volumes",
        ];
        let expected = expected.map(|command| format!("{project} {command}"));
        assert_eq!(docker.take(), expected);

        assert!(!compose.exists().unwrap());
        let label = format!("--quiet --filter label=com.docker.compose.project=damsel-{name}");
        let expected = [format!("ps --all {label}"), format!("volume ls {label}")];
        assert_eq!(docker.take(), expected);
    }
}

#[test]
fn finds_what_is_there() {
    // A container or only a volume, such as after `docker compose down`.
    for what in ["ps", "volume"] {
        let docker = Docker::new(&format!("[ $1 != {what} ] || echo 12ab"));
        let compose = docker.compose(PacsName::Orthanc, Path::new(PACSS));
        assert!(compose.exists().unwrap(), "{what}");
    }
}

/// Such a file could name a volume of another project.
#[test]
fn does_not_use_other_files() {
    let docker = Docker::new("");
    let dir = Dir::new();
    let (_, files) = setup::files(PacsName::Dcmqrscp);
    let ours = dir.0.join("dcmqrscp");
    fs::create_dir(&ours).unwrap();
    for (name, content) in files {
        fs::write(ours.join(name), content).unwrap();
    }
    let compose = docker.compose(PacsName::Dcmqrscp, &dir.0);
    compose.create().unwrap();
    compose.delete().unwrap();
    assert_eq!(docker.take().len(), 2);

    for (name, content) in files {
        let path = ours.join(name);
        fs::write(&path, format!("{content}\n")).unwrap();
        for result in [compose.create(), compose.delete()] {
            let error = result.unwrap_err();
            assert!(matches!(error, Error::OldBuild { .. }), "{error:?}");
        }
        fs::remove_file(&path).unwrap();
        for result in [compose.create(), compose.delete()] {
            let error = result.unwrap_err();
            assert!(matches!(error, Error::ReadSetup { .. }), "{error:?}");
        }
        fs::write(&path, content).unwrap();
    }
    assert!(docker.take().is_empty());
}

#[test]
fn says_why_docker_fails() {
    let docker = Docker::new("echo noise; echo 'port is taken ' >&2; exit 3");
    let compose = docker.compose(PacsName::Orthanc, Path::new(PACSS));
    for (result, doing) in [
        (compose.create(), "start"),
        (compose.kill(), "kill"),
        (compose.start(), "start"),
        (compose.delete(), "delete"),
        (compose.exists().map(drop), "look for"),
    ] {
        let expected = format!("docker could not {doing} damsel-orthanc: port is taken");
        assert_eq!(result.unwrap_err().to_string(), expected);
    }

    let docker = Docker::new("kill -9 $$");
    let compose = docker.compose(PacsName::Orthanc, Path::new(PACSS));
    let error = compose.kill().unwrap_err().to_string();
    assert!(error.contains("signal: 9"), "{error}");

    let compose = Compose::with(PacsName::Orthanc, Path::new("/no/docker"), Path::new(PACSS));
    let error = compose.exists().unwrap_err();
    assert!(matches!(error, Error::RunDocker { .. }), "{error:?}");
}
