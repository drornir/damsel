//! Keeps the names and IDs of patients out of all output, and who ran the harness and
//! where out of the results.

use std::{collections::BTreeSet, env, fmt, path::PathBuf};

use dicom_dictionary_std::tags;
use dicom_object::InMemDicomObject;
use serde::{Deserialize, Serialize};
use sysinfo::System;

use crate::charset::text;

/// Text that is safe to save. Only [`Private::text`] makes it, so that nothing gets into
/// the results without going through there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Text(String);

impl fmt::Display for Text {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub struct Private {
    /// What tells about the user, and what to say instead.
    machine: Vec<(String, &'static str)>,
    /// The names and IDs of the patients that we sent. Messages don't mention them, but a
    /// PACS could put one where another attribute belongs.
    patients: BTreeSet<String>,
    /// What we were given to run. It can have passwords in it.
    commands: Vec<String>,
}

impl Private {
    pub fn new() -> Self {
        let home = env::home_dir().filter(|home| home.parent().is_some());
        let user = home.as_ref().and_then(|home| home.file_name());
        let user = user.map(|user| user.to_string_lossy().into_owned());
        let host = System::host_name().ok().filter(|host| host != "localhost");
        let short_host = host.as_ref().and_then(|host| host.split('.').next());
        let short_host = short_host.map(str::to_owned);
        let path = |path: PathBuf| path.to_string_lossy().into_owned();
        // The longest first, as they can contain each other.
        let machine = [
            (Some(env!("CARGO_MANIFEST_DIR").to_owned()), "tests/e2e"),
            (home.clone().map(path), "~"),
            (host, "[host]"),
            (short_host, "[host]"),
            (user, "[user]"),
        ];
        let known = machine.into_iter();
        Self {
            machine: known
                .filter_map(|(value, instead)| Some((value?, instead)))
                .collect(),
            patients: BTreeSet::new(),
            commands: Vec::new(),
        }
    }

    pub fn add_patient(&mut self, image: &InMemDicomObject) {
        for tag in [tags::PATIENT_NAME, tags::PATIENT_ID] {
            let value = text(image, tag).unwrap_or_default();
            // A name can come in several scripts. Less than three characters can be
            // anything.
            let parts = value.split('=').filter(|part| part.chars().count() > 2);
            self.patients.extend(parts.map(str::to_owned));
        }
    }

    pub fn add_command(&mut self, command: &str) {
        // Errors have it in quotes.
        let quoted = format!("{command:?}");
        self.commands.push(quoted.trim_matches('"').to_owned());
    }

    pub fn without_patients(&self, text: &str) -> String {
        // Backwards, so that an ID comes before its own beginning.
        let patients = self.patients.iter().rev();
        patients.fold(text.to_owned(), |text, patient| {
            replace(&text, patient, "[patient]", |_, _| true)
        })
    }

    pub fn text(&self, text: &str) -> Text {
        // Otherwise a user called "al" would be found in "all".
        let is_word = |before: &str, after: &str| {
            !before.ends_with(char::is_alphanumeric) && !after.starts_with(char::is_alphanumeric)
        };
        let text = self.without_patients(text);
        let commands = self.commands.iter().filter(|command| !command.is_empty());
        let text = commands.fold(text, |text, command| {
            replace(&text, command, "[command]", |_, _| true)
        });
        let machine = self.machine.iter();
        Text(machine.fold(text, |text, (value, instead)| {
            replace(&text, value, instead, is_word)
        }))
    }
}

/// Replaces `value`, in capitals or not, where `is_it` says so about the text before and
/// after it.
fn replace(text: &str, value: &str, instead: &str, is_it: impl Fn(&str, &str) -> bool) -> String {
    let mut replaced = String::new();
    let mut done = 0;
    let lowercase = text.to_ascii_lowercase();
    for (start, found) in lowercase.match_indices(&value.to_ascii_lowercase()) {
        let end = start + found.len();
        if is_it(&text[..start], &text[end..]) {
            replaced += &text[done..start];
            replaced += instead;
            done = end;
        }
    }
    replaced + &text[done..]
}
