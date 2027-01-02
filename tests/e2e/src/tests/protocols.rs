//! A PACS that keeps to `docs/dev/dimse/pdus.md`, byte by byte, or breaks it on purpose.

use std::{
    collections::BTreeSet,
    io::{Read, Write},
    net::{Shutdown, SocketAddr},
    sync::Mutex,
};

use super::*;
use protocol::{
    Rule,
    bytes::{self, number, *},
    inspect::{self, Inspector, Message},
};

const MAXIMUM: u32 = 16_384;
/// For all PDUs but P-DATA-TFs.
const LIMIT: u32 = 1 << 20;
const IMPLICIT: &[u8] = b"1.2.840.10008.1.2";
const EXPLICIT: &[u8] = b"1.2.840.10008.1.2.1";
const BIG_ENDIAN: &[u8] = b"1.2.840.10008.1.2.2";
const CT_IMAGES: &[u8] = b"1.2.840.10008.5.1.4.1.1.2";
const PRINTING: &[u8] = b"1.2.840.10008.5.1.1.9";
/// Not for images, so they have no compression.
const PLAIN: &[&[u8]] = &[
    b"1.2.840.10008.1.1",
    b"1.2.840.10008.5.1.4.1.2.1.1",
    b"1.2.840.10008.5.1.4.1.2.1.2",
    b"1.2.840.10008.5.1.4.1.2.2.1",
    b"1.2.840.10008.5.1.4.1.2.2.2",
];

/// Whether it is one of those that `docs/dev/dimse/negotiation.md` wants for images, without
/// Big Endian.
fn is_for_images(syntax: &[u8]) -> bool {
    let syntax = std::str::from_utf8(syntax).unwrap();
    let Some(end) = syntax.strip_prefix("1.2.840.10008.1.2") else {
        return false;
    };
    let parts = Vec::from_iter(end.split('.').skip(1).map(|it| it.parse::<u32>().unwrap()));
    match parts[..] {
        [] | [1 | 5] | [1, 98 | 99] | [8, 1] | [4, 100..=106, 1] => true,
        [4, last] => matches!(
            last,
            50 | 51 | 57 | 70 | 80 | 81 | 90..=93 | 100..=108 | 110..=112 | 201..=203
        ),
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Fault {
    Nothing,
    /// Answers every request with a failure, and sends wrong images.
    Fails,
    /// Never says that something is wrong. It closes, or goes on.
    Careless,
    /// Takes only what it would send itself.
    Picky,
    /// Takes what one read returns for a whole PDU.
    ReadsOnce,
    /// Goes on after an abort or a rejection, and doesn't answer a release that comes first.
    Deaf,
    /// Closes the connection right after it answered a release.
    Hasty,
    /// Takes Big Endian if it can, and otherwise the last transfer syntax that it knows.
    OddTaste,
    /// Knows only C-ECHO and CT images without compression, and each SOP class of images once.
    Basic,
    /// Takes the first answer for that to its first context.
    ByPosition,
    Breaks(Rule),
}

struct Server {
    fault: Fault,
    harness: SocketAddr,
    /// The last one.
    image: Mutex<Message>,
}

/// How a side ends the association because of the other.
enum Stop {
    Abort(u8, u8),
    Reject(u8, u8, u8),
    /// The other side is gone.
    Gone,
}

use Stop::{Abort, Gone, Reject};

/// What the other side announced, and the contexts that we use with it.
struct Open {
    maximum: u32,
    contexts: Vec<u8>,
}

fn abort_for(reason: u8) -> Stop {
    Abort(2, reason)
}

impl Server {
    fn breaks(&self, rule: Rule) -> bool {
        self.fault == Fault::Breaks(rule)
    }

    /// Reads a PDU of these types. Any other is unexpected.
    fn read(&self, stream: &mut TcpStream) -> Result<Vec<u8>, Stop> {
        let mut pdu = vec![0; HEADER];
        if self.fault == Fault::ReadsOnce {
            pdu.resize(1 << 16, 0);
            let length = stream.read(&mut pdu).map_err(|_| Gone)?;
            pdu.truncate(length);
            let is_whole = length >= HEADER && pdu[2..HEADER] == size(length - HEADER);
            return if is_whole { Ok(pdu) } else { Err(Gone) };
        }
        stream.read_exact(&mut pdu).map_err(|_| Gone)?;
        let length = u32::from_be_bytes(pdu[2..HEADER].try_into().unwrap());
        let is_possible = match pdu[0] {
            REQUEST | ACCEPT => (68..=LIMIT).contains(&length),
            DATA => (6..=MAXIMUM).contains(&length),
            RELEASE | RELEASED => length <= LIMIT,
            REJECT | ABORT => length == 4,
            _ => return Err(abort_for(1)),
        };
        if !is_possible {
            return Err(abort_for(6));
        }
        pdu.resize(HEADER + usize::try_from(length).unwrap(), 0);
        stream.read_exact(&mut pdu[HEADER..]).map_err(|_| Gone)?;
        Ok(pdu)
    }

    fn serve(&self, mut stream: TcpStream) {
        dimse::send_at_once(&stream);
        let Err(stop) = self.talk(&mut stream) else {
            return;
        };
        let last = match stop {
            _ if self.fault == Fault::Careless => return,
            Abort(source, reason) => pdu(ABORT, &[0, 0, source, reason]),
            Reject(result, source, reason) => pdu(REJECT, &[0, result, source, reason]),
            Gone => return,
        };
        let _ = stream.write_all(&last);
        // To close with bytes that nobody has read would drop what we sent.
        let _ = stream.shutdown(Shutdown::Write);
        let _ = stream.set_read_timeout(Some(TIMEOUT));
        let _ = std::io::copy(&mut stream, &mut std::io::sink());
    }

    fn talk(&self, stream: &mut TcpStream) -> Result<(), Stop> {
        // Before the association, the state table has the same answer to everything wrong.
        let before = |stop| match stop {
            Abort(..) => Abort(0, 0),
            stop => stop,
        };
        let request = self.read(stream).map_err(before)?;
        match request[0] {
            REQUEST if request[7] & 1 == 0 => return Err(Reject(1, 2, 2)),
            REQUEST => {}
            ABORT => return self.end(stream),
            _ => return Err(Abort(0, 0)),
        }
        let (open, answer) = self.open(&request).map_err(before)?;
        write(stream, &answer)?;
        let mut messages = Messages::default();
        let mut has_answered = false;
        loop {
            let received = self.read(stream)?;
            match received[0] {
                DATA => {
                    for message in messages.take(&received, &open, self.fault)? {
                        self.answer(stream, &message, &open)?;
                        has_answered = true;
                    }
                }
                RELEASE if messages.has_begun => return Err(Abort(0, 0)),
                RELEASE if self.fault == Fault::Deaf && !has_answered => {}
                RELEASE => {
                    if self.fault == Fault::Picky && received[1] != 0 {
                        return Err(Gone);
                    }
                    let length = if self.breaks(inspect::LENGTH) { 5 } else { 4 };
                    write(stream, &pdu(RELEASED, &vec![0; length]))?;
                    return self.wait_for_close(stream);
                }
                ABORT => return self.end(stream),
                _ => return Err(abort_for(2)),
            }
        }
    }

    fn wait_for_close(&self, stream: &mut TcpStream) -> Result<(), Stop> {
        if self.fault == Fault::Hasty {
            return Ok(());
        }
        loop {
            match self.read(stream)?[0] {
                ABORT => return self.end(stream),
                REQUEST => return Err(abort_for(2)),
                _ => {}
            }
        }
    }

    /// The other side said that it is over.
    fn end(&self, stream: &mut TcpStream) -> Result<(), Stop> {
        if self.fault == Fault::Deaf {
            let _ = std::io::copy(stream, &mut std::io::sink());
        }
        Ok(())
    }

    /// Our A-ASSOCIATE-AC.
    fn open(&self, request: &[u8]) -> Result<(Open, Vec<u8>), Stop> {
        let (user, contexts) = self.parts(request, OFFERED)?;
        let all = items(&request[ITEMS..]).unwrap();
        let name = all.iter().find(|it| it.kind == APPLICATION_CONTEXT);
        if name_of(name.unwrap()) != b"1.2.840.10008.3.1.1.1" {
            return Err(Reject(1, 1, 2));
        }
        let title = |at: usize| request[at..at + 16].trim_ascii();
        if title(10) != b"FAKE" {
            return Err(Reject(1, 1, 7));
        }
        if title(26) != b"DAMSEL_E2E" {
            return Err(Reject(1, 1, 3));
        }
        let maximum = maximum(&user)?;
        if (1..8).contains(&maximum) {
            return Err(Reject(1, 1, 1));
        }
        let mut accepted = Vec::new();
        let mut answers = Vec::new();
        for (index, (id, parts)) in contexts.iter().enumerate() {
            let choice = self.choose(parts, &contexts, index);
            if choice.is_ok() {
                accepted.push(*id);
            }
            let result = choice.err().unwrap_or(0);
            let offered = parts.iter().find(|it| it.kind == TRANSFER_SYNTAX);
            let first = offered.map_or(IMPLICIT, name_of);
            let mut name = choice.unwrap_or(first).to_vec();
            if result == 0 && self.breaks(inspect::CHOICE) {
                name = b"2.25.99999".to_vec();
            }
            if self.breaks(inspect::UID_PADDING) {
                name.push(0);
            }
            let mut syntax = item(TRANSFER_SYNTAX, &name);
            if result != 0 && self.breaks(inspect::REFUSED_SYNTAX) {
                syntax.clear();
            }
            if self.breaks(inspect::LENGTHS) {
                syntax = item_with(TRANSFER_SYNTAX, 0, 99, IMPLICIT);
            }
            answers.push(item(
                ANSWERED,
                &[&[*id, 0, result, 0], &syntax[..]].concat(),
            ));
        }
        if self.breaks(inspect::ANSWERS) {
            answers.push(answers[0].clone());
        }
        let mut parts = vec![
            item(APPLICATION_CONTEXT, b"1.2.840.10008.3.1.1.1"),
            answers.concat(),
            self.our_user(Some(&user)),
        ];
        if self.breaks(inspect::ITEM_COUNT) {
            parts.remove(0);
        }
        if self.breaks(inspect::ORDER) {
            parts.reverse();
        }
        let mut copied = request[10..ITEMS].to_vec();
        if self.breaks(inspect::COPIED) {
            copied[40..].fill(0);
        }
        let version = if self.breaks(inspect::VERSION) { 2 } else { 1 };
        let contents = [&[0, version, 0, 0], &copied[..], &parts.concat()].concat();
        let open = Open {
            maximum,
            contexts: accepted,
        };
        Ok((open, pdu(ACCEPT, &contents)))
    }

    /// The transfer syntax for one of the offered contexts, or the result that refuses it.
    fn choose<'a>(
        &self,
        parts: &[Item<'a>],
        contexts: &[(u8, Vec<Item>)],
        index: usize,
    ) -> Result<&'a [u8], u8> {
        fn syntaxes<'a>(parts: &[Item<'a>]) -> Vec<&'a [u8]> {
            let syntaxes = parts.iter().filter(|it| it.kind == TRANSFER_SYNTAX);
            syntaxes.map(name_of).collect()
        }
        let class_of = |parts: &[Item]| {
            let class = parts.iter().find(|it| it.kind == ABSTRACT_SYNTAX);
            class.map(|it| name_of(it).to_vec())
        };
        if self.fault == Fault::Careless {
            return Ok(IMPLICIT);
        }
        let class = class_of(parts).ok_or(3)?;
        let is_uid = class.iter().all(|it| it.is_ascii_digit() || *it == b'.');
        if !is_uid || class == PRINTING {
            return Err(3);
        }
        let is_plain = PLAIN.contains(&&class[..]);
        let is_basic = self.fault == Fault::Basic;
        let mut before = contexts[..index].iter();
        if is_basic && class != PLAIN[0] {
            if class != CT_IMAGES {
                return Err(3);
            }
            if before.any(|(_, parts)| class_of(parts).as_ref() == Some(&class)) {
                return Err(4);
            }
        }
        let takes = |syntax: &[u8]| match is_plain || is_basic {
            true => [IMPLICIT, EXPLICIT].contains(&syntax),
            false => !syntax.contains(&b' ') && is_for_images(syntax),
        };
        let offered = syntaxes(parts);
        let big = offered.iter().find(|it| **it == BIG_ENDIAN);
        let big = big.filter(|_| !is_plain && !is_basic);
        let mut taken = offered.iter().filter(|it| takes(it));
        if self.fault == Fault::OddTaste {
            return big.or(taken.next_back()).copied().ok_or(4);
        }
        let mut same = contexts
            .iter()
            .filter(|(_, parts)| class_of(parts).as_ref() == Some(&class));
        let has_better = same.any(|(_, parts)| syntaxes(parts).iter().any(|it| takes(it)));
        let big = big.filter(|_| !has_better);
        taken.next().or(big).copied().ok_or(4)
    }

    /// The items of the user information, and those of each context with its ID.
    #[expect(clippy::type_complexity, reason = "it is only for here")]
    fn parts<'a>(
        &self,
        pdu: &'a [u8],
        context: u8,
    ) -> Result<(Vec<Item<'a>>, Vec<(u8, Vec<Item<'a>>)>), Stop> {
        let all = items(&pdu[ITEMS..]).ok_or(abort_for(6))?;
        let of = |kind| all.iter().filter(move |it| it.kind == kind);
        if one(&all, APPLICATION_CONTEXT)?.is_none()
            || context == OFFERED && of(context).count() == 0
        {
            return Err(abort_for(5));
        }
        let mut contexts = Vec::<(u8, Vec<Item>)>::new();
        for it in of(context) {
            let mut before = of(context).take_while(|other| !std::ptr::eq(*other, it));
            if before.any(|other| other.contents == it.contents) {
                continue;
            }
            let (fields, parts) = it.contents.split_at_checked(4).ok_or(abort_for(6))?;
            let parts = items(parts).ok_or(abort_for(6))?;
            let count = |kind| parts.iter().filter(|it| it.kind == kind).count();
            if count(TRANSFER_SYNTAX) == 0 && context == ANSWERED
                || one(&parts, ABSTRACT_SYNTAX)?.is_some() && context == ANSWERED
                || contexts.iter().any(|(id, _)| *id == fields[0])
            {
                return Err(abort_for(5));
            }
            contexts.push((fields[0], parts));
        }
        let user = one(&all, USER_INFORMATION)?.map_or(&[][..], |it| it.contents);
        let user = items(user).ok_or(abort_for(6))?;
        if self.fault == Fault::Picky {
            let every = || {
                let inner = contexts.iter().flat_map(|(_, parts)| parts);
                all.iter().chain(inner).chain(&user)
            };
            let known = [
                0x10, 0x20, 0x21, 0x30, 0x40, 0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58,
            ];
            let is_right = |it: &Item| {
                it.reserved == 0 && known.contains(&it.kind) && it.contents.last() != Some(&0)
            };
            let mut lists = contexts.iter().map(|(_, parts)| parts).chain([&all, &user]);
            if !every().all(|it| is_right(it) || it.kind == MAXIMUM_LENGTH)
                || !lists.all(|list| list.is_sorted_by_key(|it| it.kind))
            {
                return Err(Gone);
            }
        }
        Ok((user, contexts))
    }

    /// `asked` is what the other side sent, if this is an answer.
    fn our_user(&self, asked: Option<&[Item]>) -> Vec<u8> {
        let mut parts = vec![
            item(MAXIMUM_LENGTH, &MAXIMUM.to_be_bytes()),
            item(CLASS_UID, b"2.25.7"),
        ];
        let window = |it: &Item| it.kind == ASYNCHRONOUS;
        let breaks = match asked.map(|it| it.iter().any(window)) {
            Some(true) => self.breaks(inspect::OPTIONS),
            Some(false) => self.breaks(inspect::UNASKED),
            None => false,
        };
        if breaks {
            parts.push(item(ASYNCHRONOUS, &[0, 1, 0, 1]));
        }
        if self.breaks(inspect::NAME) {
            parts.push(item(VERSION_NAME, &[b'A'; 17]));
        }
        item(USER_INFORMATION, &parts.concat())
    }

    fn answer(&self, stream: &mut TcpStream, request: &Message, open: &Open) -> Result<(), Stop> {
        if contradicts_itself(&request.command) {
            return Err(Abort(0, 0));
        }
        let field = number(&request.command, 0x0100).unwrap();
        let mut status: u16 = if self.fault == Fault::Fails {
            0x0110
        } else {
            0
        };
        match field {
            0x0030 => {}
            0x0001 => {
                // The check can't go on without it.
                status = 0;
                let (command, dataset) = (request.command.clone(), request.dataset.clone());
                let context = request.context;
                *self.image.lock().unwrap() = Message {
                    context,
                    command,
                    dataset,
                };
            }
            0x0021 => self.send_image(),
            _ => panic!("{field:04X}"),
        }
        let response = command(&[
            (0x0002, value(&request.command, 0x0002).unwrap()),
            (0x0100, &(field | 0x8000).to_le_bytes()),
            (0x0120, value(&request.command, 0x0110).unwrap()),
            (0x0800, &0x0101_u16.to_le_bytes()),
            (0x0900, &status.to_le_bytes()),
        ]);
        let (half, rest) = response.split_at(20);
        let id = request.context;
        let all = match () {
            () if self.breaks(inspect::LAST_PIECE) => {
                vec![pdv(id, COMMAND | LAST, half), pdv(id, COMMAND | LAST, rest)]
            }
            () if self.breaks(inspect::MERGED) => {
                let both = [pdv(id, COMMAND, half), pdv(id, COMMAND | LAST, rest)];
                vec![both.concat()]
            }
            () if self.breaks(inspect::ONE_MESSAGE) => {
                vec![pdv(id, COMMAND | LAST, &response).repeat(2)]
            }
            () if self.breaks(inspect::CONTROL_BITS) => vec![pdv(id, 0x83, &response)],
            () => self.cut(id, COMMAND, &response, open.maximum),
        };
        all.iter().try_for_each(|it| self.write_data(stream, it))
    }

    fn write_data(&self, stream: &mut TcpStream, pdvs: &[u8]) -> Result<(), Stop> {
        let reserved = u8::from(self.breaks(inspect::RESERVED));
        let length = u32::try_from(pdvs.len()).unwrap();
        write(stream, &pdu_with(DATA, reserved, length, pdvs))
    }

    /// A command or dataset as one PDV for each PDU.
    fn cut(&self, id: u8, kind: u8, data: &[u8], maximum: u32) -> Vec<Vec<u8>> {
        let maximum = if maximum == 0 { MAXIMUM } else { maximum };
        let mut longest = (usize::try_from(maximum.min(MAXIMUM)).unwrap() - 6) & !1;
        if self.breaks(inspect::MAXIMUM) {
            longest += 2;
        }
        if self.breaks(inspect::EVEN) {
            longest -= 1;
        }
        let pieces = Vec::from_iter(data.chunks(longest));
        let (last, first) = pieces.split_last().unwrap();
        let mut all = Vec::from_iter(first.iter().map(|piece| pdv(id, kind, piece)));
        if self.breaks(inspect::EMPTY) {
            all.push(pdv(id, kind, last));
            all.push(pdv(id, kind | LAST, &[]));
        } else {
            all.push(pdv(id, kind | LAST, last));
        }
        all
    }

    /// Opens an association with the harness for that.
    fn send_image(&self) {
        let times = if self.breaks(inspect::RETRIES) { 2 } else { 1 };
        for _ in 0..times {
            self.send_image_once();
        }
    }

    fn send_image_once(&self) {
        let mut stream = TcpStream::connect(self.harness).unwrap();
        dimse::send_at_once(&stream);
        let Err(Abort(source, reason)) = self.try_send_image(&mut stream) else {
            return;
        };
        if self.fault != Fault::Careless {
            let _ = stream.write_all(&pdu(ABORT, &[0, 0, source, reason]));
        }
    }

    fn try_send_image(&self, stream: &mut TcpStream) -> Result<(), Stop> {
        let image = self.image.lock().unwrap();
        let class = value(&image.command, 0x0002).unwrap();
        let class = class.strip_suffix(b"\0").unwrap_or(class);
        let offer = |id, syntax| {
            let syntaxes = [item(ABSTRACT_SYNTAX, class), item(TRANSFER_SYNTAX, syntax)];
            item(OFFERED, &[&[id, 0, 0, 0], &syntaxes.concat()[..]].concat())
        };
        let mut offers = vec![offer(1, IMPLICIT), offer(3, EXPLICIT)];
        if self.breaks(inspect::DEFAULT_SYNTAX) {
            offers.remove(0);
        }
        if self.breaks(inspect::IDS) {
            offers.push(offer(4, EXPLICIT));
        }
        if self.breaks(inspect::LOSSLESS_JPEG) {
            offers.push(offer(5, b"1.2.840.10008.1.2.4.57"));
        }
        let mut titles = [b'A'; 32];
        if self.breaks(inspect::AE_TITLE) {
            titles[20] = b'\\';
        }
        let fields = [&[0, 1, 0, 0][..], &titles, &[0; 32]].concat();
        let contents = [
            fields,
            item(APPLICATION_CONTEXT, b"1.2.840.10008.3.1.1.1"),
            offers.concat(),
            self.our_user(None),
        ];
        write(stream, &pdu(REQUEST, &contents.concat()))?;
        let answer = self.read(stream)?;
        match answer[0] {
            ACCEPT => {}
            REJECT | ABORT => return self.end(stream),
            _ => return Err(abort_for(2)),
        }
        let (user, _) = self.parts(&answer, ANSWERED)?;
        let all = items(&answer[ITEMS..]).unwrap();
        let application = all.iter().find(|it| it.kind == APPLICATION_CONTEXT);
        if name_of(application.unwrap()) != b"1.2.840.10008.3.1.1.1" {
            return Err(Abort(0, 0));
        }
        let mut answers = all.iter().filter(|it| it.kind == ANSWERED);
        let ours = answers.find(|it| it.contents[0] == 1 || self.fault == Fault::ByPosition);
        let is_accepted = ours.is_some_and(|it| {
            let syntaxes = items(&it.contents[4..]).unwrap();
            it.contents[2] == 0 && name_of(&syntaxes[0]) == IMPLICIT
        });
        let maximum = maximum(&user)?;
        if (1..8).contains(&maximum) {
            return Err(Abort(0, 0));
        }

        if (is_accepted || self.fault == Fault::Careless)
            && let Some(end) = self.store_image(stream, &image, maximum)?
        {
            return Ok(end);
        }
        self.release(stream)
    }

    /// Returns something if that ended the association.
    fn store_image(
        &self,
        stream: &mut TcpStream,
        image: &Message,
        maximum: u32,
    ) -> Result<Option<()>, Stop> {
        let mut dataset = image.dataset.clone();
        if self.fault == Fault::Fails {
            *dataset.last_mut().unwrap() ^= 1;
        }
        let mut pieces = self.cut(1, COMMAND, &image.command, maximum);
        let data = self.cut(1, 0, &dataset, maximum);
        let after = pieces.len();
        pieces.extend(data);
        if self.breaks(inspect::PIECE_ORDER) {
            pieces.rotate_left(after);
        }
        if self.breaks(inspect::ONE_CONTEXT) {
            pieces.last_mut().unwrap()[4] = 3;
        }
        if self.breaks(inspect::ACCEPTED_CONTEXT) {
            pieces.iter_mut().for_each(|it| it[4] = 3);
        }
        for piece in pieces {
            self.write_data(stream, &piece)?;
        }
        let open = Open {
            maximum,
            contexts: vec![1, 3],
        };
        let mut messages = Messages::default();
        loop {
            let received = self.read(stream)?;
            match received[0] {
                DATA if messages.take(&received, &open, self.fault)?.is_empty() => {}
                DATA => return Ok(None),
                ABORT => return self.end(stream).map(Some),
                _ => return Err(abort_for(2)),
            }
        }
    }

    fn release(&self, stream: &mut TcpStream) -> Result<(), Stop> {
        write(stream, &pdu(RELEASE, &[0; 4]))?;
        if self.breaks(inspect::AFTER_RELEASE) {
            self.write_data(stream, &pdv(1, COMMAND, &[0; 4]))?;
        }
        loop {
            match self.read(stream)?[0] {
                DATA => {}
                RELEASE => write(stream, &pdu(RELEASED, &[0; 4]))?,
                RELEASED => break,
                ABORT => return self.end(stream),
                _ => return Err(abort_for(2)),
            }
        }
        if self.breaks(inspect::CLOSES) {
            let _ = std::io::copy(stream, &mut std::io::sink());
        }
        Ok(())
    }
}

fn size(length: usize) -> [u8; 4] {
    u32::try_from(length).unwrap().to_be_bytes()
}

fn write(stream: &mut TcpStream, bytes: &[u8]) -> Result<(), Stop> {
    stream.write_all(bytes).map_err(|_| Gone)
}

/// Without the NULs at the end.
fn name_of<'a>(item: &Item<'a>) -> &'a [u8] {
    let end = item.contents.iter().rposition(|&byte| byte != 0);
    &item.contents[..end.map_or(0, |end| end + 1)]
}

/// The item of this kind. Others of it must be the same.
fn one<'a, 'b>(all: &'a [Item<'b>], kind: u8) -> Result<Option<&'a Item<'b>>, Stop> {
    let mut all = all.iter().filter(|it| it.kind == kind);
    let first = all.next();
    match all.all(|it| Some(it.contents) == first.map(|it| it.contents)) {
        true => Ok(first),
        false => Err(abort_for(5)),
    }
}

/// Whether an element comes again with another value.
fn contradicts_itself(mut command: &[u8]) -> bool {
    let whole = command;
    while let Some((header, rest)) = command.split_first_chunk::<8>() {
        let number = u16::from_le_bytes([header[2], header[3]]);
        let length = u32::from_le_bytes(header[4..].try_into().unwrap());
        let (here, rest) = rest.split_at(usize::try_from(length).unwrap());
        if value(whole, number) != Some(here) {
            return true;
        }
        command = rest;
    }
    false
}

fn maximum(user: &[Item]) -> Result<u32, Stop> {
    let Some(first) = one(user, MAXIMUM_LENGTH)? else {
        return Ok(MAXIMUM);
    };
    let length = first.contents.try_into();
    Ok(length.map_or(MAXIMUM, u32::from_be_bytes))
}

/// Puts the pieces together.
#[derive(Default)]
struct Messages {
    message: Message,
    has_begun: bool,
    has_command: bool,
}

impl Messages {
    fn take(&mut self, pdu: &[u8], open: &Open, fault: Fault) -> Result<Vec<Message>, Stop> {
        let pdvs = pdvs(&pdu[HEADER..]).ok_or(abort_for(6))?;
        let is_odd = |it: &Pdv| it.control > 3 || it.data.is_empty() || it.data.len() % 2 == 1;
        if fault == Fault::Picky && (pdu[1] != 0 || pdvs.len() > 1 || pdvs.iter().any(is_odd)) {
            return Err(Gone);
        }
        let mut complete = Vec::new();
        for pdv in pdvs {
            if !open.contexts.contains(&pdv.context) {
                return Err(abort_for(6));
            }
            let is_command = pdv.control & COMMAND != 0;
            if is_command == self.has_command
                || self.has_begun && pdv.context != self.message.context
            {
                return Err(Abort(0, 0));
            }
            self.has_begun = true;
            self.message.context = pdv.context;
            match is_command {
                true => self.message.command.extend(pdv.data),
                false => self.message.dataset.extend(pdv.data),
            }
            if pdv.control & LAST == 0 {
                continue;
            }
            if is_command && number(&self.message.command, 0x0800) != Some(0x0101) {
                self.has_command = true;
            } else {
                complete.push(std::mem::take(self).message);
            }
        }
        Ok(complete)
    }
}

/// Runs the check on such a PACS, and returns the problems and the cases.
fn run(fault: Fault) -> (Vec<results::Problem>, Vec<results::Case>) {
    let check = run_with(fault, |_| {});
    (check.problems, check.numbers.cases)
}

/// `accept` changes what we accept.
fn run_with(fault: Fault, accept: impl FnOnce(&mut Pacs)) -> results::Check {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut pacs = pacs(listener.local_addr().unwrap().to_string());
    accept(&mut pacs);
    let receiver = Receiver::listen(&pacs, "127.0.0.1:0").unwrap();
    let server = Arc::new(Server {
        fault,
        harness: receiver.addr,
        image: Mutex::default(),
    });
    thread::spawn(move || {
        for stream in listener.incoming() {
            let server = server.clone();
            thread::spawn(move || server.serve(stream.unwrap()));
        }
    });
    let mut output = Output::new(&pacs, &|_| {});
    let result = protocol::check(&pacs, &receiver, &mut output);
    let listen = Private::new().text("here");
    output.into_check(Settings::Protocol { listen }, &result)
}

/// The cases that ended in another way.
fn wrong(problems: &[results::Problem]) -> BTreeSet<String> {
    let wrong = problems
        .iter()
        .filter(|it| it.kind == results::ProblemKind::WrongEnding);
    wrong.map(|it| it.doing.what.to_string()).collect()
}

#[test]
fn passes_a_pacs_that_keeps_to_the_specification() {
    let (problems, cases) = run(Fault::Nothing);
    let problems = Vec::from_iter(problems.iter().map(|it| it.message.to_string()));
    assert_eq!(problems, [""; 0]);
    assert!(cases.len() > 60);
    let names = BTreeSet::from_iter(cases.iter().map(|it| &it.name));
    assert_eq!(names.len(), cases.len());
}

/// No case is there for nothing.
#[test]
fn every_case_can_fail() {
    let faults = [
        Fault::Fails,
        Fault::Careless,
        Fault::Deaf,
        Fault::OddTaste,
        Fault::Basic,
    ];
    let runs = thread::scope(|scope| {
        let runs = faults.map(|fault| scope.spawn(move || run(fault)));
        runs.map(|it| it.join().unwrap())
    });
    let cases = &runs[0].1;
    let [failing, careless, deaf, odd, basic] =
        runs.each_ref().map(|(problems, _)| wrong(problems));
    let that = |expected: &[&str]| {
        let cases = cases
            .iter()
            .filter(|it| expected.contains(&it.expected.as_str()));
        BTreeSet::from_iter(cases.map(|it| it.name.clone()))
    };
    assert!(failing.is_superset(&that(&["works"])));
    assert!(careless.is_disjoint(&that(&["works", "accepted all contexts"])));
    let just_ends = that(&["closed without a word", "released without an answer"]);
    assert!(deaf.is_subset(&just_ends));
    let choices = cases.iter().filter(|it| it.expected.contains("with 1.2."));
    assert!(odd.is_superset(&choices.map(|it| it.name.clone()).collect()));
    assert_eq!(basic, that(&["accepted all contexts"]));

    let all = BTreeSet::from_iter(cases.iter().map(|it| it.name.clone()));
    let caught = BTreeSet::from_iter([failing, careless, deaf, odd, basic].into_iter().flatten());
    let missed = Vec::from_iter(&all - &caught);
    assert_eq!(missed, [""; 0]);
}

#[test]
fn catches_a_pacs_that_goes_by_the_position_of_an_answer() {
    let wrong = wrong(&run(Fault::ByPosition).0);
    let expected = "gets the answers to its contexts in another order";
    assert_eq!(Vec::from_iter(wrong), [expected]);
}

#[test]
fn catches_a_pacs_that_closes_too_early() {
    let expected = [
        "nothing after a release",
        "data after a release",
        "a second request after a release",
        "an unknown PDU after a release",
    ];
    let expected = BTreeSet::from(expected.map(str::to_owned));
    assert_eq!(wrong(&run(Fault::Hasty).0), expected);
}

#[test]
fn catches_a_pacs_that_takes_only_what_is_usual() {
    let expected = [
        "0xFF in the reserved bytes of a request",
        "0xFF in the reserved byte of a P-DATA-TF",
        "0xFF in the reserved bytes of a release",
        "an unknown item",
        "an unknown item in a presentation context",
        "an unknown item in the user information",
        "user information in another order",
        "items in another order",
        "the transfer syntax before the abstract syntax",
        "UIDs that end with a NUL",
        "pieces of 7 bytes",
        "pieces of 1 byte",
        "two pieces in one PDU",
        "an empty piece in the middle",
        "an empty piece at the end",
        "all bits of the control header set",
        // It closes as soon as there are two pieces, instead of saying what is wrong.
        "a dataset in the middle of a command",
        "another context in the middle of a command",
        "gets 0xFF in the reserved bytes of an answer",
        "gets unknown items, and others in another order",
        "gets a confirmation in pieces of 7 bytes",
        "every option",
        "a request without an implementation class UID",
    ];
    let expected = BTreeSet::from(expected.map(str::to_owned));
    assert_eq!(wrong(&run(Fault::Picky).0), expected);
}

#[test]
fn catches_a_pacs_that_counts_on_whole_pdus() {
    let wrong = wrong(&run(Fault::ReadsOnce).0);
    assert!(wrong.contains("one byte at a time"), "{wrong:?}");
    assert!(wrong.contains("two PDUs at once"), "{wrong:?}");
    assert!(!wrong.contains("a C-ECHO"), "{wrong:?}");
}

#[test]
fn accepts_only_the_known_difference() {
    use protocol::Ending::{Closed, Failed};

    let check = run_with(Fault::Fails, |pacs| {
        pacs.endings = &[
            ("a C-ECHO", Failed(0x0110)),
            // It ends in another way than we know, so that is still a problem.
            ("pieces of 2 bytes", Closed),
        ];
    });
    let wrong = wrong(&check.problems);
    assert!(!wrong.contains("a C-ECHO"));
    assert!(wrong.contains("pieces of 2 bytes") && wrong.contains("pieces of 7 bytes"));
    let [accepted] = &check.accepted[..] else {
        panic!("{:?}", check.accepted)
    };
    assert_eq!(accepted.kind, AcceptedKind::OtherEnding);
    assert_eq!(accepted.what.as_deref(), Some("a C-ECHO"));

    let check = run_with(Fault::Breaks(inspect::COPIED), |pacs| {
        pacs.broken_rules = &[inspect::COPIED];
    });
    assert!(check.problems.is_empty());
    let what = check.accepted.iter().map(|it| it.what.as_deref());
    assert_eq!(Vec::from_iter(what), [Some(inspect::COPIED.broken)]);
}

#[test]
fn catches_every_broken_rule() {
    let check = |rule: Rule| {
        let (problems, _) = run(Fault::Breaks(rule));
        let broken = problems
            .iter()
            .filter(|it| it.kind == results::ProblemKind::BrokenRule);
        let broken = BTreeSet::from_iter(broken.map(|it| it.message.to_string()));
        let says = format!("{} ({})", rule.broken, rule.requirement);
        assert!(
            broken.iter().any(|it| it.ends_with(&says)),
            "{says}: {broken:?}"
        );
    };
    thread::scope(|scope| {
        for &rule in inspect::RULES {
            scope.spawn(move || check(rule));
        }
    });
}

/// The bytes of `docs/dev/dimse/examples.md`, which DCMTK sent.
#[test]
fn reads_and_writes_real_messages() {
    let page = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/dev/dimse/examples.md"
    );
    let page = fs::read_to_string(page).unwrap();
    let blocks = page.split("```text\n").skip(1);
    let examples = Vec::from_iter(blocks.map(|block| {
        let digits = block.split("```").next().unwrap().replace('\n', "");
        let byte = |index| u8::from_str_radix(&digits[index..index + 2], 16).unwrap();
        Vec::from_iter((0..digits.len()).step_by(2).map(byte))
    }));
    let [request, accept, echo, reply, ..] = &examples[..] else {
        panic!("{}", examples.len())
    };
    let mut inspector = Inspector::new(MAXIMUM);
    for example in &examples {
        // All of them end where their length says.
        assert_eq!(example[2..HEADER], size(example.len() - HEADER));
        inspector.pdu(example, request);
    }
    // The page says so about the request.
    assert_eq!(Vec::from_iter(inspector.broken), [inspect::RESERVED]);

    let mut inspector = Inspector::new(MAXIMUM);
    inspector.pdu(accept, request);
    let messages = inspector.data(reply);
    assert!(inspector.broken.is_empty(), "{:?}", inspector.broken);
    assert_eq!(number(&messages[0].command, 0x0900), Some(0));
    let mut other_context = reply.clone();
    other_context[HEADER + 4] = 3;
    inspector.data(&other_context);
    assert!(inspector.broken.contains(&inspect::ACCEPTED_CONTEXT));
    let ours = command(&[
        (0x0002, &bytes::uid(uids::VERIFICATION)),
        (0x0100, &[0x30, 0]),
        (0x0110, &[1, 0]),
        (0x0800, &[1, 1]),
    ]);
    assert_eq!(pdu(DATA, &pdv(1, COMMAND | LAST, &ours)), *echo);
}
