//! What covers each requirement of `docs/dev/dimse/`. None may be forgotten.

use std::{collections::BTreeMap, ops::RangeInclusive};

use super::*;

enum By {
    /// These checks of the harness, on every PACS.
    Checks(&'static str),
    /// It can't be seen from outside, so it needs tests next to Damsel's code.
    Inside(&'static str),
    /// Nothing yet. A later part of LIN-43.
    Later,
}

use By::{Checks, Inside, Later};

/// What the cases and rules of the protocol check don't name. Later ones will move there.
const OTHERS: &[(&str, RangeInclusive<usize>, By)] = &[
    (
        "PDU",
        18..=18,
        Inside("a limit that only Damsel has to have"),
    ),
    ("CON", 2..=3, Inside("about the state machine itself")),
    ("CON", 6..=9, Inside("about what our program and driver do")),
    ("CON", 10..=11, Inside("about settings and timeouts")),
    ("CON", 22..=22, Inside("about the options of our sockets")),
    ("CON", 24..=24, Inside("about the options of our sockets")),
    ("CON", 26..=26, Inside("about our own errors")),
    ("CON", 27..=28, Inside("about settings")),
    (
        "CON",
        29..=30,
        Inside("about what our program and driver do"),
    ),
    ("NEG", 2..=2, Inside("about the log")),
    ("NEG", 20..=20, Later),
    ("NEG", 21..=21, Inside("about what Damsel can convert")),
    ("NEG", 34..=34, Inside("about our own UID")),
    (
        "NEG",
        37..=37,
        Inside("about what Damsel does with the name"),
    ),
    ("NEG", 38..=38, Inside("about the log")),
    ("LIM", 1..=3, Inside("about settings and the log")),
    ("LIM", 4..=23, Inside("other PACSs have other limits")),
    ("LIM", 24..=25, Inside("about what Damsel does by itself")),
    ("LIM", 26..=30, Inside("other PACSs have other limits")),
    ("MSG", 17..=18, Later),
    (
        "MSG",
        20..=20,
        Inside("about a request that is still open, which takes luck from outside"),
    ),
    (
        "MSG",
        21..=21,
        Inside("about what our driver does while it writes"),
    ),
    ("MSG", 28..=29, Later),
    ("MSG", 32..=32, Checks("crash, except for a loss of power")),
    ("MSG", 33..=33, Inside("about memory")),
    ("MSG", 36..=37, Checks("move")),
    ("MSG", 41..=41, Inside("about what Damsel makes of a study")),
    ("MSG", 43..=43, Later),
    ("MSG", 44..=47, Checks("find")),
    ("MSG", 48..=53, Later),
    ("MSG", 54..=54, Later),
    ("MSG", 55..=55, Inside("about what Damsel asks for")),
    ("MSG", 56..=56, Inside("about what Damsel asks for")),
    ("MSG", 57..=74, Later),
    ("MSG", 76..=77, Later),
    ("MSG", 80..=80, Inside("other PACSs have other limits")),
];

/// The IDs that start a row in the tables.
fn requirements() -> Vec<String> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/dev/dimse");
    let mut ids = Vec::new();
    for file in fs::read_dir(dir).unwrap() {
        let page = fs::read_to_string(file.unwrap().path()).unwrap();
        let rows = page
            .lines()
            .filter_map(|line| line.strip_prefix("| DIMSE-"));
        ids.extend(rows.map(|row| row.split(' ').next().unwrap().to_owned()));
    }
    ids
}

#[test]
fn every_requirement_is_covered_or_listed() {
    let mut covers = BTreeMap::<String, usize>::new();
    for (page, numbers, by) in OTHERS {
        if let Checks(why) | Inside(why) = by {
            assert!(!why.is_empty());
        }
        for number in numbers.clone() {
            *covers.entry(format!("{page}-{number:03}")).or_default() += 1;
        }
    }
    assert!(covers.values().all(|&times| times == 1), "{covers:?}");
    let tried = protocol::requirements();
    for id in &tried {
        let id = id.strip_prefix("DIMSE-").unwrap();
        assert!(!covers.contains_key(id), "{id} is tried, and listed too");
    }
    covers.extend(tried.iter().map(|id| (id["DIMSE-".len()..].to_owned(), 1)));

    let all = requirements();
    let known = Vec::from_iter(covers.into_keys());
    let missing = Vec::from_iter(all.iter().filter(|id| !known.contains(id)));
    assert!(missing.is_empty(), "nothing covers {missing:?}");
    let gone = Vec::from_iter(known.iter().filter(|id| !all.contains(id)));
    assert!(gone.is_empty(), "no page has {gone:?}");
}
