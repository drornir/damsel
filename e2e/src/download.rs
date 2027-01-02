//! The files listed in `real-images.txt`, downloaded once and kept in a cache.

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
};

use sha2::{Digest, Sha256};
use snafu::{OptionExt, ResultExt, ensure};
use uuid::Uuid;

use crate::error::{
    CacheSnafu, DownloadSnafu, Error, ListSnafu, NoCacheDirSnafu, RunCurlSnafu, WrongFileSnafu,
};

/// Also holds the credits, and explains itself.
pub const LIST: &str = include_str!("../real-images.txt");

#[derive(Debug)]
pub struct File<'a> {
    /// What it's an example of, such as "ct-jpeg-lossless".
    pub kind: &'a str,
    size: usize,
    sha256: &'a str,
    url: &'a str,
}

impl File<'_> {
    /// Its name in the cache, and in errors.
    pub fn name(&self) -> String {
        let (_, name) = self.url.rsplit_once('/').unwrap_or_default();
        format!("{}-{name}", self.kind)
    }

    /// What is wrong with the content, if anything.
    fn problem(&self, content: &[u8]) -> Option<String> {
        if content.len() != self.size {
            return Some(format!("{} bytes, not {}", content.len(), self.size));
        }
        let sha256: String = Sha256::digest(content)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        (sha256 != self.sha256).then(|| format!("SHA-256 {sha256}, not {}", self.sha256))
    }
}

pub fn parse(list: &str) -> Result<Vec<File<'_>>, Error> {
    let lines = (1_usize..).zip(list.lines());
    lines
        .filter(|(_, line)| !line.is_empty() && !line.starts_with('#'))
        .map(|(number, line)| {
            let file = match line.split(' ').collect::<Vec<_>>()[..] {
                [kind, size, sha256, url] => size.parse().ok().map(|size| File {
                    kind,
                    size,
                    sha256,
                    url,
                }),
                _ => None,
            };
            file.context(ListSnafu { number })
        })
        .collect()
}

pub fn cache_dir() -> Result<PathBuf, Error> {
    let cache = match env::var_os("XDG_CACHE_HOME").map(PathBuf::from) {
        Some(cache) if cache.is_absolute() => cache,
        _ => env::home_dir().context(NoCacheDirSnafu)?.join(".cache"),
    };
    Ok(cache.join("damsel/real-images"))
}

/// The content of every file, in the same order. Downloads what isn't in the cache, and
/// deletes what the cache has beyond that.
pub fn fetch(files: &[File], cache: &Path) -> Result<Vec<Vec<u8>>, Error> {
    fs::create_dir_all(cache).context(CacheSnafu { path: cache })?;
    for entry in fs::read_dir(cache).context(CacheSnafu { path: cache })? {
        let path = entry.context(CacheSnafu { path: cache })?.path();
        // Other files are downloads, maybe of another run.
        let is_image = path.extension().is_some_and(|extension| extension == "dcm");
        if is_image && !files.iter().any(|file| path.ends_with(file.name())) {
            remove(&path)?;
        }
    }
    files.iter().map(|file| fetch_one(file, cache)).collect()
}

fn fetch_one(file: &File, cache: &Path) -> Result<Vec<u8>, Error> {
    let name = file.name();
    let path = cache.join(&name);
    match fs::read(&path) {
        Ok(content) => match file.problem(&content) {
            None => return Ok(content),
            Some(problem) => {
                eprintln!("the cached copy of {name} is damaged: it has {problem}");
                remove(&path)?;
            }
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(source) => return Err(source).context(CacheSnafu { path }),
    }

    eprintln!("downloading {name} ({} bytes)", file.size);
    // Under another name until it's known to be right.
    let download = cache.join(format!("{}.part", Uuid::new_v4()));
    let content = download_to(file, &download).and_then(|()| {
        let content = fs::read(&download).context(CacheSnafu { path: &download })?;
        if let Some(problem) = file.problem(&content) {
            let url = file.url;
            return WrongFileSnafu { name, url, problem }.fail();
        }
        fs::rename(&download, &path).context(CacheSnafu { path })?;
        Ok(content)
    });
    if content.is_err() {
        // The first error is the one that matters.
        let _ = remove(&download);
    }
    content
}

/// Runs `curl`, because every TLS library for Rust is many times larger than all of
/// this, and brings licenses that `deny.toml` doesn't allow.
fn download_to(file: &File, path: &Path) -> Result<(), Error> {
    let url = file.url;
    let output = Command::new("curl")
        .args(["--fail", "--silent", "--show-error", "--retry", "3"])
        .args(["--connect-timeout", "30", "--max-time", "300"])
        .arg("--output")
        .arg(path)
        .arg(url)
        .output()
        .context(RunCurlSnafu { url })?;
    // Every retry adds a line to this.
    let reason = String::from_utf8_lossy(&output.stderr);
    ensure!(
        output.status.success(),
        DownloadSnafu {
            name: file.name(),
            url,
            reason: reason.lines().last().unwrap_or("curl does not say why"),
        }
    );
    Ok(())
}

fn remove(path: &Path) -> Result<(), Error> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(error).context(CacheSnafu { path })
        }
        _ => Ok(()),
    }
}
