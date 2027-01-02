//! Finds out which problems are the same one.
//!
//! A PACS gets a single thing wrong in many images and many searches, but a different
//! problem must not drown in that. So problems only share a group if the same thing went
//! wrong in the same way, and a group says what varies in it.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use crate::{
    compare::{Action, GARBLED, is_garbled},
    find::Level,
    output,
    private::Text,
    results::{Doing, Problem, ProblemKind as Kind, Stage},
};

/// Problems that are most likely the same one.
pub struct Group<'a> {
    /// In the order in which they came up. There is at least one.
    pub problems: Vec<&'a Problem>,
    way: Way,
}

/// In which way something is wrong, for what the kind of the problem doesn't tell.
#[derive(Debug, Clone, PartialEq)]
enum Way {
    /// It came back empty.
    Empty,
    /// None of the non-ASCII characters came back. That is about text as such, and not about
    /// one attribute.
    Garbled,
    /// As in the message, without numbers and values.
    Says(String),
    Other,
}

/// Something that can be different within a group.
pub struct Varying {
    pub what: &'static str,
    /// The most frequent comes first.
    pub values: Vec<Value>,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Value {
    pub text: String,
    /// What it should have been.
    pub expected: Option<String>,
    /// How often it came up, if that isn't clear.
    pub times: Option<usize>,
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.text)?;
        if let Some(expected) = &self.expected {
            write!(f, " instead of {expected}")?;
        }
        self.times.map_or(Ok(()), |times| write!(f, " ({times})"))
    }
}

impl From<String> for Value {
    fn from(text: String) -> Self {
        Self {
            text,
            expected: None,
            times: None,
        }
    }
}

/// In the order in which the first of each came up.
pub fn groups(problems: &[Problem]) -> Vec<Group<'_>> {
    let mut groups = Vec::<Group>::new();
    let mut known = BTreeMap::new();
    for problem in problems {
        let way = way(problem);
        let number = *known.entry(key(problem, &way)).or_insert(groups.len());
        match groups.get_mut(number) {
            Some(group) => group.problems.push(problem),
            None => groups.push(Group {
                problems: vec![problem],
                way,
            }),
        }
    }
    groups
}

/// What the problems of a group have in common.
fn key(problem: &Problem, way: &Way) -> String {
    let (level, attribute) = match way {
        Way::Garbled => (None, None),
        _ => (
            problem.object.as_ref().map(|object| object.level),
            problem.attribute.as_ref().map(|attribute| &attribute.tag),
        ),
    };
    let stage = problem.stage.map(|stage| match stage {
        Stage::Rehearsal => 0,
        Stage::Round(_) => 1,
        Stage::Scanners(_) => 2,
        Stage::Recheck => 3,
    });
    // An object is wrong whatever we searched for, but a wrong set of objects is about that
    // search.
    let search = (!is_about_content(problem.kind)).then(|| search(&problem.doing));
    let (kind, action, status) = (problem.kind, problem.doing.action, &problem.status);
    format!(
        "{:?}",
        (kind, way, stage, action, search, level, attribute, status)
    )
}

fn is_about_content(kind: Kind) -> bool {
    match kind {
        Kind::Refused
        | Kind::HiddenUnsupportedKey
        | Kind::Unreadable
        | Kind::WrongValue
        | Kind::WrongContent
        | Kind::MissingAttribute
        | Kind::AddedAttribute
        | Kind::BrokenRule => true,
        Kind::NothingConfirmed
        | Kind::BrokeOff
        | Kind::QueryFailed
        | Kind::FailureStatus
        | Kind::Missing
        | Kind::Extra
        | Kind::Repeated
        | Kind::WrongCounts
        | Kind::LeftOut
        | Kind::NeverConnected
        | Kind::WrongEnding => false,
    }
}

fn way(problem: &Problem) -> Way {
    let message = problem.message.to_string();
    let says = || {
        let doing = format!("{} {}", action(problem.doing.action), problem.doing.what);
        let message = message.replace(&doing, "");
        Way::Says(output::kind(&without_uids(&message)))
    };
    match problem.kind {
        Kind::WrongValue => match (&problem.expected, &problem.received) {
            (Some(expected), Some(received)) => {
                let (expected, received) = (expected.to_string(), received.to_string());
                match received.is_empty() {
                    true => Way::Empty,
                    false if is_garbled(&expected, &received) => Way::Garbled,
                    false => Way::Other,
                }
            }
            // The message has no values then, so the PACS can't put these words in it.
            _ if message.ends_with(" came back empty") => Way::Empty,
            _ if message.contains(GARBLED) => Way::Garbled,
            _ => says(),
        },
        // Nothing to add, and the message can have values from the PACS.
        Kind::Missing
        | Kind::Extra
        | Kind::Repeated
        | Kind::MissingAttribute
        | Kind::AddedAttribute
        | Kind::HiddenUnsupportedKey
        | Kind::FailureStatus => Way::Other,
        Kind::Refused
        | Kind::NothingConfirmed
        | Kind::BrokeOff
        | Kind::QueryFailed
        | Kind::Unreadable
        | Kind::WrongContent
        | Kind::WrongCounts
        | Kind::LeftOut
        | Kind::NeverConnected
        | Kind::BrokenRule
        | Kind::WrongEnding => says(),
    }
}

impl Group<'_> {
    /// What the PACS did, such as "Left out images, when finding all images of series …".
    pub fn title(&self) -> String {
        let problem = self.problems[0];
        let object = problem.object.as_ref();
        let objects = object.map_or("objects", |object| several(object.level));
        let attribute = problem.attribute.as_ref();
        let attribute = attribute.map_or("an attribute", |attribute| &attribute.name);
        let status = problem.status.as_deref().unwrap_or("unknown");
        let doing = doing(&problem.doing);
        let message = problem.message.to_string();
        let length = match message.contains(", and has ") {
            true => ", with another length",
            false => "",
        };
        match (problem.kind, &self.way) {
            (Kind::Refused, _) => {
                let again = match message.ends_with("sent again") {
                    true => " when they were sent again",
                    false => "",
                };
                format!("Refused images with status {status}{again}")
            }
            (Kind::NothingConfirmed, _) => {
                let mut letters = message.chars();
                let first = letters.next().into_iter().flat_map(char::to_uppercase);
                first.chain(letters).collect()
            }
            (Kind::BrokeOff, _) => "Broke off while it took images".to_owned(),
            (Kind::QueryFailed, _) => format!("Gave no proper answer when {doing}"),
            (Kind::FailureStatus, _) => format!("Ended with status {status} when {doing}"),
            (Kind::HiddenUnsupportedKey, _) => {
                "Didn't say that it ignores a key in searches".to_owned()
            }
            (Kind::Missing, _) => format!("Left out {objects} when {doing}"),
            (Kind::Extra, _) => format!("Returned {objects} that nobody asked for when {doing}"),
            (Kind::Repeated, _) => format!("Returned {objects} more than once when {doing}"),
            (Kind::Unreadable, _) => format!("Sent {objects} that can't be read"),
            (_, Way::Garbled) => "Lost the non-ASCII characters of text".to_owned(),
            (_, Way::Empty) => format!("Returned an empty {attribute} for {objects}"),
            (Kind::WrongValue | Kind::WrongContent, _) => {
                format!("Returned a wrong {attribute} for {objects}{length}")
            }
            (Kind::MissingAttribute, _) => format!("Left {attribute} out of {objects}"),
            (Kind::AddedAttribute, _) => format!("Added {attribute} to {objects}"),
            (Kind::WrongCounts, _) => format!("Miscounted the images when {doing}"),
            (Kind::LeftOut, _) => {
                format!("Left out images that do come one by one, when {doing}")
            }
            (Kind::NeverConnected, _) => {
                format!("Never connected to us to send images when {doing}")
            }
            (Kind::WrongEnding, _) => format!("Did something else when {doing}"),
            (Kind::BrokenRule, Way::Says(rule)) => {
                format!("Broke a rule for what it sends{rule}")
            }
            (Kind::BrokenRule, _) => "Broke a rule for what it sends".to_owned(),
        }
    }

    /// What the title doesn't say.
    pub fn varying(&self) -> Vec<Varying> {
        let is_about_content = is_about_content(self.problems[0].kind);
        let has_real_image = |problem: &&Problem| {
            let object = problem.object.as_ref();
            object.is_some_and(|object| object.real_image.is_some())
        };
        let has_real_images = self.problems.iter().any(has_real_image);
        let all = [
            self.count("Part of the check", |it| it.stage.map(stage)),
            self.count("Attribute", |it| {
                let attribute = it.attribute.as_ref()?;
                (self.way == Way::Garbled).then(|| attribute.name.clone())
            }),
            self.objects(),
            self.count("Of which", |it| {
                let real = it.object.as_ref()?.real_image.as_ref();
                let real = real.map(|real| format!("real image {real}"));
                let fake = || "fake images".to_owned();
                has_real_images.then(|| real.unwrap_or_else(fake))
            }),
            self.count("When", |it| {
                let is_needed = is_about_content && it.kind != Kind::Refused;
                is_needed.then(|| doing(&it.doing))
            }),
            self.count("Value", |it| {
                Some(Value {
                    text: quoted(it.received.as_ref()?),
                    expected: Some(quoted(it.expected.as_ref()?)),
                    times: None,
                })
            }),
            self.count("Number of images", |it| Some(it.images?.to_string())),
            self.count("Because", |it| {
                (!it.error.is_empty()).then(|| without_uids(&chain(&it.error)))
            }),
        ];
        all.into_iter().filter(|it| !it.values.is_empty()).collect()
    }

    fn count<V: Into<Value>>(
        &self,
        what: &'static str,
        value: impl Fn(&Problem) -> Option<V>,
    ) -> Varying {
        let mut values = BTreeMap::<Value, usize>::new();
        for value in self.problems.iter().filter_map(|problem| value(problem)) {
            *values.entry(value.into()).or_default() += 1;
        }
        let mut values = Vec::from_iter(values);
        values.sort_by_key(|(_, times)| Reverse(*times));
        let is_clear = values.len() == 1 || values.iter().all(|(_, times)| *times == 1);
        let values = values.into_iter().map(|(value, times)| Value {
            times: (!is_clear).then_some(times),
            ..value
        });
        Varying {
            what,
            values: values.collect(),
        }
    }

    /// How many different ones of each level, rather than how often.
    fn objects(&self) -> Varying {
        let mut levels = BTreeMap::<Level, BTreeSet<String>>::new();
        for object in self.problems.iter().filter_map(|it| it.object.as_ref()) {
            let uid = object.uid.as_ref().map(ToString::to_string);
            let uids = levels.entry(object.level).or_default();
            uids.insert(uid.unwrap_or_default());
        }
        let several = |(level, uids): (Level, BTreeSet<_>)| {
            let what = match uids.len() {
                1 => one(level),
                _ => several(level),
            };
            Value::from(format!("{} {what}", uids.len()))
        };
        Varying {
            what: "In",
            values: levels.into_iter().map(several).collect(),
        }
    }

    /// As different from each other as possible.
    pub fn examples(&self, number: usize) -> Vec<&Problem> {
        let mut seen = BTreeSet::new();
        let mut is_new = |problem: &&&Problem| {
            let attribute = problem.attribute.as_ref().map(|it| it.tag.clone());
            seen.insert((attribute, search(&problem.doing)))
        };
        let (new, old): (Vec<&Problem>, Vec<&Problem>) =
            self.problems.iter().partition(|problem| is_new(problem));
        new.into_iter().chain(old).take(number).collect()
    }
}

fn one(level: Level) -> &'static str {
    match level {
        Level::Patient => "patient",
        Level::Study => "study",
        Level::Series => "series",
        Level::Image => "image",
    }
}

/// The level in the plural.
pub fn several(level: Level) -> &'static str {
    match level {
        Level::Patient => "patients",
        Level::Study => "studies",
        Level::Series => "series",
        Level::Image => "images",
    }
}

fn stage(stage: Stage) -> String {
    match stage {
        Stage::Rehearsal => "a few images at the start".to_owned(),
        Stage::Round(round) => format!("crash {round}"),
        Stage::Scanners(1) => "1 scanner".to_owned(),
        Stage::Scanners(scanners) => format!("{scanners} scanners"),
        Stage::Recheck => "everything again at the end".to_owned(),
    }
}

fn action(action: Action) -> &'static str {
    match action {
        Action::Storing => "storing",
        Action::Finding => "finding",
        Action::Moving => "moving",
        Action::Trying => "trying",
    }
}

fn doing(doing: &Doing) -> String {
    format!("{} {}", action(doing.action), search(doing))
}

/// Such as "all images of series …".
fn search(doing: &Doing) -> String {
    without_uids(&doing.what.to_string())
}

/// What failed, followed by its causes.
pub fn chain(error: &[Text]) -> String {
    Vec::from_iter(error.iter().map(Text::to_string)).join(": ")
}

fn quoted(text: &Text) -> String {
    format!("{:?}", text.to_string())
}

/// Leaves out the UIDs that we make up, and which real image they belong to, such as
/// "image 2.25.1 (ct)".
fn without_uids(text: &str) -> String {
    let mut words = Vec::new();
    let mut is_after_uid = false;
    for word in text.split(' ') {
        let end = word.trim_start_matches(|char: char| char.is_ascii_digit() || char == '.');
        let is_kind = is_after_uid && word.starts_with('(');
        is_after_uid = word.starts_with("2.25.");
        match (is_after_uid, is_kind) {
            (true, _) => words.push(format!("…{end}")),
            (_, true) => {
                let end = word.split_once(')').map_or("", |(_, end)| end);
                if let Some(last) = words.last_mut() {
                    *last += end;
                }
            }
            _ => words.push(word.to_owned()),
        }
    }
    words.join(" ")
}
