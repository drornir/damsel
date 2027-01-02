//! What the long checks say along the way.

use std::collections::BTreeMap;

use snafu::ensure;

use crate::{
    error::{DifferencesSnafu, Error},
    pacs::Pacs,
};

/// Passes on every line, and counts what is wrong.
pub struct Output<'a> {
    pacs: &'a Pacs,
    /// Gets each line.
    say: &'a dyn Fn(String),
    /// What the next lines are about, such as "10 scanners: ".
    about: String,
    wrong: usize,
}

impl<'a> Output<'a> {
    pub fn new(pacs: &'a Pacs, say: &'a dyn Fn(String)) -> Self {
        Self {
            pacs,
            say,
            about: String::new(),
            wrong: 0,
        }
    }

    pub fn about(&mut self, about: &str) {
        self.about = about.to_owned();
    }

    pub fn say(&self, what: &str) {
        (self.say)(format!("{}: {}{what}", self.pacs.name, self.about));
    }

    /// Says what is wrong. Messages that only differ in their numbers and quoted values,
    /// such as UIDs, share a line.
    pub fn wrong(&mut self, messages: Vec<String>) {
        self.wrong += messages.len();
        let mut groups = BTreeMap::<String, (usize, String)>::new();
        for message in messages {
            groups.entry(kind(&message)).or_insert((0, message)).0 += 1;
        }
        for (times, message) in groups.into_values() {
            match times {
                1 => self.say(&message),
                _ => self.say(&format!("{times} times, such as: {message}")),
            }
        }
    }

    /// Fails if anything was wrong.
    pub fn finish(self) -> Result<(), Error> {
        ensure!(
            self.wrong == 0,
            DifferencesSnafu {
                pacs: self.pacs.name,
                count: self.wrong
            }
        );
        Ok(())
    }
}

/// The message without what is different each time.
fn kind(message: &str) -> String {
    let unquoted = Vec::from_iter(message.split('"').step_by(2)).join("\"");
    let words = unquoted.split(' ').map(|word| match word.contains("0x") {
        true => word.to_owned(), // a status
        false => word.replace(|char: char| char.is_ascii_digit(), ""),
    });
    Vec::from_iter(words).join(" ")
}
