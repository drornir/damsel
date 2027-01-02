//! Compares what the PACS answered with what was sent.

use std::fmt;

use dicom_core::Tag;
use dicom_dictionary_std::tags;
use dicom_object::InMemDicomObject;

use crate::{
    charset::text,
    error::Error,
    find::{Level, Object, Query, attribute_name, find, is_private, matches, objects},
    known_set::Image,
    pacs::Pacs,
};

/// Something that the PACS got wrong.
#[derive(Debug)]
pub struct Difference {
    /// What it was asked for, such as "finding study 2.25.1".
    pub doing: String,
    pub problem: Problem,
}

#[derive(Debug)]
pub enum Problem {
    /// The query failed, so there is nothing to compare.
    Failed {
        error: Error,
    },
    /// The PACS ended the query with a failure status. The answers that came before it
    /// are compared as usual.
    Status {
        status: u16,
    },
    Missing {
        object: String,
    },
    Extra {
        object: String,
    },
    Repeated {
        object: String,
    },
    /// An image came back in a form that can't be read.
    Unreadable {
        object: String,
        error: Error,
    },
    Value {
        object: String,
        tag: Tag,
        /// `None` if the answer doesn't have the attribute at all.
        got: Option<String>,
        expected: String,
    },
    /// Any other problem with an attribute, such as "was added".
    Attribute {
        object: String,
        tag: Tag,
        wrong: String,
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
}

/// The numbers of images in a reply to C-MOVE.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Counts {
    pub remaining: u16,
    pub completed: u16,
    pub failed: u16,
    pub warning: u16,
}

impl fmt::Display for Difference {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}: ", self.doing)?;
        match &self.problem {
            Problem::Failed { error } => write!(f, "{}", snafu::Report::from_error(error)),
            Problem::Status { status } => write!(f, "failed with status 0x{status:04X}"),
            Problem::Missing { object } => write!(f, "{object} is missing"),
            Problem::Extra { object } => write!(f, "{object} should not be there"),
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
                "{arrived} images arrived, but {} reply counts {} completed, {} failed, \
                 {} with a warning and {} remaining",
                if *is_final { "the final" } else { "a pending" },
                counts.completed,
                counts.failed,
                counts.warning,
                counts.remaining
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
        }
    }
}

/// Says how a value is wrong without giving it away.
fn describe(expected: &str, got: &str, f: &mut fmt::Formatter) -> fmt::Result {
    let special = || expected.chars().filter(|char| !char.is_ascii());
    if special().next().is_some() && !special().any(|char| got.contains(char)) {
        return write!(
            f,
            "is garbled: none of its {} non-ASCII characters came back",
            special().count()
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

/// Runs the queries, and passes on every difference between the answers and the images
/// that the PACS should have.
pub fn check<'a>(
    pacs: &Pacs,
    queries: &[Query],
    images: impl Iterator<Item = &'a Image> + Clone,
    report: &mut impl FnMut(Difference),
) -> Result<(), Error> {
    for query in queries {
        let mut report = |problem| {
            report(Difference {
                doing: format!("finding {}", query.name),
                problem,
            });
        };
        let answers = match find(pacs, query) {
            Ok(answers) => answers,
            // It's gone, so the other queries would fail in the same way.
            Err(error @ (Error::Connect { .. } | Error::Timeout { .. })) => return Err(error),
            Err(error) => {
                report(Problem::Failed { error });
                continue;
            }
        };
        if answers.status != 0 {
            report(Problem::Status {
                status: answers.status,
            });
        }
        let mut keys = query.keys.clone();
        keys.retain(|(tag, _)| !pacs.unsupported_keys.contains(&(query.level, *tag)));
        let expected = objects(query.level, images.clone())
            .into_iter()
            .filter(|object| matches(&keys, object, pacs.unknown_matches))
            .collect();
        compare(pacs, query.level, expected, &answers.answers)
            .into_iter()
            .for_each(&mut report);
    }
    Ok(())
}

pub fn compare(
    pacs: &Pacs,
    level: Level,
    mut expected: Vec<Object>,
    answers: &[InMemDicomObject],
) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut found: Vec<Object> = Vec::new();
    for answer in answers {
        let id = text(answer, level.unique_key()).unwrap_or_default();
        let is_it = |object: &Object| object.attributes[&level.unique_key()] == id;
        if let Some(index) = expected.iter().position(is_it) {
            let object = expected.remove(index);
            problems.extend(wrong_values(pacs, &object, answer));
            found.push(object);
        } else if let Some(object) = found.iter().find(|object| is_it(object)) {
            problems.push(Problem::Repeated {
                object: object.name.clone(),
            });
        } else {
            problems.push(Problem::Extra {
                object: match level {
                    Level::Patient => "a patient that wasn't asked for".to_owned(),
                    Level::Study => format!("study {id:?}"),
                    Level::Series => format!("series {id:?}"),
                    Level::Image => format!("image {id:?}"),
                },
            });
        }
    }
    problems.extend(expected.into_iter().map(|object| Problem::Missing {
        object: object.name,
    }));
    problems
}

fn wrong_values(pacs: &Pacs, object: &Object, answer: &InMemDicomObject) -> Vec<Problem> {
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
            let is_accepted = got.is_none() && pacs.unsupported_keys.contains(&(object.level, tag));
            (got.as_ref() != Some(expected) && !is_accepted).then(|| Problem::Value {
                object: object.name.clone(),
                tag,
                got,
                expected: expected.clone(),
            })
        })
        .collect()
}
