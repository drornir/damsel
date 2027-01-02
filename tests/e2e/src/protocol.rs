//! Checks the network protocol byte by byte: sends what `docs/dev/dimse/` allows and what it
//! forbids, and looks at how the PACS takes it and at every byte that it sends.
//!
//! This doesn't look at the contents of images, which the other checks do.

pub mod accepted;
mod answers;
pub mod bytes;
mod cases;
mod connection;
pub mod inspect;
mod offers;
mod order;

use std::{io, net::TcpStream, thread, time::Duration};

use dicom_dictionary_std::tags;
use snafu::{OptionExt, ResultExt};

use crate::{
    charset::text,
    compare::{Action, Difference, Doing, Finding, Problem},
    error::{Error, ProtocolSnafu, RawConnectionSnafu},
    find::{Level, Query},
    output::Output,
    pacs::{Accepted as AcceptedDifference, AcceptedKind, Pacs},
    receive::Receiver,
    results,
    scan::Scan,
    store,
};
use bytes::{
    ABORT, ACCEPT, ANSWERED, DATA, HEADER, ITEMS, MAXIMUM_LENGTH, REJECT, RELEASE, RELEASED,
    USER_INFORMATION, items, number, pdu, trimmed,
};
pub use cases::Ending;
use cases::{Case, Then, cases, long_echo};
use connection::Connection;
pub use inspect::Rule;

/// What came of a case.
struct Tried {
    ending: Ending,
    /// The rules that the PACS broke in what it sent.
    broken: Vec<Rule>,
}

/// Long enough for the PACS to see that there is only one byte so far.
const PAUSE: Duration = Duration::from_millis(200);

/// Width and height of the image that the PACS sends us. It needs several PDUs.
const IMAGE_SIZE: u16 = 64;

/// Tries every case in both directions.
pub fn check(pacs: &Pacs, receiver: &Receiver, output: &mut Output) -> Result<(), Error> {
    let failed = || RawConnectionSnafu {
        called_ae: &pacs.called_ae,
        addr: &pacs.addr,
    };
    // One after the other. Cases that the PACS never answers can keep it from answering
    // others at the same time.
    for case in cases(pacs) {
        let tried = try_one(pacs, &case).context(failed())?;
        output.replied();
        report(
            pacs,
            output,
            case.name,
            case.requirements,
            case.expected,
            &tried,
        );
    }

    let mut scan = Scan::new(IMAGE_SIZE);
    let mut images = [scan.next_image()];
    let stored = store::store(pacs, &mut images);
    let [image] = images;
    if let Some(status) = image.reply {
        scan.replied(status);
    }
    output.sent_scan(&scan);
    stored?;
    if image.is_confirmed() {
        let keys = [
            tags::STUDY_INSTANCE_UID,
            tags::SERIES_INSTANCE_UID,
            tags::SOP_INSTANCE_UID,
        ];
        let query = Query {
            name: image.to_string(),
            level: Level::Image,
            keys: keys
                .map(|tag| (tag, text(&image.dataset, tag).unwrap_or_default()))
                .to_vec(),
            charset: None,
        };
        let pixels = image.dataset.get(tags::PIXEL_DATA);
        let pixels = pixels.and_then(|it| it.value().to_bytes().ok());
        let pixels = pixels.context(ProtocolSnafu {
            called_ae: &pacs.called_ae,
            doing: "making an image",
            problem: "it has no pixels",
        })?;
        for case in answers::cases() {
            let tried = answers::try_one(pacs, receiver, &query.identifier(&[]), &pixels, &case);
            let tried = tried.context(failed())?;
            report(
                pacs,
                output,
                case.name,
                case.requirements,
                case.expected,
                &tried,
            );
        }
    } else {
        let message = "didn't store the image that it should send back";
        let problem = Problem::NothingConfirmed { message };
        output.wrong(vec![Difference::storing_all(problem)]);
    }
    let cases = &output.numbers.cases;
    let right = cases.iter().filter(|case| case.ended == case.expected);
    let (right, all) = (right.count(), cases.len());
    output.say(&format!("did what we expect in {right} of {all} cases"));
    output.finish()
}

fn report(
    pacs: &Pacs,
    output: &mut Output,
    name: &'static str,
    requirements: &[&str],
    expected: Ending,
    tried: &Tried,
) {
    let accept = |kind, what| {
        Finding::Accepted(AcceptedDifference {
            kind,
            level: None,
            tag: None,
            what: Some(what),
        })
    };
    let wrong = |problem| {
        let doing = Doing {
            action: Action::Trying,
            what: name.to_owned(),
        };
        Finding::Wrong(Difference { doing, problem })
    };
    output.numbers.cases.push(results::Case {
        name: name.to_owned(),
        requirements: requirements.iter().map(ToString::to_string).collect(),
        expected: expected.to_string(),
        ended: tried.ending.to_string(),
    });
    let Tried { ending, broken } = tried;
    if pacs.endings.contains(&(name, *ending)) {
        // What it sent is a part of that.
        return output.found(accept(AcceptedKind::OtherEnding, name));
    }
    if *ending != expected {
        output.found(wrong(Problem::Ending {
            ending: *ending,
            expected,
            requirements: requirements.join(", "),
        }));
    }
    for rule in broken {
        output.found(match pacs.broken_rules.contains(rule) {
            true => accept(AcceptedKind::BrokenRule, rule.broken),
            false => wrong(Problem::Rule { rule: *rule }),
        });
    }
}

/// Fails only if there is no connection.
fn try_one(pacs: &Pacs, case: &Case) -> io::Result<Tried> {
    let mut connection = Connection::new(TcpStream::connect(&pacs.addr)?, case.maximum)?;
    let ending = talk(&mut connection, case).unwrap_or_else(|ending| ending);
    Ok(Tried {
        ending,
        broken: connection.inspector.broken.into_iter().collect(),
    })
}

fn talk(connection: &mut Connection, case: &Case) -> Result<Ending, Ending> {
    let send = |connection: &mut Connection, bytes: &[u8]| {
        let length = if case.is_slow { 1 } else { bytes.len() };
        for (index, part) in bytes.chunks(length).enumerate() {
            connection.send(part);
            if case.is_slow && index == 0 {
                // Otherwise a busy PACS may find all of them there at once.
                thread::sleep(PAUSE);
            }
        }
    };
    connection.request.clone_from(&case.opening);
    send(connection, &case.opening);
    let answer = connection.read()?;
    if answer[0] != ACCEPT {
        return Err(ending(&answer));
    }
    let accepted = Accepted::read(&answer).ok_or(Ending::Nonsense)?;
    if let Then::Look(syntaxes) = &case.then {
        connection.send(&pdu(RELEASE, &[0; 4]));
        // How that ends is for other cases.
        let _ = connection.read();
        let is_refused = |result: &&u8| **result != 0;
        let syntax = |it: &&&str| it.as_bytes() == accepted.syntax;
        return match accepted.results.iter().find(is_refused) {
            Some(&result) => Err(Ending::Refused(result)),
            None if syntaxes.is_empty() => Ok(Ending::TakesAll),
            None => match syntaxes.iter().find(syntax) {
                Some(syntax) => Ok(Ending::Takes(syntax)),
                None => Err(Ending::Nonsense),
            },
        };
    }
    match accepted.results[..] {
        [] => return Err(Ending::NoContexts),
        [first, ..] if !accepted.results.contains(&0) => return Err(Ending::Refused(first)),
        _ => {}
    }
    match &case.then {
        Then::Send(bytes) | Then::Afterwards(bytes, _) => send(connection, bytes),
        // Without a maximum, nothing is too long.
        Then::Look(_) => {}
        Then::TooLong => send(connection, &long_echo(accepted.maximum.saturating_add(2))),
    }
    let mut has_answer = false;
    let mut has_asked = false;
    loop {
        let pdu_ = connection.read()?;
        match pdu_[0] {
            DATA => {
                for message in connection.inspector.data(&pdu_) {
                    match number(&message.command, 0x0900) {
                        Some(0) => has_answer = true,
                        Some(status) => return Err(Ending::Failed(status)),
                        None => return Err(Ending::Nonsense),
                    }
                }
                if has_answer && !has_asked {
                    has_asked = true;
                    send(connection, &pdu(RELEASE, &[0; 4]));
                }
            }
            RELEASED if has_answer => {
                return match &case.then {
                    Then::Afterwards(_, bytes) => after_release(connection, bytes, case.expected),
                    _ => Ok(Ending::Works),
                };
            }
            RELEASED => return Err(Ending::Released),
            _ => return Err(ending(&pdu_)),
        }
    }
}

/// The PACS has to wait for us to close the connection, and ignores most of what comes.
fn after_release(
    connection: &mut Connection,
    bytes: &[u8],
    expected: Ending,
) -> Result<Ending, Ending> {
    connection.send(bytes);
    match expected {
        Ending::Works => connection.stays_open().map(|()| expected),
        _ => connection.read().map(|pdu| ending(&pdu)),
    }
}

/// What a PDU means that ends the association.
fn ending(pdu: &[u8]) -> Ending {
    match (pdu[0], &pdu[HEADER..]) {
        (REJECT, &[_, result, source, reason]) => Ending::Rejected(result, source, reason),
        (ABORT, &[_, _, source, reason]) => Ending::Aborted(source, reason),
        _ => Ending::Nonsense,
    }
}

/// What an A-ASSOCIATE-AC says.
struct Accepted {
    /// Of each context.
    results: Vec<u8>,
    /// Of the first context, without the NULs at the end.
    syntax: Vec<u8>,
    /// Or 0 if it has none.
    maximum: u32,
}

impl Accepted {
    fn read(pdu: &[u8]) -> Option<Self> {
        let all = items(pdu.get(ITEMS..)?)?;
        let contexts = all.iter().filter(|it| it.kind == ANSWERED);
        let results = contexts.clone().map(|it| it.contents.get(2).copied());
        let first = contexts.clone().next().and_then(|it| it.contents.get(4..));
        let first = first.and_then(items).unwrap_or_default();
        let syntax = first.first().map_or(&[][..], |it| trimmed(it.contents));
        let user = all.iter().find(|it| it.kind == USER_INFORMATION)?;
        let user = items(user.contents)?;
        let maximum = user.iter().find(|it| it.kind == MAXIMUM_LENGTH);
        let maximum = maximum.and_then(|it| Some(u32::from_be_bytes(it.contents.try_into().ok()?)));
        Some(Self {
            results: results.collect::<Option<_>>()?,
            syntax: syntax.to_vec(),
            maximum: maximum.unwrap_or(0),
        })
    }
}

/// What the cases and the rules are about.
#[cfg(test)]
pub fn requirements() -> std::collections::BTreeSet<&'static str> {
    use crate::pacs::PacsName;

    let pacs = Pacs::profile(PacsName::Orthanc);
    let sent = cases(&pacs).into_iter().flat_map(|it| it.requirements);
    let answered = answers::cases().into_iter().flat_map(|it| it.requirements);
    let rules = inspect::RULES.iter().map(|it| &it.requirement);
    sent.chain(answered).chain(rules).copied().collect()
}
