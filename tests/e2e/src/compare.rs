//! Compares what the PACS answered with what was sent.

use std::{fmt, slice};

use dicom_core::Tag;
use dicom_dictionary_std::tags;
use dicom_object::InMemDicomObject;
use serde::{Deserialize, Serialize};

use crate::{
    charset::text,
    error::Error,
    find::{
        Answers, Level, Name, Object, Query, attribute_name, find, is_private, matches, objects,
    },
    known_set::Image,
    pacs::{Accepted, AcceptedKind, Pacs},
    protocol::{Ending, Rule},
};

/// What a query brings to light.
#[expect(
    clippy::large_enum_variant,
    reason = "errors are large, but findings don't pile up"
)]
pub enum Finding {
    /// We are about to ask the PACS.
    Asked,
    /// The PACS answered to the end.
    Answered,
    Wrong(Difference),
    Accepted(Accepted),
    /// This image came back in another format, and we can't tell whether the pixels are still
    /// the same. The PACS is free to do that.
    NotCompared(Name),
}

/// Something that the PACS got wrong.
#[derive(Debug)]
pub struct Difference {
    pub doing: Doing,
    pub problem: Problem,
}

/// What we were doing, such as "finding study 2.25.1".
#[derive(Debug, Clone)]
pub struct Doing {
    pub action: Action,
    pub what: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Storing,
    Finding,
    Moving,
    /// A case of the protocol check.
    Trying,
}

impl fmt::Display for Doing {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let action = match self.action {
            Action::Storing => "storing",
            Action::Finding => "finding",
            Action::Moving => "moving",
            Action::Trying => "trying",
        };
        write!(f, "{action} {}", self.what)
    }
}

#[derive(Debug)]
pub enum Problem {
    Refused {
        image: Name,
        status: u16,
        /// Whether we sent it a second time, as the PACS crashed the first time.
        is_again: bool,
    },
    /// The PACS confirmed none of the images.
    NothingConfirmed {
        message: &'static str,
    },
    /// Sending images ended early.
    BrokeOff {
        error: Error,
    },
    /// The query failed, so there is nothing to compare.
    Failed {
        error: Error,
    },
    /// The PACS ended the query with a failure status. The answers that came before it
    /// are compared as usual.
    Status {
        status: u16,
    },
    /// Answers came with status 0xFF00, though the PACS doesn't support every key of the
    /// query. DICOM PS3.4, C.4.1.1.4 wants 0xFF01 for all of them.
    HiddenUnsupportedKey {
        answers: usize,
        of: usize,
    },
    Missing {
        object: Name,
    },
    Extra {
        object: Name,
    },
    Repeated {
        object: Name,
    },
    /// An image came back in a form that can't be read.
    Unreadable {
        object: Name,
        error: Error,
    },
    Value {
        object: Name,
        tag: Tag,
        /// `None` if the answer doesn't have the attribute at all.
        got: Option<String>,
        expected: String,
    },
    /// Any other problem with an attribute.
    Attribute {
        object: Name,
        tag: Tag,
        wrong: Wrong,
    },
    /// The PACS says that it sent other numbers of images than what arrived.
    Counts {
        counts: Counts,
        is_final: bool,
        arrived: usize,
    },
    /// Images didn't come with their series, but do come when asked for one by one.
    LeftOut {
        images: usize,
    },
    /// Instead of every image that is missing.
    NeverConnected {
        receiver: String,
        images: usize,
    },
    /// A case of the protocol check ended in another way.
    Ending {
        ending: Ending,
        expected: Ending,
        /// That want the expected one.
        requirements: String,
    },
    /// The PACS broke a rule for the bytes that it sends.
    Rule {
        rule: Rule,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wrong {
    Missing,
    Added,
    Different,
    Bytes {
        /// The first wrong one, from 1.
        from: usize,
        expected_length: usize,
        length: usize,
    },
}

impl Wrong {
    /// How they differ, if they do.
    pub fn bytes(sent: &[u8], got: &[u8]) -> Option<Self> {
        if sent == got {
            return None;
        }
        let same = sent.iter().zip(got).take_while(|(a, b)| a == b).count();
        Some(Self::Bytes {
            from: same + 1,
            expected_length: sent.len(),
            length: got.len(),
        })
    }
}

impl fmt::Display for Wrong {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Missing => write!(f, "is missing"),
            Self::Added => write!(f, "was added"),
            Self::Different => write!(f, "is different"),
            Self::Bytes {
                from,
                expected_length,
                length,
            } => {
                write!(f, "is wrong from byte {from} on")?;
                if length != expected_length {
                    write!(f, ", and has {length} bytes instead of {expected_length}")?;
                }
                Ok(())
            }
        }
    }
}

/// The numbers of images in a reply to C-MOVE.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub remaining: u16,
    pub completed: u16,
    pub failed: u16,
    pub warning: u16,
}

impl fmt::Display for Counts {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "{} completed, {} failed, {} with a warning and {} remaining",
            self.completed, self.failed, self.warning, self.remaining
        )
    }
}

impl Difference {
    pub fn refused(image: &Image, status: u16, is_again: bool) -> Self {
        Self::storing(
            image.to_string(),
            Problem::Refused {
                image: image.name(),
                status,
                is_again,
            },
        )
    }

    /// Something that is wrong with all of the images.
    pub fn storing_all(problem: Problem) -> Self {
        Self::storing("images".to_owned(), problem)
    }

    fn storing(what: String, problem: Problem) -> Self {
        let action = Action::Storing;
        Self {
            doing: Doing { action, what },
            problem,
        }
    }
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        // These say by themselves what we were doing.
        match &self.problem {
            Problem::Refused { .. }
            | Problem::NothingConfirmed { .. }
            | Problem::BrokeOff { .. } => {}
            _ => write!(f, "{}: ", self.doing)?,
        }
        match &self.problem {
            Problem::Refused {
                image,
                status,
                is_again,
            } => {
                let again = if *is_again {
                    " when it was sent again"
                } else {
                    ""
                };
                write!(f, "refused {image} with status 0x{status:04X}{again}")
            }
            Problem::NothingConfirmed { message } => f.write_str(message),
            Problem::BrokeOff { error } | Problem::Failed { error } => {
                write!(f, "{}", snafu::Report::from_error(error))
            }
            Problem::Status { status } => write!(f, "failed with status 0x{status:04X}"),
            Problem::HiddenUnsupportedKey { answers, of } => write!(
                f,
                "{answers} of {of} answers have status 0xFF00 instead of 0xFF01, though the PACS \
                 doesn't support every key"
            ),
            Problem::Missing { object } => write!(f, "{object} is missing"),
            Problem::Extra { object } => match &object.uid {
                // It comes from the PACS, so it can be anything.
                Some(uid) => {
                    let uid = Some(format!("{uid:?}"));
                    let object = Name {
                        uid,
                        ..object.clone()
                    };
                    write!(f, "{object} should not be there")
                }
                None => write!(f, "{object} should not be there"),
            },
            Problem::Repeated { object } => write!(f, "{object} came more than once"),
            Problem::Value {
                object,
                tag,
                got,
                expected,
            } => {
                write!(f, "{object}: {} ", attribute_name(*tag))?;
                match got {
                    None => write!(f, "is missing"),
                    Some(got) if got.is_empty() => write!(f, "came back empty"),
                    Some(got) if is_private(*tag) => describe(expected, got, f),
                    Some(got) => write!(f, "should be {expected:?}, but is {got:?}"),
                }
            }
            Problem::Attribute { object, tag, wrong } => {
                write!(f, "{object}: {} {wrong}", attribute_name(*tag))
            }
            Problem::Counts {
                counts,
                is_final,
                arrived,
            } => write!(
                f,
                "{arrived} images arrived, but {} reply counts {counts}",
                if *is_final { "the final" } else { "a pending" },
            ),
            Problem::Unreadable { object, error } => write!(
                f,
                "{object} can't be read: {}",
                snafu::Report::from_error(error)
            ),
            Problem::LeftOut { images } => write!(
                f,
                "left out {images} of the images, which do come when asked for one by one"
            ),
            Problem::NeverConnected { receiver, images } => write!(
                f,
                "none of the {images} images arrived, and the PACS has never connected to \
                 {receiver}"
            ),
            Problem::Ending {
                ending,
                expected,
                requirements,
            } => write!(f, "{ending}, instead of {expected} ({requirements})"),
            Problem::Rule { rule } => write!(f, "{} ({})", rule.broken, rule.requirement),
        }
    }
}

/// Whether a value had non-ASCII characters, and none of them came back.
pub fn is_garbled(expected: &str, got: &str) -> bool {
    let mut special = expected.chars().filter(|char| !char.is_ascii()).peekable();
    special.peek().is_some() && !special.any(|char| got.contains(char))
}

/// What a message says about such a value, if it can't say the value itself.
pub const GARBLED: &str = "is garbled: none of its";

/// Says how a value is wrong without giving it away.
fn describe(expected: &str, got: &str, f: &mut fmt::Formatter) -> fmt::Result {
    if is_garbled(expected, got) {
        let special = expected.chars().filter(|char| !char.is_ascii());
        return write!(
            f,
            "{GARBLED} {} non-ASCII characters came back",
            special.count()
        );
    }
    let same = expected
        .chars()
        .zip(got.chars())
        .take_while(|(expected, got)| expected == got)
        .count();
    write!(f, "is wrong from character {} on", same + 1)?;
    let (expected, got) = (expected.chars().count(), got.chars().count());
    if got != expected {
        write!(f, ", and has length {got} instead of {expected}")?;
    }
    Ok(())
}

/// Runs the queries, and reports every difference between the answers and the images that
/// the PACS should have.
pub fn check<'a>(
    pacs: &Pacs,
    queries: &[Query],
    images: impl Iterator<Item = &'a Image> + Clone,
    report: &mut impl FnMut(Finding),
) -> Result<(), Error> {
    for query in queries {
        let doing = Doing {
            action: Action::Finding,
            what: query.name.clone(),
        };
        let wrong = |problem| {
            let doing = doing.clone();
            Finding::Wrong(Difference { doing, problem })
        };
        report(Finding::Asked);
        let answers = match find(pacs, query) {
            Ok(answers) => answers,
            // It's gone, so the other queries would fail in the same way.
            Err(error @ (Error::Connect { .. } | Error::Timeout { .. })) => return Err(error),
            Err(error) => {
                report(wrong(Problem::Failed { error }));
                continue;
            }
        };
        report(Finding::Answered);
        if answers.status != 0 {
            report(wrong(Problem::Status {
                status: answers.status,
            }));
        }
        check_support(pacs, query.level, &answers, report)
            .into_iter()
            .for_each(|problem| report(wrong(problem)));
        let (ignored, keys): (Vec<_>, Vec<_>) = query
            .keys
            .iter()
            .cloned()
            .partition(|(tag, _)| pacs.unsupported_keys.contains(&(query.level, *tag)));
        let mut expected = objects(query.level, images.clone());
        accepted_matches(pacs, &keys, &ignored, &expected, &answers)
            .into_iter()
            .for_each(|accepted| report(Finding::Accepted(accepted)));
        expected.retain(|object| matches(&keys, object, pacs.unknown_matches));
        compare(pacs, query.level, expected, &answers.answers, report)
            .into_iter()
            .for_each(|problem| report(wrong(problem)));
    }
    Ok(())
}

/// Whether the PACS hides that it doesn't support every key. That it doesn't shows in an
/// answer that leaves out such a key, or that has status 0xFF01.
///
/// Any other key that is left out is a difference of its own.
fn check_support(
    pacs: &Pacs,
    level: Level,
    answers: &Answers,
    report: &mut impl FnMut(Finding),
) -> Option<Problem> {
    let Answers { answers, full, .. } = answers;
    let mut unsupported = pacs.unsupported_keys.iter().filter(|(of, _)| *of == level);
    let leaves_out =
        unsupported.any(|(_, tag)| answers.iter().any(|answer| text(answer, *tag).is_none()));
    // Such a PACS knows about 0xFF01, so there is nothing to accept.
    let is_mixed = (1..answers.len()).contains(full);
    if *full == 0 || !(is_mixed || leaves_out) {
        return None;
    }
    if pacs.hides_unsupported_keys && !is_mixed {
        report(Finding::Accepted(Accepted {
            kind: AcceptedKind::HiddenUnsupportedKey,
            level: Some(level),
            tag: None,
            what: None,
        }));
        return None;
    }
    Some(Problem::HiddenUnsupportedKey {
        answers: *full,
        of: answers.len(),
    })
}

/// The accepted differences between the objects that the PACS found and those that it
/// should have found.
fn accepted_matches(
    pacs: &Pacs,
    keys: &[(Tag, String)],
    ignored: &[(Tag, String)],
    objects: &[Object],
    answers: &Answers,
) -> Vec<Accepted> {
    let mut accepted = Vec::new();
    for object in objects {
        let level = object.name.level;
        let id = Some(&object.attributes[&level.unique_key()]);
        let mut found = answers.answers.iter();
        let is_found = found.any(|answer| text(answer, level.unique_key()).as_ref() == id);
        let mut accept = |kind, tag| {
            accepted.push(Accepted {
                kind,
                level: Some(level),
                tag: Some(tag),
                what: None,
            });
        };
        if is_found {
            for key in ignored {
                if !matches(slice::from_ref(key), object, true) {
                    accept(AcceptedKind::UnsupportedKey, key.0);
                }
            }
        } else if answers.status == 0 && !pacs.unknown_matches && matches(keys, object, true) {
            let unknown = |(tag, _): &&(Tag, String)| object.attributes[tag].is_empty();
            for (tag, _) in keys.iter().filter(unknown) {
                accept(AcceptedKind::UnknownLeftOut, *tag);
            }
        }
    }
    accepted
}

pub fn compare(
    pacs: &Pacs,
    level: Level,
    mut expected: Vec<Object>,
    answers: &[InMemDicomObject],
    report: &mut impl FnMut(Finding),
) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut found: Vec<Object> = Vec::new();
    for answer in answers {
        let id = text(answer, level.unique_key()).unwrap_or_default();
        let is_it = |object: &Object| object.attributes[&level.unique_key()] == id;
        if let Some(index) = expected.iter().position(is_it) {
            let object = expected.remove(index);
            problems.extend(wrong_values(pacs, &object, answer, report));
            found.push(object);
        } else if let Some(object) = found.iter().find(|object| is_it(object)) {
            problems.push(Problem::Repeated {
                object: object.name.clone(),
            });
        } else {
            problems.push(Problem::Extra {
                object: Name {
                    level,
                    uid: (level != Level::Patient).then_some(id),
                    kind: None,
                },
            });
        }
    }
    problems.extend(expected.into_iter().map(|object| Problem::Missing {
        object: object.name,
    }));
    problems
}

fn wrong_values(
    pacs: &Pacs,
    object: &Object,
    answer: &InMemDicomObject,
    report: &mut impl FnMut(Finding),
) -> Vec<Problem> {
    let level = object.name.level;
    object
        .attributes
        .iter()
        .filter_map(|(&tag, expected)| {
            let mut got = text(answer, tag);
            // The standard doesn't say in which order these come.
            if tag == tags::MODALITIES_IN_STUDY
                && let Some(got) = &mut got
            {
                let mut modalities: Vec<_> = got.split('\\').collect();
                modalities.sort_unstable();
                *got = modalities.join("\\");
            }
            if got.is_none() && pacs.unsupported_keys.contains(&(level, tag)) {
                report(Finding::Accepted(Accepted {
                    kind: AcceptedKind::UnsupportedKey,
                    level: Some(level),
                    tag: Some(tag),
                    what: None,
                }));
                return None;
            }
            (got.as_ref() != Some(expected)).then(|| Problem::Value {
                object: object.name.clone(),
                tag,
                got,
                expected: expected.clone(),
            })
        })
        .collect()
}
