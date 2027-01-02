//! Checks every byte that the PACS sends against `docs/dev/dimse/pdus.md`.

use std::collections::BTreeSet;

use super::bytes::{
    ABORT, ABSTRACT_SYNTAX, ACCEPT, ANSWERED, APPLICATION_CONTEXT, CLASS_UID, COMMAND, DATA,
    HEADER, ITEMS, Item, LAST, MAXIMUM_LENGTH, OFFERED, REJECT, RELEASE, RELEASED, REQUEST,
    TRANSFER_SYNTAX, USER_INFORMATION, items, number, pdvs,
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

/// It is the only one that `Inspector` doesn't look for.
pub const CLOSES: Rule = rule(
    "DIMSE-CON-001",
    "didn't close the connection after we answered its release",
);
pub const AFTER_RELEASE: Rule = rule("DIMSE-CON-014", "sent data after it asked for a release");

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
}

impl Inspector {
    pub fn new(maximum: u32) -> Self {
        Self {
            maximum,
            broken: BTreeSet::new(),
            part: None,
            is_leaving: false,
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
            }
            ACCEPT => {
                self.check(pdu[8..10] == [0; 2], RESERVED);
                self.check(pdu[7] & 1 == 1, VERSION);
                self.check(request.get(10..ITEMS) == Some(&pdu[10..ITEMS]), COPIED);
                self.items(&pdu[ITEMS..], ANSWERED);
            }
            REJECT | RELEASE | RELEASED | ABORT if contents.len() != 4 => self.check(false, LENGTH),
            RELEASE | RELEASED => self.check(contents == [0; 4], RESERVED),
            REJECT => self.check(contents[0] == 0, RESERVED),
            ABORT => self.check(contents[..2] == [0; 2], RESERVED),
            _ => {}
        }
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
            self.check(is_command != has_command, PIECE_ORDER);
            let part = match is_command {
                true => &mut message.command,
                false => &mut message.dataset,
            };
            part.extend(pdv.data);
            let is_last = pdv.control & LAST != 0;
            if is_command {
                // The command says by itself how long it is.
                let length = super::bytes::value(&message.command, 0);
                let length = length.and_then(|it| Some(u32::from_le_bytes(it.try_into().ok()?)));
                let is_whole = length.is_some_and(|length| {
                    u32::try_from(message.command.len()).is_ok_and(|it| it == length + 12)
                });
                self.check(is_whole == is_last, LAST_PIECE);
            }
            let has_dataset = number(&message.command, 0x0800).is_some_and(|kind| kind != 0x0101);
            if is_last && !(is_command && has_dataset) {
                complete.push(message);
            } else {
                self.part = Some((message, has_command || is_last));
            }
        }
        complete
    }

    /// Whether a message has begun, but isn't complete.
    pub fn is_halfway(&self) -> bool {
        self.part.is_some()
    }
}
