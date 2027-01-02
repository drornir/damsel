//! Checks every byte that the PACS sends against `docs/dev/dimse/`.

use std::collections::BTreeSet;

use super::bytes::{
    ABORT, ABSTRACT_SYNTAX, ACCEPT, ANSWERED, APPLICATION_CONTEXT, ASYNCHRONOUS, CLASS_UID,
    COMMAND, DATA, EXTENDED, HEADER, IDENTITY, IDENTITY_ANSWER, ITEMS, Item, LAST, MAXIMUM_LENGTH,
    OFFERED, REJECT, RELEASE, RELEASED, REQUEST, ROLES, TRANSFER_SYNTAX, USER_INFORMATION,
    VERSION_NAME, elements, items, number, pdvs, trimmed, value,
};

/// A rule about what one side sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Rule {
    pub requirement: &'static str,
    /// What the PACS did if it broke it.
    pub broken: &'static str,
}

const fn rule(requirement: &'static str, broken: &'static str) -> Rule {
    Rule {
        requirement,
        broken,
    }
}

pub const LENGTHS: Rule = rule("DIMSE-PDU-002", "sent lengths that don't fit together");
pub const RESERVED: Rule = rule(
    "DIMSE-PDU-003",
    "sent something else than 0 in a reserved byte",
);
pub const ORDER: Rule = rule(
    "DIMSE-PDU-006",
    "sent items in another order than that of their types",
);
pub const ITEM_COUNT: Rule = rule("DIMSE-PDU-010", "left out an item, or sent one too many");
pub const LENGTH: Rule = rule(
    "DIMSE-PDU-010",
    "sent a PDU with a length that its type can't have",
);
pub const VERSION: Rule = rule(
    "DIMSE-PDU-010",
    "didn't say that it knows version 1 of the protocol",
);
pub const UID_PADDING: Rule = rule("DIMSE-PDU-013", "padded a UID in a PDU");
pub const COPIED: Rule = rule("DIMSE-PDU-015", "didn't copy bytes 10 to 73 of our request");
pub const MAXIMUM: Rule = rule(
    "DIMSE-PDU-016",
    "sent more in a PDU than the maximum we announced",
);
pub const LAST_PIECE: Rule = rule(
    "DIMSE-PDU-024",
    "didn't mark the last piece as the last one",
);
pub const PIECE_ORDER: Rule = rule("DIMSE-PDU-025", "sent the pieces in the wrong order");
pub const ONE_CONTEXT: Rule = rule(
    "DIMSE-PDU-026",
    "changed the context in the middle of a message",
);
pub const ONE_MESSAGE: Rule = rule("DIMSE-PDU-027", "put two messages in one PDU");
pub const EVEN: Rule = rule("DIMSE-PDU-028", "sent a piece with an odd number of bytes");
pub const MERGED: Rule = rule(
    "DIMSE-PDU-030",
    "sent two pieces of the same kind in one PDU",
);
pub const EMPTY: Rule = rule("DIMSE-PDU-032", "sent a piece without data");
pub const CONTROL_BITS: Rule = rule("DIMSE-PDU-034", "set bits 2 to 7 of a control header");

/// This one and the next are the only ones that `Inspector` doesn't look for.
pub const CLOSES: Rule = rule(
    "DIMSE-CON-001",
    "didn't close the connection after we answered its release",
);
pub const RETRIES: Rule = rule("DIMSE-NEG-003", "tried again after we rejected it");
pub const AFTER_RELEASE: Rule = rule("DIMSE-CON-014", "sent data after it asked for a release");

pub const AE_TITLE: Rule = rule("DIMSE-NEG-007", "sent an AE title that isn't allowed");
pub const ANSWERS: Rule = rule(
    "DIMSE-NEG-011",
    "didn't answer each presentation context exactly once",
);
pub const CHOICE: Rule = rule(
    "DIMSE-NEG-012",
    "accepted a transfer syntax that we didn't offer",
);
pub const REFUSED_SYNTAX: Rule = rule(
    "DIMSE-NEG-014",
    "refused a context without naming the first transfer syntax of our offer",
);
pub const IDS: Rule = rule(
    "DIMSE-NEG-018",
    "offered two contexts with the same ID, or one with an even ID",
);
pub const DEFAULT_SYNTAX: Rule = rule(
    "DIMSE-NEG-019",
    "offered a SOP class without Implicit VR Little Endian",
);
pub const LOSSLESS_JPEG: Rule = rule(
    "DIMSE-NEG-022",
    "offered a lossless JPEG without the usual one",
);
pub const ACCEPTED_CONTEXT: Rule = rule(
    "DIMSE-NEG-026",
    "sent a message in a context that was not accepted",
);
pub const OPTIONS: Rule = rule(
    "DIMSE-NEG-032",
    "answered an option instead of leaving it at its default",
);
pub const UNASKED: Rule = rule("DIMSE-NEG-033", "answered an option that we didn't offer");
pub const NAME: Rule = rule(
    "DIMSE-NEG-035",
    "sent an implementation version name that is empty or too long",
);

pub const READABLE: Rule = rule("DIMSE-MSG-001", "sent a command that can't be read");
pub const ELEMENT_ORDER: Rule = rule(
    "DIMSE-MSG-002",
    "sent the elements of a command in the wrong order, or one twice",
);
pub const EVEN_VALUES: Rule = rule(
    "DIMSE-MSG-004",
    "sent a value with an odd length in a command",
);
pub const GROUP_LENGTH: Rule = rule(
    "DIMSE-MSG-005",
    "sent a command without its length, or with a wrong one",
);
pub const NO_DATASET: Rule = rule(
    "DIMSE-MSG-010",
    "sent a dataset after it said that there is none",
);
pub const DATASET_TYPE: Rule = rule(
    "DIMSE-MSG-011",
    "announced a dataset with something else than 0x0001",
);
pub const COMMENT: Rule = rule(
    "DIMSE-MSG-013",
    "sent an Error Comment that is too long or not ASCII",
);
pub const ONCE: Rule = rule("DIMSE-MSG-014", "answered a request twice");
pub const SAME_REQUEST: Rule = rule(
    "DIMSE-MSG-015",
    "answered with another Message ID, context or operation than that of the request",
);
pub const COPIED_UIDS: Rule = rule(
    "DIMSE-MSG-016",
    "didn't copy the SOP class and instance UID of the request into its answer",
);
pub const STATUS: Rule = rule(
    "DIMSE-MSG-030",
    "answered with a status that isn't in our table",
);
pub const FILE_ELEMENTS: Rule = rule(
    "DIMSE-MSG-042",
    "sent elements in a dataset that belong to files only",
);
pub const ELEMENTS: Rule = rule(
    "DIMSE-MSG-081",
    "left out an element of a command, or sent one that has no place there",
);

/// What every answer has to have.
const ANSWER: &[u16] = &[0x0000, 0x0100, 0x0120, 0x0800, 0x0900];

/// The elements that a command has to have, and the others that it may have. `None` if it may
/// have any.
fn elements_of(field: u16) -> (&'static [u16], Option<&'static [u16]>) {
    match field {
        0x0001 => (
            &[0x0000, 0x0002, 0x0100, 0x0110, 0x0700, 0x0800, 0x1000],
            Some(&[0x1030, 0x1031]),
        ),
        0x8001 => (ANSWER, Some(&[0x0002, 0x0901, 0x0902, 0x1000])),
        0x8020 | 0x8030 => (ANSWER, Some(&[0x0002, 0x0901, 0x0902])),
        0x8021 => (
            ANSWER,
            Some(&[0x0002, 0x0901, 0x0902, 0x1020, 0x1021, 0x1022, 0x1023]),
        ),
        // Operations that we don't have.
        0x8000.. => (ANSWER, None),
        _ => (&[], None),
    }
}

/// Whether the table of statuses has this one for answers with this Command Field.
fn is_in_table(field: u16, status: u16) -> bool {
    match status {
        0x0000 | 0x0122 | 0x0210 => true,
        0x0211 => !matches!(field, 0x8001 | 0x8020 | 0x8021 | 0x8030),
        0x0124 => field != 0x8030,
        0xA700 => matches!(field, 0x8001 | 0x8020),
        0xA701 | 0xA702 | 0xA801 | 0xB000 => field == 0x8021,
        0xA900 | 0xC000 => matches!(field, 0x8001 | 0x8020 | 0x8021),
        0xC001 => field == 0x8001,
        0xFF00 | 0xFE00 => matches!(field, 0x8020 | 0x8021),
        0xFF01 => field == 0x8020,
        _ => false,
    }
}

/// Whether more answers follow one with this status.
pub fn is_pending(status: u16) -> bool {
    matches!(status, 0xFF00 | 0xFF01)
}

#[cfg(test)]
pub const RULES: &[Rule] = &[
    LENGTHS,
    RESERVED,
    ORDER,
    ITEM_COUNT,
    LENGTH,
    VERSION,
    UID_PADDING,
    COPIED,
    MAXIMUM,
    LAST_PIECE,
    PIECE_ORDER,
    ONE_CONTEXT,
    ONE_MESSAGE,
    EVEN,
    MERGED,
    EMPTY,
    CONTROL_BITS,
    CLOSES,
    AFTER_RELEASE,
    RETRIES,
    AE_TITLE,
    ANSWERS,
    CHOICE,
    REFUSED_SYNTAX,
    IDS,
    DEFAULT_SYNTAX,
    LOSSLESS_JPEG,
    ACCEPTED_CONTEXT,
    OPTIONS,
    UNASKED,
    NAME,
    READABLE,
    ELEMENT_ORDER,
    EVEN_VALUES,
    GROUP_LENGTH,
    NO_DATASET,
    DATASET_TYPE,
    COMMENT,
    ONCE,
    SAME_REQUEST,
    COPIED_UIDS,
    STATUS,
    FILE_ELEMENTS,
    ELEMENTS,
];

/// A command, with its dataset if it has one.
#[derive(Debug, Default)]
pub struct Message {
    pub context: u8,
    pub command: Vec<u8>,
    pub dataset: Vec<u8>,
}

/// Looks at one connection.
pub struct Inspector {
    /// That we announced. 0 is no maximum.
    maximum: u32,
    pub broken: BTreeSet<Rule>,
    /// What came of the message that isn't complete yet, and whether its command is.
    part: Option<(Message, bool)>,
    /// Whether it asked for the release.
    is_leaving: bool,
    /// The IDs of the accepted contexts, once there is an answer.
    pub accepted: Option<Vec<u8>>,
    /// Our requests that have no final answer yet.
    pub open: Vec<Message>,
    /// Whether its last message said that it has no dataset.
    had_no_dataset: bool,
}

/// A presentation context with the names in it.
struct Context<'a> {
    id: u8,
    result: u8,
    class: Option<&'a [u8]>,
    syntaxes: Vec<&'a [u8]>,
}

/// The contexts of an A-ASSOCIATE-RQ or -AC, and the sub-items of its user information. What
/// can't be read is left out.
fn contents(pdu: &[u8]) -> (Vec<Context<'_>>, Vec<Item<'_>>) {
    let all = pdu.get(ITEMS..).and_then(items).unwrap_or_default();
    let contexts = all
        .iter()
        .filter(|it| [OFFERED, ANSWERED].contains(&it.kind));
    let contexts = contexts.filter_map(|it| {
        let (fields, parts) = it.contents.split_first_chunk::<4>()?;
        let parts = items(parts)?;
        let of = |kind| {
            let names = parts.iter().filter(move |it| it.kind == kind);
            names.map(|it| trimmed(it.contents))
        };
        Some(Context {
            id: fields[0],
            result: fields[2],
            class: of(ABSTRACT_SYNTAX).next(),
            syntaxes: of(TRANSFER_SYNTAX).collect(),
        })
    });
    let contexts = contexts.collect();
    let user = all.iter().find(|it| it.kind == USER_INFORMATION);
    let user = user.and_then(|it| items(it.contents));
    (contexts, user.unwrap_or_default())
}

impl Inspector {
    pub fn new(maximum: u32) -> Self {
        Self {
            maximum,
            broken: BTreeSet::new(),
            part: None,
            is_leaving: false,
            accepted: None,
            open: Vec::new(),
            had_no_dataset: false,
        }
    }

    fn check(&mut self, is_kept: bool, rule: Rule) {
        if !is_kept {
            self.broken.insert(rule);
        }
    }

    /// Takes a whole PDU. `request` is the A-ASSOCIATE-RQ that we sent, if we did.
    pub fn pdu(&mut self, pdu: &[u8], request: &[u8]) {
        let contents = &pdu[HEADER..];
        self.check(pdu[1] == 0, RESERVED);
        self.check(!(self.is_leaving && pdu[0] == DATA), AFTER_RELEASE);
        self.is_leaving |= pdu[0] == RELEASE;
        match pdu[0] {
            REQUEST | ACCEPT if pdu.len() < ITEMS => self.check(false, LENGTH),
            REQUEST => {
                self.check(pdu[8..10] == [0; 2] && pdu[42..ITEMS] == [0; 32], RESERVED);
                self.check(pdu[7] & 1 == 1, VERSION);
                self.items(&pdu[ITEMS..], OFFERED);
                self.offer(pdu);
            }
            ACCEPT => {
                self.check(pdu[8..10] == [0; 2], RESERVED);
                self.check(pdu[7] & 1 == 1, VERSION);
                self.check(request.get(10..ITEMS) == Some(&pdu[10..ITEMS]), COPIED);
                self.items(&pdu[ITEMS..], ANSWERED);
                self.answer(pdu, request);
            }
            REJECT | RELEASE | RELEASED | ABORT if contents.len() != 4 => self.check(false, LENGTH),
            RELEASE | RELEASED => self.check(contents == [0; 4], RESERVED),
            REJECT => self.check(contents[0] == 0, RESERVED),
            ABORT => self.check(contents[..2] == [0; 2], RESERVED),
            _ => {}
        }
    }

    fn offer(&mut self, request: &[u8]) {
        for title in request[10..42].chunks(16) {
            let is_allowed = |&byte: &u8| (b' '..=b'~').contains(&byte) && byte != b'\\';
            let is_empty = title.trim_ascii().is_empty();
            self.check(!is_empty && title.iter().all(is_allowed), AE_TITLE);
        }
        let (contexts, user) = contents(request);
        let ids = BTreeSet::from_iter(contexts.iter().map(|it| it.id));
        let are_odd = ids.iter().all(|id| id % 2 == 1);
        self.check(are_odd && ids.len() == contexts.len(), IDS);
        for context in &contexts {
            let offers = |syntax: &str| {
                let same = contexts.iter().filter(|it| it.class == context.class);
                let mut syntaxes = same.flat_map(|it| &it.syntaxes);
                syntaxes.any(|it| *it == syntax.as_bytes())
            };
            self.check(offers("1.2.840.10008.1.2"), DEFAULT_SYNTAX);
            let needs_usual = offers("1.2.840.10008.1.2.4.57");
            let is_right = !needs_usual || offers("1.2.840.10008.1.2.4.70");
            self.check(is_right, LOSSLESS_JPEG);
        }
        self.name(&user);
    }

    fn answer(&mut self, answer: &[u8], request: &[u8]) {
        let (offers, asked) = contents(request);
        let (answers, user) = contents(answer);
        // An ID that we sent twice needs one answer.
        let ids = BTreeSet::from_iter(offers.iter().map(|it| it.id));
        let answered = BTreeSet::from_iter(answers.iter().map(|it| it.id));
        self.check(ids == answered && answers.len() == answered.len(), ANSWERS);
        for answer in &answers {
            let Some(offer) = offers.iter().find(|it| it.id == answer.id) else {
                continue;
            };
            let syntax = answer.syntaxes.first();
            if answer.result == 0 {
                self.check(syntax.is_some_and(|it| offer.syntaxes.contains(it)), CHOICE);
            } else if let Some(first) = offer.syntaxes.first() {
                self.check(syntax == Some(first), REFUSED_SYNTAX);
            }
        }
        let accepted = answers.iter().filter(|it| it.result == 0);
        self.accepted = Some(accepted.map(|it| it.id).collect());
        for it in &user {
            let option = match it.kind {
                IDENTITY_ANSWER => IDENTITY,
                ASYNCHRONOUS | ROLES | EXTENDED => it.kind,
                _ => continue,
            };
            let was_asked = asked.iter().any(|it| it.kind == option);
            self.check(false, if was_asked { OPTIONS } else { UNASKED });
        }
        self.name(&user);
    }

    fn name(&mut self, user: &[Item]) {
        let mut names = user.iter().filter(|it| it.kind == VERSION_NAME);
        let is_right = names.all(|it| (1..=16).contains(&it.contents.len()));
        self.check(is_right, NAME);
    }

    /// `contexts` is the kind of item that they are in.
    fn items(&mut self, bytes: &[u8], contexts: u8) {
        let Some(all) = self.read(bytes) else { return };
        let of = |kind| all.iter().filter(move |item| item.kind == kind);
        let is_known =
            |it: &Item| [APPLICATION_CONTEXT, contexts, USER_INFORMATION].contains(&it.kind);
        self.check(
            of(APPLICATION_CONTEXT).count() == 1
                && of(USER_INFORMATION).count() == 1
                // The answer may have none if the request had none.
                && (contexts == ANSWERED || of(contexts).count() > 0)
                && all.iter().all(is_known),
            ITEM_COUNT,
        );
        of(APPLICATION_CONTEXT).for_each(|it| self.uid(it));
        for context in of(contexts) {
            let Some((fields, parts)) = context.contents.split_first_chunk::<4>() else {
                self.check(false, LENGTHS);
                continue;
            };
            let [_, one, result, other] = *fields;
            // The result is reserved in an offer.
            let result = if contexts == OFFERED { result } else { 0 };
            self.check([one, result, other] == [0; 3], RESERVED);
            let is_refused = contexts == ANSWERED && fields[2] != 0;
            let Some(parts) = self.read(parts) else {
                continue;
            };
            let count = |kind| parts.iter().filter(|it| it.kind == kind).count();
            let (names, syntaxes) = (count(ABSTRACT_SYNTAX), count(TRANSFER_SYNTAX));
            let is_right = match contexts {
                OFFERED => names == 1 && syntaxes > 0,
                _ => names == 0 && (syntaxes == 1 || is_refused),
            };
            self.check(is_right && names + syntaxes == parts.len(), ITEM_COUNT);
            // The value means nothing if the context is refused.
            if !is_refused {
                parts.iter().for_each(|it| self.uid(it));
            }
        }
        for information in of(USER_INFORMATION) {
            let Some(parts) = self.read(information.contents) else {
                continue;
            };
            let count = |kind| parts.iter().filter(|it| it.kind == kind).count();
            self.check(
                count(MAXIMUM_LENGTH) == 1 && count(CLASS_UID) == 1,
                ITEM_COUNT,
            );
            let class = parts.iter().filter(|it| it.kind == CLASS_UID);
            class.for_each(|it| self.uid(it));
        }
    }

    /// The items in there, if their lengths fit.
    fn read<'a>(&mut self, bytes: &'a [u8]) -> Option<Vec<Item<'a>>> {
        let items = items(bytes);
        self.check(items.is_some(), LENGTHS);
        let items = items?;
        self.check(items.iter().all(|it| it.reserved == 0), RESERVED);
        self.check(items.is_sorted_by_key(|it| it.kind), ORDER);
        Some(items)
    }

    fn uid(&mut self, item: &Item) {
        let is_padded = matches!(item.contents.last(), Some(0 | b' '));
        self.check(!is_padded, UID_PADDING);
    }

    /// Takes a whole P-DATA-TF, and returns the messages that it completes.
    pub fn data(&mut self, pdu: &[u8]) -> Vec<Message> {
        let contents = &pdu[HEADER..];
        let is_short = u32::try_from(contents.len()).is_ok_and(|length| length <= self.maximum);
        self.check(self.maximum == 0 || is_short, MAXIMUM);
        let pdvs = pdvs(contents).filter(|pdvs| !pdvs.is_empty());
        self.check(pdvs.is_some(), LENGTHS);
        let mut complete = Vec::new();
        let mut before = None;
        for pdv in pdvs.unwrap_or_default() {
            self.check(pdv.data.len().is_multiple_of(2), EVEN);
            self.check(!pdv.data.is_empty(), EMPTY);
            self.check(pdv.control & !(COMMAND | LAST) == 0, CONTROL_BITS);
            self.check(before != Some(pdv.control & COMMAND), MERGED);
            self.check(complete.is_empty(), ONE_MESSAGE);
            before = Some(pdv.control & COMMAND);
            let accepted = self.accepted.as_ref();
            let is_accepted = accepted.is_none_or(|ids| ids.contains(&pdv.context));
            self.check(is_accepted, ACCEPTED_CONTEXT);

            let is_command = pdv.control & COMMAND != 0;
            let (mut message, has_command) = self.part.take().unwrap_or_else(|| {
                let context = pdv.context;
                let message = Message {
                    context,
                    ..Message::default()
                };
                (message, false)
            });
            self.check(pdv.context == message.context, ONE_CONTEXT);
            let is_extra = !is_command && !has_command && self.had_no_dataset;
            self.check(!is_extra, NO_DATASET);
            self.check(is_command != has_command || is_extra, PIECE_ORDER);
            let part = match is_command {
                true => &mut message.command,
                false => &mut message.dataset,
            };
            part.extend(pdv.data);
            let is_last = pdv.control & LAST != 0;
            if is_command {
                // The command says by itself how long it is.
                let length = value(&message.command, 0);
                let length = length.and_then(|it| Some(u32::from_le_bytes(it.try_into().ok()?)));
                let is_whole = length.is_some_and(|length| {
                    u32::try_from(message.command.len()).is_ok_and(|it| it == length + 12)
                });
                self.check(is_whole == is_last, LAST_PIECE);
            }
            let has_dataset = number(&message.command, 0x0800).is_some_and(|kind| kind != 0x0101);
            if is_last && !(is_command && has_dataset) {
                self.had_no_dataset = is_command;
                self.message(&message);
                complete.push(message);
            } else {
                self.part = Some((message, has_command || is_last));
            }
        }
        complete
    }

    /// Checks the contents of a complete message.
    fn message(&mut self, message: &Message) {
        let command = &message.command;
        if command.is_empty() {
            return;
        }
        let first = elements(&message.dataset).and_then(|it| Some(it.first()?.0.0));
        self.check(first != Some(0x0002), FILE_ELEMENTS);
        let elements = elements(command).filter(|it| it.iter().all(|((group, _), _)| *group == 0));
        self.check(elements.is_some(), READABLE);
        let Some(elements) = elements else { return };
        let numbers = Vec::from_iter(elements.iter().map(|((_, number), _)| *number));
        self.check(numbers.is_sorted_by(|one, next| one < next), ELEMENT_ORDER);
        let is_even = |(_, value): &(_, &[u8])| value.len().is_multiple_of(2);
        self.check(elements.iter().all(is_even), EVEN_VALUES);
        let length = u32::try_from(command.len()).unwrap_or(u32::MAX);
        let length = length.saturating_sub(12).to_le_bytes();
        self.check(elements[0] == ((0, 0), &length[..]), GROUP_LENGTH);
        let kind = number(command, 0x0800);
        self.check(matches!(kind, None | Some(0x0001 | 0x0101)), DATASET_TYPE);
        let comment = value(command, 0x0902).unwrap_or_default();
        let is_short = comment.trim_ascii_end().len() <= 64;
        self.check(is_short && comment.is_ascii(), COMMENT);

        let Some(field) = number(command, 0x0100) else {
            return self.check(false, ELEMENTS);
        };
        let (required, others) = elements_of(field);
        let may_be_there = |number: &u16| {
            required.contains(number) || others.is_none_or(|others| others.contains(number))
        };
        let has_all = required.iter().all(|it| numbers.contains(it));
        self.check(has_all && numbers.iter().all(may_be_there), ELEMENTS);
        if field & 0x8000 != 0 {
            self.answer_to(message, field);
        }
    }

    /// Checks an answer against the requests that are open.
    fn answer_to(&mut self, answer: &Message, field: u16) {
        let id = number(&answer.command, 0x0120);
        let request = self.open.iter().position(|request| {
            request.context == answer.context
                && number(&request.command, 0x0110) == id
                && number(&request.command, 0x0100) == Some(field & 0x7FFF)
        });
        let status = number(&answer.command, 0x0900).unwrap_or_default();
        self.check(is_in_table(field, status), STATUS);
        let Some(request) = request else {
            return self.check(
                false,
                if self.open.is_empty() {
                    ONCE
                } else {
                    SAME_REQUEST
                },
            );
        };
        let asked = &self.open[request].command;
        let is_copied = [0x0002, 0x1000].iter().all(|&uid| {
            let asked = value(asked, uid).map(trimmed);
            asked.is_none() || value(&answer.command, uid).map(trimmed) == asked
        });
        self.check(is_copied, COPIED_UIDS);
        if !is_pending(status) {
            self.open.remove(request);
        }
    }

    /// Takes what we send, to know what it has to answer.
    pub fn sent(&mut self, mut bytes: &[u8]) {
        // It only puts our messages together. What is wrong with them is so on purpose.
        let mut reader = Self::new(0);
        while let Some((header, rest)) = bytes.split_first_chunk::<HEADER>() {
            let length = u32::from_be_bytes([header[2], header[3], header[4], header[5]]);
            let length = usize::try_from(length).unwrap_or(usize::MAX);
            let Some((_, rest)) = rest.split_at_checked(length) else {
                return;
            };
            if header[0] == DATA {
                let messages = reader.data(&bytes[..HEADER + length]);
                // A C-CANCEL gets no answer.
                let is_request = |it: &Message| {
                    number(&it.command, 0x0100).is_some_and(|it| it & 0x8000 == 0 && it != 0x0FFF)
                };
                self.open.extend(messages.into_iter().filter(is_request));
            }
            bytes = rest;
        }
    }

    /// The message that isn't complete yet, once its command is.
    pub fn begun(&self) -> Option<&Message> {
        let (message, has_command) = self.part.as_ref()?;
        has_command.then_some(message)
    }

    /// Whether a message has begun, but isn't complete.
    pub fn is_halfway(&self) -> bool {
        self.part.is_some()
    }
}
